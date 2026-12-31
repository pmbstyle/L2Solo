//! C4 behavioral parity oracle module: `c4_combat_skills` (20 checks).
//!
//! Covers:
//! - 4.5  Additive Damage Shield without bow reflection
//! - 4.6  Unified 20-slot effect pool and equal-level debuff refresh
//! - 4.7  Cast interrupt scaling with maxHp and level difference
//! - 4.8  Death drop PK>=6 threshold, max-5 cap, and white mob drop chance
//! - 4.9  PvP flag duration 20s (vs 15s) and blink phase
//! - 4.10 Split MP consumption (start mp_consume1 vs finish mp_consume2)
//! - 4.11 One-sided clan war 1/4 EXP loss reduction
//! - 4.15 Raid boss level-gap curse (>8 -> 4515/4215, ==8 -> none)
//! - NEW-1.1  Skill reflect (`p_reflect_skill`) debuff-only & overwrite
//! - NEW-1.2  Debuff land rate range `[0%, 95%]`
//! - NEW-1.3  Dispel / Cancel / Bane / mass dispel rules & magic_level -1 immunity
//! - NEW-1.4  Fatal Blow / Backstab caps, 3x shield block, and DEX-scaled 2x crit
//! - NEW-1.5  Resurrection ConfirmDlg (`0xed`) and better-offer guard
//! - NEW-1.6  Active skill stats & flags (Long Shot, Transfer Pain, Aegis, Focus, Mastery, Bluff, Seeds)
//! - NEW-1.7  Curse of Disease (`1269`) halving active Heal without halving passive regen
//! - NEW-1.8  Medusa, Fear/Confusion, Vengeance, Seeds, distance skill, area_damage, Escape territory, Energy Max
//! - NEW-1.9  Resurrection restore scaling for low WIT (`< 20`)
//! - NEW-1.10 Positional 90-degree angle sectors (behind vs side vs front)
//! - NEW-1.11 Blow overhit, block-first shield order, and Negate slot-level filter
//! - NEW-1.12 MP/reuse buckets, Quiver (`323`), race restriction, Fortune (`1325`), Unlock (`27`)
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::BTreeSet;
use crate::oracles::parity_helpers::read_char_ro;
use crate::wire_client::decode_npc_info_header;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_rules_core::pvp::{pvp_flag_phase, PVP_FLAG_BLINK_MS, PVP_FLAG_MS};
use l2_c4_rules_core::skills_buffs::{
    c4_cast_break_chance_pct, c4_dance_song_mp_cost, c4_skill_reflect_applies_bucket,
    c4_split_mp_consume, should_replace_resurrect_offer, PendingResurrectOffer,
};
use l2_c4_rules_core::{
    calc_resurrect_restore_pct, calc_skill_effect_success_rate,
    plan_npc_death_drop, NpcDeathDropCandidate, NpcDeathDropInput, STAT_MEN, STAT_NONE,
};
use l2_cold_world_core::pk_drop::{
    pk_drop_enabled, roll_pk_drop_plan_for_karma, PkDropCandidate, PK_DROP_MAX_DROPS,
    PK_DROP_MIN_PK,
};
use l2_cold_world_core::rng::ColdRng;
use l2_cold_world_core::resurrect::c4_resurrect_recovery_percent;
use l2_hot_combat_core::effects::{
    check_effect_displacement, EffectKind, EffectStackMeta, BUFF_LIMIT, DEBUFF_RESERVED_SLOTS,
};
use l2_hot_combat_core::{
    c4_additive_melee_reflection, c4_blow_crit_chance_pct, c4_blow_crit_rolls,
    c4_blow_land_chance_with_mode, c4_blow_roll_shield,
    c4_blow_shield_chances, c4_roll_shield, c4_shield_chances,
    compute_player_combat_stats_with_effects, hit_chance, is_behind_target, is_facing,
    position_context, resolve_melee_hit, CombatRng, MeleeAttacker, MeleeDefender,
    PlayerGearInputs, PositionContext, WeaponKind, SHIELD_DEFENSE_FAILED,
    SHIELD_DEFENSE_PERFECT_BLOCK, SHIELD_DEFENSE_SUCCEED,
};
use l2_skills_core::lifecycle::{
    c4_dispel_effect_chance, cancel_rate, consume_elemental_seeds, elemental_seeds_satisfied,
    select_bane_effects, select_cancel_effects_with_vuln,
    select_negate_effects, CleanEffectEntry,
};
use l2_skills_core::skill_rules::{resolve_rule, StatValue};
use serde_json::Value;

use crate::oracles::c4_skills_buffs_ext::{
    equip_mage_weapon_and_bssp, fetch_known_skill_ids, latest_abnormal_entries, latest_actor_mp,
    read_char_exp_and_pending_res_ro, run_extra_checks, wait_for_effect,
};
use crate::oracles::parity_helpers::{
    admin_change_class, admin_full_buff, admin_give_adena, admin_restore_mp, admin_set_level,
    admin_shop_buy, admin_teleport_and_appear, fail_ev, fail_msg, finalize_harness,
    latest_actor_hp, latest_user_info_for, login_or_create_char, open_admin_panel, record_check,
    restart_point_and_appear, send_purchase_raw, spawn_parity_harness, stop_auto_attack,
    talk_to_npc_at,
};
use crate::oracles::{
    strip_rust_comments_strings_tests_and_bots, OracleConfig, OracleCtx, OracleModuleResult,
};
use crate::smokes::{dist_2d, select_target, wait_for_mob};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_attack_packet, decode_confirm_dlg, decode_door_info,
    decode_door_status_update, decode_etc_status_update, decode_items_list,
    decode_magic_skill_launched, decode_magic_skill_use, decode_npc_abnormal_mask,
    decode_purchase_list, decode_skill_cool_time, decode_skills_list, decode_speak,
    decode_status_update, decode_system_message, decode_teleport_to_location, decode_user_info,
    C4WireClient, SysMsgParam,
};

pub(crate) const GROUP: &str = "c4_combat_skills";

fn magic_skill_launched_matches(body: &[u8], expected_actor_id: i32, expected_skill_id: i32) -> bool {
    body.len() >= 17
        && body[0] == 0x76
        && i32::from_le_bytes([body[1], body[2], body[3], body[4]]) == expected_actor_id
        && i32::from_le_bytes([body[5], body[6], body[7], body[8]]) == expected_skill_id
}

const ACCOUNT_1: &str = "headless_1";
const CHAR_1: &str = "HeadlessChar1";
const ACCOUNT_2: &str = "headless_2";
const CHAR_2: &str = "HeadlessChar2";
const ACCOUNT_3: &str = "headless_3";
const CHAR_3: &str = "HeadlessChar3";
// Confirmed non-peace open-field spot outside town and port peace zones.
const OPEN_SPOT: (i32, i32, i32) = (10_000, 150_000, -3_500);
const SKILL_REFLECT_DAMAGE: i32 = 86;
const KNIGHT_CLASS_ID: i32 = 4;
const DARK_AVENGER_CLASS_ID: i32 = 6;
const ROGUE_CLASS_ID: i32 = 7;
const HAWKEYE_CLASS_ID: i32 = 9;
const HUMAN_MYSTIC_CLASS_ID: i32 = 10;
const WIZARD_CLASS_ID: i32 = 11;
const SORCERER_CLASS_ID: i32 = 12;
const CLERIC_CLASS_ID: i32 = 15;
const WARRIOR_CLASS_ID: i32 = 1;
const GLADIATOR_CLASS_ID: i32 = 2;
const SHORT_BOW_ID: i32 = 13;
const WOODEN_ARROW_ID: i32 = 17;
const YOUNG_KELTIR_ID: i32 = 545;
const YOUNG_KELTIR_SPOT: (i32, i32, i32) = (-87_140, 251_482, -3_608);
const GORA_WEREWOLF_ID: i32 = 12;
const GORA_WEREWOLF_SPOT: (i32, i32, i32) = (-74_814, 94_702, -3_731);
const PAN_DRYAD_ID: i32 = 10_019;
const PAN_DRYAD_SPOT: (i32, i32, i32) = (7_352, 169_433, -3_172);
const GIRAN_PEACE_SPOT: (i32, i32, i32) = (83_400, 148_600, -3_400);
const SWORD_OF_REVOLUTION_ID: i32 = 129;

fn read_char_pvp_pk_karma_ro(db_path: &Path, char_name: &str) -> Result<(i32, i32, i32), String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(pvp, 0), COALESCE(pk, 0), COALESCE(karma, 0) FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("read-only pvp/pk/karma query for '{char_name}': {e}"))
}

#[derive(Debug, Clone)]
struct DecodedAttack {
    src_id: i32,
    dest_id: i32,
    damage: i32,
    flags: u8,
    extra_hits: Vec<(i32, i32, u8)>,
}

impl DecodedAttack {
    fn hits(&self) -> Vec<(i32, i32, u8)> {
        let mut out = Vec::with_capacity(1 + self.extra_hits.len());
        out.push((self.dest_id, self.damage, self.flags));
        out.extend_from_slice(&self.extra_hits);
        out
    }
}

fn decode_attack_packet_local(body: &[u8]) -> Option<DecodedAttack> {
    if body.len() < 28 || body[0] != 0x05 {
        return None;
    }
    let read_i32 = |off: usize| -> Option<i32> {
        let slice = body.get(off..off + 4)?;
        Some(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    };
    let src_id = read_i32(1)?;
    let dest_id = read_i32(5)?;
    let damage = read_i32(9)?;
    let flags = body[13];
    let extra_cnt_raw = i16::from_le_bytes([body[26], body[27]]);
    let extra_cnt = usize::try_from(extra_cnt_raw).ok()?;
    let mut extra_hits = Vec::with_capacity(extra_cnt);
    let mut off = 28usize;
    for _ in 0..extra_cnt {
        let tid = read_i32(off)?;
        let dmg = read_i32(off + 4)?;
        let fl = *body.get(off + 8)?;
        extra_hits.push((tid, dmg, fl));
        off += 9;
    }
    Some(DecodedAttack { src_id, dest_id, damage, flags, extra_hits })
}

fn decode_rotation_heading(body: &[u8], expected_op: u8) -> Option<(i32, i32, i32)> {
    if body.first().copied() != Some(expected_op) {
        return None;
    }
    let read_i32 = |off: usize| -> Option<i32> {
        let s = body.get(off..off + 4)?;
        Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    match expected_op {
        0x62 => Some((read_i32(1)?, read_i32(5)?, read_i32(13)?)),
        0x63 => Some((read_i32(1)?, read_i32(5)?, read_i32(9)?)),
        _ => None,
    }
}

fn decode_target_unselected_id(body: &[u8]) -> Option<i32> {
    if body.len() < 5 || body[0] != 0x2a {
        return None;
    }
    Some(i32::from_le_bytes([body[1], body[2], body[3], body[4]]))
}

fn count_non_adena_items_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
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

fn buy_n_nonstackable(
    client: &mut C4WireClient,
    category: &str,
    self_id: i32,
    count: usize,
    timeout: Duration,
) -> Result<Vec<crate::wire_client::ItemListEntry>, String> {
    open_admin_panel(client, timeout)?;
    let seq_list = client.next_seq();
    client.bypass(&format!("admin-shop {category}"))?;
    let pkt = client
        .wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| format!("admin-shop '{category}' wait PurchaseList: {e}"))?;
    let pl = crate::wire_client::decode_purchase_list(&pkt.body)
        .map_err(|e| format!("decode PurchaseList: {e}"))?;
    if !pl.entries.iter().any(|(id, _)| *id == self_id) {
        return Err(format!("admin-shop '{category}' missing item {self_id}"));
    }
    let mut last_items = Vec::new();
    for _ in 0..count {
        let seq_buy = client.next_seq();
        crate::oracles::parity_helpers::send_purchase_raw(client, pl.list_id, self_id, 1)?;
        let inv_pkt = client
            .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("buy {self_id} wait ItemsList: {e}"))?;
        let inv = crate::wire_client::decode_items_list(&inv_pkt.body)
            .map_err(|e| format!("decode ItemsList: {e}"))?;
        last_items = inv.items;
    }
    Ok(last_items)
}

fn wait_for_die_on(
    client: &mut C4WireClient,
    seq: u64,
    target_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == target_id
        })
        .map(|_| ())
        .map_err(|e| format!("wait Die(0x06) on {target_id}: {e}"))
}

fn restart_to_town(
    client: &mut C4WireClient,
    actor_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let seq = client.next_seq();
    client.restart_point(0)?;
    let tp_pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == actor_id)
        })
        .map_err(|e| format!("restart_point(0) missing TeleportToLocation(0x28) for {actor_id}: {e}"))?;
    let seq_app = client.next_seq().max(tp_pkt.seq.saturating_add(1));
    client.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
    client
        .wait_packet(seq_app, timeout, |p| {
            p.opcode == Some(0x04)
                && p.body.len() >= 17
                && i32::from_le_bytes([p.body[13], p.body[14], p.body[15], p.body[16]]) == actor_id
        })
        .map_err(|e| format!("restart_point(0) missing UserInfo(0x04) after Appearing(0x30) for {actor_id}: {e}"))?;
    client.pump(Duration::from_millis(150));
    Ok(())
}

fn set_actor_heading(
    client: &mut C4WireClient,
    spot: (i32, i32, i32),
    head: i32,
    timeout: Duration,
) -> Result<(), String> {
    let seq = client.next_seq();
    client.stop_move(spot.0, spot.1, spot.2, head)?;
    let _ = client.wait_packet(seq, timeout.min(Duration::from_secs(2)), |p| p.opcode == Some(0x47));
    client.pump(Duration::from_millis(80));
    Ok(())
}

fn collect_melee_attacks(
    attacker: &mut C4WireClient,
    attacker_id: i32,
    target_id: i32,
    target_spot: (i32, i32, i32),
    ctrl: bool,
    max_hits: usize,
    stop_on_flag: Option<u8>,
    max_duration: Duration,
) -> Vec<DecodedAttack> {
    let seq = attacker.next_seq();
    let _ = attacker.attack(target_id, target_spot.0, target_spot.1, target_spot.2, ctrl);
    let start = Instant::now();
    let mut hits = Vec::new();
    let mut seen_idx = seq;
    while start.elapsed() < max_duration {
        attacker.pump(Duration::from_millis(120));
        let batch: Vec<DecodedAttack> = attacker
            .packets_from(seen_idx)
            .filter_map(|p| decode_attack_packet_local(&p.body))
            .filter(|a| a.src_id == attacker_id && a.dest_id == target_id)
            .collect();
        seen_idx = attacker.next_seq();
        let mut hit_stop = false;
        for a in batch {
            if let Some(f) = stop_on_flag {
                if (a.flags & f) != 0 {
                    hit_stop = true;
                }
            }
            hits.push(a);
            if hit_stop || hits.len() >= max_hits {
                break;
            }
        }
        if hit_stop || hits.len() >= max_hits {
            break;
        }
    }
    let _ = stop_auto_attack(attacker, target_spot);
    hits
}

fn ensure_party(
    leader: &mut C4WireClient,
    member: &mut C4WireClient,
    member_name: &str,
    timeout: Duration,
) -> Result<(), String> {
    let seq_m = member.next_seq();
    leader.ask_for_team_up(member_name, 0)?;
    member
        .wait_packet(seq_m, timeout, |p| p.opcode == Some(0x39))
        .map_err(|e| format!("party invite wait 0x39 for {member_name}: {e}"))?;
    let seq_l = leader.next_seq();
    member.answer_for_team_up(1)?;
    leader
        .wait_packet(seq_l, timeout, |p| matches!(p.opcode, Some(0x4e | 0x4f)))
        .map_err(|e| format!("party join wait 0x4e/0x4f for {member_name}: {e}"))?;
    Ok(())
}


fn latest_actor_hp_plus_cp(
    client: &C4WireClient,
    actor_id: i32,
    since_seq: u64,
) -> Option<u32> {
    let mut hp: Option<u32> = None;
    let mut cp: Option<u32> = None;
    for pkt in client.packets_from(since_seq) {
        if pkt.opcode == Some(0x04)
            && let Ok(ui) = decode_user_info(&pkt.body)
            && ui.actor_id == actor_id
        {
            if let Ok(val) = u32::try_from(ui.hp) {
                hp = Some(val);
            }
            if let Ok(val) = u32::try_from(ui.cp) {
                cp = Some(val);
            }
        } else if pkt.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&pkt.body)
            && su.object_id == actor_id
        {
            if let Some(&(_, val)) = su.attrs.iter().find(|(a, _)| *a == 0x09) {
                hp = Some(val);
            }
            if let Some(&(_, val)) = su.attrs.iter().find(|(a, _)| *a == 0x21) {
                cp = Some(val);
            }
        }
    }
    hp.map(|h| h.saturating_add(cp.unwrap_or(0)))
}

fn kill_target_player(
    attacker: &mut C4WireClient,
    victim: &mut C4WireClient,
    victim_id: i32,
    spot: (i32, i32, i32),
    ctrl: bool,
    timeout: Duration,
) -> Result<(), String> {
    let die_seq = victim.next_seq();
    let atk_seq = attacker.next_seq();
    select_target(attacker, victim_id, spot.0, spot.1, spot.2, timeout)?;
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut last_atk = Instant::now() - Duration::from_secs(3);
    while Instant::now() < deadline {
        if last_atk.elapsed() >= Duration::from_millis(1200) {
            let _ = attacker.attack(victim_id, spot.0, spot.1, spot.2, ctrl);
            last_atk = Instant::now();
        }
        let _ = victim.poll_packet(Duration::from_millis(120));
        let _ = attacker.poll_packet(Duration::from_millis(60));
        if victim.packets_from(die_seq).any(|p| p.opcode == Some(0x06)) {
            let _ = stop_auto_attack(attacker, spot);
            return Ok(());
        }
    }
    let _ = stop_auto_attack(attacker, spot);
    let atk_cnt = attacker.packets_from(atk_seq).filter(|p| p.opcode == Some(0x05)).count();
    let su_cnt = victim.packets_from(die_seq).filter(|p| p.opcode == Some(0x0e)).count();
    let v_ehp = latest_actor_hp_plus_cp(victim, victim_id, 0);
    Err(format!(
        "victim {victim_id} did not receive Die (0x06) within 15s (ctrl={ctrl}, atk_pkts={atk_cnt}, status_pkts={su_cnt}, ehp={v_ehp:?})"
    ))
}

fn load_active_skills_map(data_dir: &Path) -> Result<std::collections::BTreeMap<i32, Value>, String> {
    let path = data_dir.join("Skills/Active/active.json");
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    let mut map = std::collections::BTreeMap::new();
    if let Some(arr) = val.as_array() {
        for item in arr {
            if let Some(sid) = item.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                map.insert(sid, item.clone());
            }
        }
    }
    Ok(map)
}

fn load_all_skill_ids(data_dir: &Path) -> Result<BTreeSet<i32>, String> {
    let mut ids = BTreeSet::new();
    for rel in [
        "Skills/Active/active.json",
        "Skills/Passive/passive.json",
        "Skills/Switch/switch.json",
    ] {
        let path = data_dir.join(rel);
        if !path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let val: Value = serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
        if let Some(arr) = val.as_array() {
            for item in arr {
                if let Some(sid) = item.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                    ids.insert(sid);
                }
            }
        }
    }
    Ok(ids)
}

fn check_4_5_damage_shield(
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let path = data_dir.join("Skills/Active/active.json");
    let raw = fs::read_to_string(&path).map_err(|e| fail_msg(format!("read active.json: {e}")))?;
    let skill_present = raw.contains("\"selfId\": 86") || raw.contains("\"selfId\":86");
    if !skill_present {
        return Err(fail_ev(
            "Reflect Damage skill (86) missing from active skill catalog",
            "expected skill 86 in data/Skills/Active/active.json".to_string(),
        ));
    }
    // Positive control: `reflectDam` writes to `reflect_dam` additively without adding to `effective_absorb_dam()`.
    let mut mods = l2_hot_combat_core::effects::EffectStatModifiers::default();
    mods.apply_stat("reflectDam", 20.0);
    mods.apply_stat("reflectDam", 20.0);
    let absorb = mods.effective_absorb_dam();
    if absorb > 0.0 || (mods.reflect_dam - 40.0).abs() > 1e-6 {
        return Err(fail_ev(
            "Damage Shield reflectDam miswired into absorb_dam or failed additive stacking",
            format!("reflect_dam={}, effective_absorb_dam={absorb}", mods.reflect_dam),
        ));
    }

    // Core semantic check via wired `resolve_melee_hit`: C4 Damage Shield is additive
    // (defender takes 100% raw damage AND attacker additionally receives reflected damage).
    let mut rng_plain = CombatRng::new(42);
    let mut rng_refl = CombatRng::new(42);
    let atk = MeleeAttacker {
        p_atk: 100.0,
        p_atk_rnd: 0.0,
        accur: 200.0,
        crit_rate: 0.0,
        crit_damage_mul: 1.0,
        crit_damage_add: 0.0,
        critical_anger: 0.0,
        bow: false,
        soulshot: false,
        soulshot_grade_flag: 0,
    };
    let def_plain = MeleeDefender {
        p_def: 100.0,
        evasion: 0.0,
        shield_p_def: 0.0,
        shield_rate: 0.0,
        dex: 20,
        max_hp: 5000.0,
        reflect_pct: 0.0,
    };
    let def_refl = MeleeDefender {
        reflect_pct: 20.0,
        ..def_plain
    };
    let ctx_pos = PositionContext {
        behind: false,
        front: true,
        night: false,
    };
    let hit_plain = resolve_melee_hit(&atk, &def_plain, ctx_pos, 0.0, true, 1.0, &mut rng_plain);
    let hit_refl = resolve_melee_hit(&atk, &def_refl, ctx_pos, 0.0, true, 1.0, &mut rng_refl);
    let (add_t, add_r) = c4_additive_melee_reflection(100, 20.0, false);
    let (bow_t, bow_r) = c4_additive_melee_reflection(100, 20.0, true);
    let mut gaps = Vec::new();
    if add_t != 100 || add_r != 20 || bow_t != 100 || bow_r != 0 {
        gaps.push(format!("c4_additive_melee_reflection_invalid(melee=({add_t},{add_r}),bow=({bow_t},{bow_r}))"));
    }
    if hit_plain.damage <= 0 || hit_refl.reflected <= 0 {
        gaps.push(format!("melee_reflect_sanity_failed(plain_dmg={}, refl={})", hit_plain.damage, hit_refl.reflected));
    } else if hit_refl.damage != hit_plain.damage {
        gaps.push(format!(
            "additive_damage_shield_violated: defender took {} instead of full {} (reflected={})",
            hit_refl.damage, hit_plain.damage, hit_refl.reflected
        ));
    }

    // Live TCP melee vs bow reflection test outside peace zone.
    let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
    let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;
    // Ensure c1 has Expertise B (Human Fighter -> Rogue -> Hawkeye Lv52) so Bow of Peril (287)
    // has zero grade penalty whether this check runs standalone (--check) or after other checks.
    if latest_user_info_for(c1, c1_id, 0).map(|u| u.class_id) != Some(HAWKEYE_CLASS_ID) {
        admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
        admin_change_class(c1, ROGUE_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_set_level(c1, 52, timeout).map_err(fail_msg)?;
        admin_change_class(c1, HAWKEYE_CLASS_ID, timeout).map_err(fail_msg)?;
    } else {
        admin_set_level(c1, 52, timeout).map_err(fail_msg)?;
    }
    // Valid C4 class progression: Human Fighter (0) -> Knight (4, Lv20) -> Dark Avenger (6, Lv52).
    admin_set_level(c2, 20, timeout).map_err(fail_msg)?;
    admin_change_class(c2, KNIGHT_CLASS_ID, timeout).map_err(fail_msg)?;
    admin_set_level(c2, 52, timeout).map_err(fail_msg)?;
    open_admin_panel(c2, timeout).map_err(fail_msg)?;
    let seq_cls = c2.next_seq();
    c2.bypass(&format!("change-class {DARK_AVENGER_CLASS_ID}")).map_err(fail_msg)?;
    c2.pump(Duration::from_millis(350));
    let has_reflect = c2
        .packets_from(seq_cls)
        .filter(|p| p.opcode == Some(0x58))
        .filter_map(|p| decode_skills_list(&p.body).ok())
        .any(|sl| sl.skills.iter().any(|s| s.id == SKILL_REFLECT_DAMAGE));

    admin_teleport_and_appear(c1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
        .map_err(fail_msg)?;
    admin_teleport_and_appear(c2, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
        .map_err(fail_msg)?;
    // Cast Reflect Damage (86) on c2 (hitTime = 4000ms, scales at fighter castSpd -> wait up to 10s for 0x7f).
    let seq_cast = c2.next_seq();
    c2.skill_use(SKILL_REFLECT_DAMAGE, false, false).map_err(fail_msg)?;
    let reflect_buff_seen = c2
        .wait_packet(seq_cast, Duration::from_secs(10), |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|entries| entries.iter().any(|(sid, _, _)| *sid == SKILL_REFLECT_DAMAGE))
        })
        .is_ok();

    if !reflect_buff_seen {
        gaps.push(format!("reflect_damage_86_buff_did_not_land_live(has_skill={has_reflect})"));
    } else {
        // Equip Sword of Revolution (weapon-d) for unmistakable melee reflection above regen.
        admin_give_adena(c1, CHAR_1, 10_000_000, timeout).map_err(fail_msg)?;
        let sw = admin_shop_buy(c1, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)
            .map_err(|e| fail_ev("buy Sword of Revolution failed", e))?
            .into_iter()
            .find(|i| i.item_id == SWORD_OF_REVOLUTION_ID)
            .ok_or_else(|| fail_msg("Sword of Revolution (129) missing from weapon-d shop"))?;
        c1.use_item(sw.object_id).map_err(|e| fail_ev("equip Sword of Revolution failed", e))?;
        c1.pump(Duration::from_millis(150));

        // Melee hit: capture authoritative HP+CP for BOTH attacker c1 (reflection) AND defender c2 (unreduced damage).
        let seq_m = c1.next_seq();
        let seq_c2_m = c2.next_seq();
        let hp_before_melee = latest_actor_hp_plus_cp(c1, c1_id, 0);
        let c2_hp_before_melee = latest_actor_hp_plus_cp(c2, c2_id, 0);
        select_target(c1, c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
            .map_err(fail_msg)?;
        c1.attack(c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, true).map_err(fail_msg)?;
        let melee_deadline = std::time::Instant::now() + Duration::from_millis(3500);
        let mut hp_after_melee = latest_actor_hp_plus_cp(c1, c1_id, seq_m).or(hp_before_melee);
        let mut c2_hp_after_melee = latest_actor_hp_plus_cp(c2, c2_id, seq_c2_m).or(c2_hp_before_melee);
        while std::time::Instant::now() < melee_deadline {
            c1.pump(Duration::from_millis(250));
            c2.pump(Duration::from_millis(250));
            hp_after_melee = latest_actor_hp_plus_cp(c1, c1_id, seq_m).or(hp_before_melee);
            c2_hp_after_melee = latest_actor_hp_plus_cp(c2, c2_id, seq_c2_m).or(c2_hp_before_melee);
            if hp_before_melee.zip(hp_after_melee).is_some_and(|(b, a)| a < b)
                && c2_hp_before_melee.zip(c2_hp_after_melee).is_some_and(|(b, a)| a < b)
            {
                break;
            }
        }
        let melee_reflected = hp_before_melee.zip(hp_after_melee).is_some_and(|(b, a)| a < b);
        let melee_damaged_defender = c2_hp_before_melee.zip(c2_hp_after_melee).is_some_and(|(b, a)| a < b);
        if !melee_damaged_defender {
            gaps.push(format!(
                "melee_hit_did_not_damage_defender_c2(c2={c2_hp_before_melee:?}->{c2_hp_after_melee:?})"
            ));
        }
        stop_auto_attack(c1, OPEN_SPOT).map_err(fail_msg)?;
        // Drain any delayed melee reflection packet before measuring bow hit.
        c1.pump(Duration::from_millis(600));

        // Bow hit: buy & equip Bow of Peril (287, weapon-b) + matching B-grade Silver Arrow (1343) AND verify bow shot hit c2 HP+CP.
        let bow_obj = admin_shop_buy(c1, "weapon-b", 287, 1, timeout)
            .map_err(|e| fail_ev("buy Bow of Peril (287) failed", e))?
            .into_iter()
            .find(|i| i.item_id == 287)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("Bow of Peril (287) missing from inventory after buy"))?;
        let arrow_obj = admin_shop_buy(c1, "supply-arrows", 1343, 20, timeout)
            .map_err(|e| fail_ev("buy Silver Arrow (1343) failed", e))?
            .into_iter()
            .find(|i| i.item_id == 1343)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("Silver Arrow (1343) missing from inventory after buy"))?;
        c1.use_item(bow_obj).map_err(|e| fail_ev("equip Bow of Peril failed", e))?;
        c1.use_item(arrow_obj).map_err(|e| fail_ev("equip Silver Arrow failed", e))?;
        c1.pump(Duration::from_millis(200));
        let bow_spot = (OPEN_SPOT.0 + 250, OPEN_SPOT.1, OPEN_SPOT.2);
        admin_teleport_and_appear(c1, bow_spot.0, bow_spot.1, bow_spot.2, timeout)
            .map_err(fail_msg)?;
        c1.pump(Duration::from_millis(400));
        c2.pump(Duration::from_millis(400));
        let seq_b = c1.next_seq();
        let seq_c2_b = c2.next_seq();
        select_target(c1, c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let hp_before_bow = latest_actor_hp_plus_cp(c1, c1_id, 0);
        let c2_hp_before_bow = latest_actor_hp_plus_cp(c2, c2_id, 0);
        c1.attack(c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, true).map_err(fail_msg)?;
        let bow_deadline = std::time::Instant::now() + Duration::from_millis(8000);
        let mut c2_hp_after_bow = latest_actor_hp_plus_cp(c2, c2_id, seq_c2_b).or(c2_hp_before_bow);
        while std::time::Instant::now() < bow_deadline {
            c1.pump(Duration::from_millis(250));
            c2.pump(Duration::from_millis(250));
            c2_hp_after_bow = latest_actor_hp_plus_cp(c2, c2_id, seq_c2_b).or(c2_hp_before_bow);
            if c2_hp_before_bow.zip(c2_hp_after_bow).is_some_and(|(b, a)| a < b) {
                break;
            }
        }
        let hp_after_bow = latest_actor_hp_plus_cp(c1, c1_id, seq_b).or(hp_before_bow);
        stop_auto_attack(c1, bow_spot).map_err(fail_msg)?;
        let bow_landed = c2_hp_before_bow.zip(c2_hp_after_bow).is_some_and(|(b, a)| a < b);
        let bow_reflected = hp_before_bow.zip(hp_after_bow).is_some_and(|(b, a)| a < b);
        if !melee_reflected || !bow_landed || bow_reflected {
            gaps.push(format!(
                "live_reflect_mismatch(melee_reflected={melee_reflected}, bow_landed={bow_landed}, bow_reflected={bow_reflected}, melee_hp={hp_before_melee:?}->{hp_after_melee:?}, bow_c1={hp_before_bow:?}->{hp_after_bow:?}, bow_c2={c2_hp_before_bow:?}->{c2_hp_after_bow:?})"
            ));
        }
    }

    if !gaps.is_empty() {
        return Err(fail_ev(
            "Damage Shield additive semantics or live melee-vs-bow reflection gap",
            gaps.join("; "),
        ));
    }
    Ok("Damage Shield (86) additive semantics and live melee-vs-bow reflection verified".to_string())
}

fn check_4_6_effect_pool_20_and_refresh(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // C4 rule: unified 20-slot pool for buffs+debuffs (including songs/dances inside the 20-slot pool), zero separate reserved debuff pool.
    if BUFF_LIMIT != 20 {
        gaps.push(format!("BUFF_LIMIT={BUFF_LIMIT} != 20"));
    }
    if DEBUFF_RESERVED_SLOTS != 0 {
        gaps.push(format!(
            "DEBUFF_RESERVED_SLOTS={DEBUFF_RESERVED_SLOTS} != 0 (allows buffs+debuffs to exceed 20 slots)"
        ));
    }
    // Core eviction check: 21 buffs evicts index 0; 18 buffs + 3 debuffs evicts index 0.
    let mk_buff = |i: u32| EffectStackMeta {
        key: "b",
        id: 1000 + i,
        level: 1,
        kind: EffectKind::Buff,
        toggle: false,
        stack_family: None,
        stack_order: 1.0,
        sequence: u64::from(i + 1),
    };
    let buffs21: Vec<EffectStackMeta<'_>> = (0..21).map(mk_buff).collect();
    if l2_hot_combat_core::effects::select_slot_evictions(&buffs21) != vec![0] {
        gaps.push("select_slot_evictions_21_buffs_did_not_evict_oldest".to_string());
    }
    let mut mixed21: Vec<EffectStackMeta<'_>> = (0..18).map(mk_buff).collect();
    for j in 0..3u32 {
        mixed21.push(EffectStackMeta {
            key: "d",
            id: 2000 + j,
            level: 1,
            kind: EffectKind::Debuff,
            toggle: false,
            stack_family: None,
            stack_order: 1.0,
            sequence: u64::from(100 + j),
        });
    }
    if l2_hot_combat_core::effects::select_slot_evictions(&mixed21) != vec![0] {
        gaps.push("select_slot_evictions_18_buffs_3_debuffs_did_not_evict_oldest".to_string());
    }
    // Equal-level debuff refresh (with family AND without family) + lower-level debuff blocked.
    for (label, fam) in [("family", Some("poison")), ("no_family", None)] {
        let existing = EffectStackMeta {
            key: "poison",
            id: 1168,
            level: 3,
            kind: EffectKind::Debuff,
            toggle: false,
            stack_family: fam,
            stack_order: 3.0,
            sequence: 1,
        };
        let equal = EffectStackMeta { sequence: 2, ..existing };
        if check_effect_displacement(&[existing.clone()], &equal) != Some(vec![0]) {
            gaps.push(format!("equal_level_debuff_{label}_did_not_refresh"));
        }
        let lower = EffectStackMeta { level: 2, stack_order: 2.0, sequence: 3, ..existing };
        if check_effect_displacement(&[existing], &lower).is_some() {
            gaps.push(format!("lower_level_debuff_{label}_overwrote_higher"));
        }
    }

    // Live TCP overflow (20 -> 21st evicts oldest) + equal-level debuff duration refresh.
    let mut current_icons: Vec<(i32, i16, i32)> = Vec::new();
    let (mut caster, _) = login_or_create_char(game_port, "headless_pool", "HeadlessPool", 18, timeout)
        .map_err(fail_msg)?;
    let p_res: Result<(), String> = (|| {
        admin_set_level(&mut caster, 20, timeout)?;
        admin_change_class(&mut caster, 19, timeout)?;
        admin_set_level(&mut caster, 60, timeout)?;
        admin_change_class(&mut caster, 21, timeout)?;
        admin_teleport_and_appear(&mut caster, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let seq_fb = caster.next_seq();
        admin_full_buff(&mut caster, timeout)?;
        caster.pump(Duration::from_millis(250));
        current_icons = latest_abnormal_entries(&caster, seq_fb);
        if current_icons.is_empty() {
            gaps.push("admin_full_buff_emitted_zero_abnormal_status_icons".to_string());
        }
        // Cast a song NOT already present in caster's 0x7f to overflow 20 -> 21 and prove eviction.
        let extra_buffs = [267, 268, 265, 266, 270];
        let known = fetch_known_skill_ids(&mut caster, timeout)?;
        let mut reached_20 = current_icons.len() >= 20;
        let mut evicted_count = 0usize;
        for sid in extra_buffs {
            if evicted_count >= 1 && current_icons.len() == 20 {
                break;
            }
            if !known.contains(&sid) || current_icons.iter().any(|e| e.0 == sid) {
                continue;
            }
            let prev_first = current_icons.first().map(|e| e.0);
            let prev_len = current_icons.len();
            let seq_b = caster.next_seq();
            caster.skill_use(sid, false, false)?;
            let icons = wait_for_effect(&mut caster, seq_b, sid, Duration::from_secs(8))
                .map_err(|e| format!("overflow song {sid} did not land on caster: {e}"))?;
            if icons.len() >= 20 {
                reached_20 = true;
            }
            if prev_len == 20 {
                if icons.len() > 20 {
                    gaps.push(format!("live_effect_pool_exceeded_20_after_skill_{sid}(len={})", icons.len()));
                } else if prev_first.is_some_and(|old| icons.iter().any(|e| e.0 == old)) {
                    gaps.push(format!("live_effect_pool_failed_to_evict_oldest_{prev_first:?}_on_{sid}"));
                } else {
                    evicted_count += 1;
                }
            }
            current_icons = icons;
        }
        if !reached_20 {
            gaps.push(format!("live_effect_pool_never_reached_20_slots(max_seen={})", current_icons.len()));
        }
        if evicted_count == 0 {
            gaps.push(format!("live_effect_pool_never_exercised_20_to_21_eviction(len={})", current_icons.len()));
        }
        if current_icons.len() > 20 {
            gaps.push(format!("live_pool_len_exceeded_20(got={})", current_icons.len()));
        }
        Ok(())
    })();
    caster.logout_graceful(Duration::from_secs(2));
    if let Err(e) = p_res {
        gaps.push(format!("live_pool_overflow_probe_err: {e}"));
    }

    // Live debuff refresh: Lv62 Sorcerer (w/ Sword of Miracles + BSSP: A, no grade penalty) casts Poison (1168)
    // twice on unbuffed Lv14 target -> duration refreshes to ~30s before expiry, no duplicate slot.
    let (mut deb, _) = login_or_create_char(game_port, "headless_deb", "HeadlessDeb", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut deb_t, _) = login_or_create_char(game_port, "headless_deb_t", "HeadlessDebT", 0, timeout)
        .map_err(fail_msg)?;
    let d_res: Result<(), String> = (|| {
        let deb_t_id = deb_t.actor_id().ok_or("missing deb_t actor_id")?;
        admin_set_level(&mut deb, 20, timeout)?;
        admin_change_class(&mut deb, WIZARD_CLASS_ID, timeout)?;
        admin_set_level(&mut deb, 62, timeout)?;
        admin_change_class(&mut deb, SORCERER_CLASS_ID, timeout)?;
        let deb_bssp = equip_mage_weapon_and_bssp(&mut deb, "HeadlessDeb", 10, timeout)?;
        admin_set_level(&mut deb_t, 25, timeout)?;
        admin_teleport_and_appear(&mut deb, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut deb_t, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut deb, deb_t_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut dur1: Option<i32> = None;
        let mut hp_after_land1: Option<u32> = None;
        for attempt in 0..4 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(12_500));
            }
            if let Some(obj) = deb_bssp {
                let _ = deb.use_item(obj);
            }
            let seq_p = deb_t.next_seq();
            let seq_p_d = deb.next_seq();
            deb.skill_use(1168, true, false)?;
            let _ = deb.wait_packet(seq_p_d, Duration::from_secs(7), |p| p.opcode == Some(0x76));
            deb_t.pump(Duration::from_millis(900));
            let entries = latest_abnormal_entries(&deb_t, seq_p);
            let matches: Vec<_> = entries.iter().filter(|(sid, _, _)| *sid == 1168).collect();
            if matches.len() > 1 {
                gaps.push(format!("duplicate_debuff_1168_slots(count={})", matches.len()));
                break;
            }
            if let Some(&(_, _, d)) = matches.first() {
                dur1 = Some(*d);
                hp_after_land1 = latest_actor_hp(&deb_t, deb_t_id, 0);
                break;
            }
        }
        let Some(d1) = dur1 else {
            gaps.push("debuff_1168_never_landed_live_for_refresh_check".to_string());
            return Ok(());
        };
        // Wait 12.5s (1 reuse cycle) and prove Poison (1168, 30s) is STILL active AND ticking live BEFORE re-casting.
        let land1_at = std::time::Instant::now();
        let mut refreshed = false;
        let mut active_before_recast = false;
        let mut last_diag = String::new();
        for attempt in 0..2 {
            let mut active_now = false;
            std::thread::sleep(Duration::from_millis(12_500));
            deb_t.pump(Duration::from_millis(150));
            let elapsed_s = land1_at.elapsed().as_secs();
            let pre_entries = latest_abnormal_entries(&deb_t, 0);
            let hp_now = latest_actor_hp(&deb_t, deb_t_id, 0);
            let hp_dropped = match (hp_after_land1, hp_now) {
                (Some(h0), Some(h1)) => h1 < h0,
                _ => false,
            };
            if let Some(&(_, _, rem)) = pre_entries.iter().find(|(sid, _, _)| *sid == 1168) {
                let est_rem = rem - elapsed_s as i32;
                if est_rem > 0 && elapsed_s < 26 && hp_dropped {
                    active_now = true;
                }
            }
            active_before_recast = active_now;
            if !active_now {
                if attempt == 0 {
                    gaps.push(format!(
                        "debuff_1168_not_confirmed_ticking_live_before_recast(el={elapsed_s}s, hp_before={hp_after_land1:?}, hp_now={hp_now:?})"
                    ));
                }
                break;
            }
            if let Some(obj) = deb_bssp {
                let _ = deb.use_item(obj);
            }
            let seq_p2 = deb_t.next_seq();
            let seq_p2_d = deb.next_seq();
            deb.skill_use(1168, true, false)?;
            let _ = deb.wait_packet(seq_p2_d, Duration::from_secs(7), |p| p.opcode == Some(0x76));
            deb_t.pump(Duration::from_millis(900));
            let entries = latest_abnormal_entries(&deb_t, seq_p2);
            let matches: Vec<_> = entries.iter().filter(|(sid, _, _)| *sid == 1168).collect();
            let el2 = land1_at.elapsed().as_secs();
            last_diag = format!("attempt={attempt}, el={el2}s, matches={matches:?}");
            if matches.len() > 1 {
                gaps.push(format!("equal_level_debuff_1168_duplicated_slot(count={})", matches.len()));
                break;
            }
            if let Some(&(_, _, d2)) = matches.first()
                && *d2 >= d1 - 2
                && el2 < 28
            {
                refreshed = true;
                break;
            }
        }
        if !refreshed {
            gaps.push(format!("equal_level_debuff_1168_did_not_refresh_duration_live(initial={d1}s, active_before={active_before_recast}, {last_diag})"));
        }
        // Mixed buff+debuff 20-slot overflow check: use a fresh unpoisoned Lv25 target so
        // `admin_full_buff` fills all 20 buff slots (C4 buffs never evict an active debuff),
        // then land Poison (1168) -> must keep total <= 20, contain 1168, and evict oldest buff.
        let (mut mix_t, _) = login_or_create_char(game_port, "headless_mix_t", "HeadlessMixT", 0, timeout)?;
        let mix_res: Result<(), String> = (|| {
            let mix_t_id = mix_t.actor_id().ok_or("missing mix_t actor_id")?;
            admin_set_level(&mut mix_t, 25, timeout)?;
            admin_teleport_and_appear(&mut mix_t, OPEN_SPOT.0, OPEN_SPOT.1 + 40, OPEN_SPOT.2, timeout)?;
            let seq_fb2 = mix_t.next_seq();
            admin_full_buff(&mut mix_t, timeout)?;
            mix_t.pump(Duration::from_millis(250));
            let pre_mix = latest_abnormal_entries(&mix_t, seq_fb2);
            let pre_mix_len = pre_mix.len();
            let pre_mix_first = pre_mix.first().map(|e| e.0);
            if pre_mix_len == 20 && !pre_mix.iter().any(|(sid, _, _)| *sid == 1168) {
                select_target(&mut deb, mix_t_id, OPEN_SPOT.0, OPEN_SPOT.1 + 40, OPEN_SPOT.2, timeout)?;
                let mut mixed_ok = false;
                for attempt in 0..4 {
                    if attempt > 0 {
                        std::thread::sleep(Duration::from_millis(12_500));
                    }
                    if let Some(obj) = deb_bssp {
                        let _ = deb.use_item(obj);
                    }
                    let seq_mx = mix_t.next_seq();
                    let seq_mx_d = deb.next_seq();
                    deb.skill_use(1168, true, false)?;
                    let _ = deb.wait_packet(seq_mx_d, Duration::from_secs(7), |p| p.opcode == Some(0x76));
                    mix_t.pump(Duration::from_millis(900));
                    let after_mix = latest_abnormal_entries(&mix_t, seq_mx);
                    if after_mix.iter().any(|(sid, _, _)| *sid == 1168) {
                        if after_mix.len() != 20 {
                            gaps.push(format!("mixed_buff_debuff_pool_unexpected_len(len={}, expected=20)", after_mix.len()));
                        } else if pre_mix_first.is_some_and(|old| after_mix.iter().any(|(sid, _, _)| *sid == old)) {
                            gaps.push(format!("mixed_buff_debuff_pool_failed_to_evict_oldest_{pre_mix_first:?}"));
                        }
                        mixed_ok = true;
                        break;
                    }
                }
                if !mixed_ok {
                    gaps.push("mixed_buff_debuff_pool_poison_1168_never_landed".to_string());
                }
            } else {
                gaps.push(format!(
                    "mixed_buff_debuff_pool_pre_state_unexpected(len={pre_mix_len}, has_1168={})",
                    pre_mix.iter().any(|(sid, _, _)| *sid == 1168)
                ));
            }
            Ok(())
        })();
        mix_t.logout_graceful(Duration::from_secs(2));
        mix_res?;
        Ok(())
    })();
    deb.logout_graceful(Duration::from_secs(2));
    deb_t.logout_graceful(Duration::from_secs(2));
    if let Err(e) = d_res {
        gaps.push(format!("live_debuff_refresh_err: {e}"));
    }

    if !gaps.is_empty() {
        return Err(fail_ev(
            format!("unified 20-slot effect pool or debuff refresh violated (live_icons={})", current_icons.len()),
            gaps.join("; "),
        ));
    }
    Ok(format!("unified 20-slot pool & equal-level debuff refresh verified live (icons={})", current_icons.len()))
}

fn check_4_7_cast_interrupt_maxhp_and_level(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // Core double-lock: c4_cast_break_chance_pct follows ratio = trunc(max(0, dmg * mul + add)) / maxHp,
    // threshold = target_lv + MEN * 0.125 - attacker_lv.
    let small_dmg_chance = c4_cast_break_chance_pct(10.0, 500.0, 40, 40, 20, 1.0, 0.0);
    let huge_dmg_chance = c4_cast_break_chance_pct(500.0, 500.0, 40, 40, 20, 1.0, 0.0);
    let heavy_half_hp = c4_cast_break_chance_pct(250.0, 500.0, 40, 40, 20, 1.0, 0.0);
    let lvl_up = c4_cast_break_chance_pct(50.0, 500.0, 40, 50, 20, 1.0, 0.0);
    let lvl_dn = c4_cast_break_chance_pct(50.0, 500.0, 50, 40, 20, 1.0, 0.0);
    let suppressed = c4_cast_break_chance_pct(250.0, 500.0, 40, 40, 20, 1.0, -250.0);
    if huge_dmg_chance <= small_dmg_chance {
        gaps.push(format!("cast_break_did_not_increase_with_damage(small={small_dmg_chance:.2}%,huge={huge_dmg_chance:.2}%)"));
    }
    if small_dmg_chance > 5.0 {
        gaps.push(format!("10_dmg_ignores_maxHp_and_level_gap(chance={small_dmg_chance:.2}%)"));
    }
    if heavy_half_hp < 90.0 || heavy_half_hp > 98.0 {
        gaps.push(format!("50pct_maxHp_hit_under_interrupts(chance={heavy_half_hp:.2}%)"));
    }
    if lvl_up <= lvl_dn || suppressed > 5.0 {
        gaps.push(format!("cast_break_level_or_cancel_add_failed(up={lvl_up:.2},dn={lvl_dn:.2},supp={suppressed:.2})"));
    }

    // Live TCP Double-Lock:
    // - Positive (tiny hit): Lv1 unarmed attacker hits Lv60 Mystic casting Wind Strike (1177, 4s) -> completes (0x76), NO 0x49!
    // - Negative (heavy hit): Lv74 Gladiator with weapon crits/hits Lv10 Mystic casting Wind Strike -> interrupts with MagicSkillCanceled (0x49)!
    let (mut caster, _) = login_or_create_char(game_port, "headless_ci_c", "HeadlessCastC", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut hitter, _) = login_or_create_char(game_port, "headless_ci_h", "HeadlessCastH", 0, timeout)
        .map_err(fail_msg)?;
    let live_res: Result<(), String> = (|| {
        let caster_id = caster.actor_id().ok_or("missing caster actor_id")?;
        let hitter_id = hitter.actor_id().ok_or("missing hitter actor_id")?;
        admin_set_level(&mut caster, 60, timeout)?;
        admin_set_level(&mut hitter, 20, timeout)?;
        admin_change_class(&mut hitter, WARRIOR_CLASS_ID, timeout)?;
        admin_set_level(&mut hitter, 45, timeout)?;
        admin_give_adena(&mut hitter, "HeadlessCastH", 5_000_000, timeout)?;
        let strip_sw = admin_shop_buy(&mut hitter, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)?
            .into_iter()
            .find(|i| i.item_id == SWORD_OF_REVOLUTION_ID)
            .ok_or("Sword of Revolution (129) missing from weapon-d shop")?;
        admin_teleport_and_appear(&mut caster, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut hitter, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut hitter, caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;

        // Strip caster's CP cleanly using Sword of Revolution (re-issuing force-attack each swing
        // because a single ctrl=true swing against a white-name player does not auto-repeat).
        hitter.use_item(strip_sw.object_id)?;
        hitter.pump(Duration::from_millis(120));
        let strip_deadline = std::time::Instant::now() + Duration::from_secs(20);
        let hp_pre_strip = latest_actor_hp(&caster, caster_id, 0).unwrap_or(1200);
        let mut stripped_cp = false;
        while std::time::Instant::now() < strip_deadline {
            hitter.attack(caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            hitter.pump(Duration::from_millis(250));
            caster.pump(Duration::from_millis(350));
            if let Some(hp_now) = latest_actor_hp(&caster, caster_id, 0)
                && hp_now + 20 < hp_pre_strip
            {
                stripped_cp = true;
                break;
            }
        }
        let _ = stop_auto_attack(&mut hitter, OPEN_SPOT);
        if !stripped_cp {
            return Err(format!(
                "strip_cp_failed(hp_pre={hp_pre_strip}, now={:?}, hp_cp={:?})",
                latest_actor_hp(&caster, caster_id, 0),
                latest_actor_hp_plus_cp(&caster, caster_id, 0)
            ));
        }
        // Keep Sword of Revolution equipped on Lv45 Warrior for the low-chance control:
        // Under C4 cast-break rules, ~80 dmg vs Lv60 Mystic (MEN 25, maxHp 1278) satisfies
        // 60 + 25*0.125 - 45 = 18.125 >= 6.26%, yielding the 5% floor interrupt chance per hit.
        // Run 20 strictly single-hit HP-damaging samples; fail if >=5 cancel:
        // - At true p=0.05: P(X>=5 | n=20) = 0.26% false-positive rate.
        // - At buggy p=0.30: P(X>=5 | n=20) = 76.2% detection power (99.4% at p=0.50).
        const TINY_HIT_TARGET_SAMPLES: usize = 20;
        const TINY_HIT_MAX_ATTEMPTS: usize = 40;
        const TINY_HIT_FAIL_CANCELS: usize = 5;
        let caster_max_hp = latest_user_info_for(&caster, caster_id, 0)
            .map(|u| u.max_hp.max(1) as u32)
            .unwrap_or(1278);
        let hitter_max_hp = latest_user_info_for(&hitter, hitter_id, 0)
            .map(|u| u.max_hp.max(1) as u32)
            .unwrap_or(1000);
        let caster_skills = fetch_known_skill_ids(&mut caster, timeout).unwrap_or_default();
        let self_heal_skill = if caster_skills.contains(&1216) {
            Some(1216)
        } else if caster_skills.contains(&1011) {
            Some(1011)
        } else {
            None
        };
        let target_heal_skill = if caster_skills.contains(&1011) {
            Some(1011)
        } else if caster_skills.contains(&1015) {
            Some(1015)
        } else {
            None
        };
        select_target(&mut caster, hitter_id, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut hitter, caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut tiny_samples = 0usize;
        let mut tiny_cancels = 0usize;
        let mut last_tiny_diag = String::new();
        let mut next_cast_ready_at = Instant::now();
        for attempt in 0..TINY_HIT_MAX_ATTEMPTS {
            if tiny_samples >= TINY_HIT_TARGET_SAMPLES {
                break;
            }
            if let Some(mp_now) = latest_actor_mp(&caster, caster_id, 0)
                && mp_now < 150
            {
                let _ = admin_restore_mp(&mut caster, caster_id, timeout);
            }
            if let Some(h_hp) = latest_actor_hp(&hitter, hitter_id, 0)
                && h_hp.saturating_mul(2) < hitter_max_hp
                && let Some(heal_id) = target_heal_skill
            {
                let _ = select_target(&mut caster, hitter_id, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                let seq_hh = caster.next_seq();
                if caster.skill_use(heal_id, false, false).is_ok() {
                    let _ = caster.wait_packet(seq_hh, Duration::from_secs(4), |p| p.opcode == Some(0x76));
                    caster.pump(Duration::from_millis(200));
                }
            }
            if let Some(c_hp) = latest_actor_hp(&caster, caster_id, 0)
                && c_hp.saturating_mul(2) < caster_max_hp
                && let Some(heal_id) = self_heal_skill
            {
                if heal_id == 1011 {
                    let _ = select_target(&mut caster, caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                }
                let seq_ch = caster.next_seq();
                if caster.skill_use(heal_id, false, false).is_ok() {
                    let _ = caster.wait_packet(seq_ch, Duration::from_secs(4), |p| p.opcode == Some(0x76));
                    caster.pump(Duration::from_millis(200));
                }
                let _ = select_target(&mut caster, hitter_id, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
            }
            let now = Instant::now();
            if next_cast_ready_at > now {
                std::thread::sleep(next_cast_ready_at - now);
            }
            caster.pump(Duration::from_millis(100));
            let hp_before_tiny = latest_actor_hp(&caster, caster_id, 0)
                .ok_or("missing caster HP before tiny-hit cast")?;
            let mut cast_started = None;
            let cast_deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < cast_deadline {
                let seq_try = caster.next_seq();
                caster.skill_use(1177, true, false)?;
                match caster.wait_packet(seq_try, Duration::from_millis(1200), |p| {
                    p.opcode == Some(0x25)
                        || (p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1177))
                }) {
                    Ok(pkt) if pkt.opcode == Some(0x48) => {
                        cast_started = Some((seq_try, pkt));
                        break;
                    }
                    Ok(_) => {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(150));
                    }
                }
            }
            let (seq_tiny, cast_pkt) = cast_started
                .ok_or_else(|| format!("tiny-hit control cast 1177 did not emit 0x48 (attempt={attempt})"))?;
            let cast_started_at = Instant::now();
            let (hit_time_ms, reuse_ms) = decode_magic_skill_use(&cast_pkt.body)
                .map(|m| {
                    (
                        u64::try_from(m.hit_time_ms.max(0)).unwrap_or(4000).clamp(500, 8000),
                        u64::try_from(m.reuse_ms.max(0)).unwrap_or(6000).clamp(500, 6500),
                    )
                })
                .unwrap_or((4000, 6000));
            next_cast_ready_at = cast_started_at + Duration::from_millis(reuse_ms + 150);

            // Strictly single swing: stop auto-attack as soon as HP drops, 0x49 fires, or cast ends.
            let _ = select_target(&mut hitter, caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
            hitter.attack(caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            let hit_deadline = Instant::now() + Duration::from_millis(hit_time_ms + 2000);
            let mut saw_hp_drop = false;
            let mut tiny_canceled = false;
            let mut tiny_completed = false;
            let mut stopped_swing = false;
            while Instant::now() < hit_deadline {
                caster.pump(Duration::from_millis(80));
                hitter.pump(Duration::from_millis(20));
                if !saw_hp_drop
                    && latest_actor_hp(&caster, caster_id, seq_tiny).is_some_and(|h| h < hp_before_tiny)
                {
                    saw_hp_drop = true;
                }
                if !tiny_canceled && caster.packets_from(seq_tiny).any(|p| p.opcode == Some(0x49)) {
                    tiny_canceled = true;
                }
                if !tiny_completed && caster.packets_from(seq_tiny).any(|p| p.opcode == Some(0x76)) {
                    tiny_completed = true;
                }
                if !stopped_swing && (saw_hp_drop || tiny_canceled || tiny_completed) {
                    let _ = stop_auto_attack(&mut hitter, OPEN_SPOT);
                    stopped_swing = true;
                }
                if tiny_canceled || tiny_completed {
                    break;
                }
            }
            if !stopped_swing {
                let _ = stop_auto_attack(&mut hitter, OPEN_SPOT);
            }
            caster.pump(Duration::from_millis(200));
            let hp_after_tiny = latest_actor_hp(&caster, caster_id, seq_tiny).unwrap_or(hp_before_tiny);
            if !tiny_canceled && caster.packets_from(seq_tiny).any(|p| p.opcode == Some(0x49)) {
                tiny_canceled = true;
            }
            if hp_after_tiny < hp_before_tiny {
                saw_hp_drop = true;
            }
            last_tiny_diag = format!(
                "attempt={attempt}, samples={tiny_samples}, cancels={tiny_cancels}, hp={hp_before_tiny}->{hp_after_tiny}, completed={tiny_completed}, canceled={tiny_canceled}"
            );
            if !saw_hp_drop && !tiny_canceled {
                // Likely CP regen absorbed the swing or the swing missed; re-strip CP before retrying.
                let hp_pre = latest_actor_hp(&caster, caster_id, 0).unwrap_or(hp_before_tiny);
                let re_deadline = Instant::now() + Duration::from_secs(6);
                while Instant::now() < re_deadline {
                    hitter.attack(caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
                    hitter.pump(Duration::from_millis(200));
                    caster.pump(Duration::from_millis(300));
                    if latest_actor_hp(&caster, caster_id, 0).is_some_and(|h| h < hp_pre) {
                        break;
                    }
                }
                let _ = stop_auto_attack(&mut hitter, OPEN_SPOT);
                continue;
            }
            tiny_samples += 1;
            if tiny_canceled {
                tiny_cancels += 1;
                if tiny_cancels >= TINY_HIT_FAIL_CANCELS {
                    gaps.push(format!(
                        "tiny_hit_repeatedly_interrupted_lv60_caster_with_0x49(cancels={tiny_cancels}/{tiny_samples},{last_tiny_diag})"
                    ));
                    break;
                }
            }
        }
        if tiny_samples < TINY_HIT_TARGET_SAMPLES && tiny_cancels < TINY_HIT_FAIL_CANCELS {
            gaps.push(format!(
                "tiny_hit_control_insufficient_samples(samples={tiny_samples}/{TINY_HIT_TARGET_SAMPLES},cancels={tiny_cancels},{last_tiny_diag})"
            ));
        }

        // Heavy non-lethal damage (>50% maxHp) MUST interrupt Lv35 caster (use fresh hitter2 to avoid combat-stance class-change lock).
        let (mut hitter2, _) = login_or_create_char(game_port, "headless_ci_h2", "HeadlessCastH2", 0, timeout)?;
        let h2_res: Result<(), String> = (|| {
            admin_set_level(&mut caster, 35, timeout)?;
            admin_set_level(&mut hitter2, 20, timeout)?;
            admin_change_class(&mut hitter2, WARRIOR_CLASS_ID, timeout)?;
            admin_set_level(&mut hitter2, 45, timeout)?;
            admin_change_class(&mut hitter2, GLADIATOR_CLASS_ID, timeout)?;
            admin_give_adena(&mut hitter2, "HeadlessCastH2", 500_000, timeout)?;
            let wpns = admin_shop_buy(&mut hitter2, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)?;
            if let Some(w) = wpns.iter().find(|i| i.item_id == SWORD_OF_REVOLUTION_ID) {
                hitter2.use_item(w.object_id)?;
                hitter2.pump(Duration::from_millis(120));
            }
            let h2_id = hitter2.actor_id().unwrap_or(0);
            admin_teleport_and_appear(&mut caster, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            admin_teleport_and_appear(&mut hitter2, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            select_target(&mut caster, h2_id, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            select_target(&mut hitter2, caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            // Strip caster's CP first so the next heavy hit produces hp_lost > 0 (combat.rs checks hp_lost for cast break).
            let caster_max_hp = latest_user_info_for(&caster, caster_id, 0)
                .map(|u| u.max_hp)
                .unwrap_or(0);
            let mut cp_stripped = false;
            for _ in 0..4 {
                let cur_hp = latest_actor_hp(&caster, caster_id, 0).unwrap_or(caster_max_hp as u32);
                if i64::from(cur_hp) < i64::from(caster_max_hp) {
                    cp_stripped = true;
                    break;
                }
                let _ = select_target(&mut hitter2, caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                hitter2.attack(caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
                caster.pump(Duration::from_millis(1200));
                let _ = stop_auto_attack(&mut hitter2, OPEN_SPOT);
            }
            if !cp_stripped
                && i64::from(latest_actor_hp(&caster, caster_id, 0).unwrap_or(caster_max_hp as u32))
                    >= i64::from(caster_max_hp)
            {
                return Err("heavy_hit_branch_failed_to_strip_caster_cp".to_string());
            }
            let mut heavy_canceled = false;
            for _ in 0..6 {
                let _ = select_target(&mut caster, h2_id, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                let _ = select_target(&mut hitter2, caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                let seq_hv = caster.next_seq();
                caster.skill_use(1177, true, false)?;
                caster
                    .wait_packet(seq_hv, Duration::from_secs(4), |p| {
                        p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1177)
                    })
                    .map_err(|e| format!("heavy_hit_caster_1177_missing_0x48: {e}"))?;
                hitter2.attack(caster_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
                let got_cancel = caster
                    .wait_packet(seq_hv, Duration::from_millis(3500), |p| p.opcode == Some(0x49))
                    .is_ok();
                let _ = stop_auto_attack(&mut hitter2, OPEN_SPOT);
                if got_cancel {
                    heavy_canceled = true;
                    break;
                }
                if caster.packets_from(seq_hv).any(|p| p.opcode == Some(0x06)) {
                    let _ = caster.restart_point(0);
                }
                let _ = admin_set_level(&mut caster, 35, timeout);
                let _ = admin_teleport_and_appear(&mut caster, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                std::thread::sleep(Duration::from_millis(6200));
            }
            if !heavy_canceled {
                gaps.push("heavy_lv40_hit_did_not_interrupt_lv10_caster_with_0x49".to_string());
            }
            Ok(())
        })();
        hitter2.logout_graceful(Duration::from_secs(2));
        h2_res?;
        Ok(())
    })();
    caster.logout_graceful(Duration::from_secs(2));
    hitter.logout_graceful(Duration::from_secs(2));
    if let Err(e) = live_res {
        gaps.push(format!("live_cast_interrupt_err: {e}"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "cast interrupt maxHp/level scaling failed core or live TCP check",
            gaps.join("; "),
        ));
    }
    Ok("cast interrupt maxHp & level scaling verified (core + live TCP tiny/heavy controls)".to_string())
}

fn check_4_8_death_drop_pk6_and_white_mob(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let candidates: Vec<NpcDeathDropCandidate> = (1..=10)
        .map(|id| NpcDeathDropCandidate {
            item_id: id,
            eligible: true,
            equipped: false,
            is_weapon: false,
        })
        .collect();
    let mob_hit = plan_npc_death_drop(&NpcDeathDropInput {
        killer_kind: "npc",
        level: 40,
        gm: false,
        mutual_clan_war: false,
        pvp_zone_playable_killer: false,
        festival: false,
        lucky_vs_raid: false,
        player_rate_drop_pct: 1.0,
        player_drop_limit: 5,
        candidates: &candidates,
        rolls: &[0.005, 0.005, 0.005, 0.005, 0.005],
    });
    if !mob_hit.drop_roll_hit || mob_hit.dropped.is_empty() {
        gaps.push(format!("white_mob_drop_did_not_trigger_at_0.5pct_roll: {mob_hit:?}"));
    }
    let player_kill = plan_npc_death_drop(&NpcDeathDropInput {
        killer_kind: "player",
        level: 40,
        gm: false,
        mutual_clan_war: false,
        pvp_zone_playable_killer: false,
        festival: false,
        lucky_vs_raid: false,
        player_rate_drop_pct: 1.0,
        player_drop_limit: 5,
        candidates: &candidates,
        rolls: &[0.0],
    });
    if player_kill.drop_roll_hit {
        gaps.push("player_killer_triggered_npc_drop_branch".to_string());
    }
    let mob_miss_3pct = plan_npc_death_drop(&NpcDeathDropInput {
        killer_kind: "npc",
        level: 40,
        gm: false,
        mutual_clan_war: false,
        pvp_zone_playable_killer: false,
        festival: false,
        lucky_vs_raid: false,
        player_rate_drop_pct: 1.0,
        player_drop_limit: 5,
        candidates: &candidates,
        rolls: &[0.03, 0.005, 0.005],
    });
    if mob_miss_3pct.drop_roll_hit || !mob_miss_3pct.dropped.is_empty() {
        gaps.push(format!("white_mob_drop_hit_at_3pct_exceeding_1pct_rate: {mob_miss_3pct:?}"));
    }
    let mob_capped = plan_npc_death_drop(&NpcDeathDropInput {
        killer_kind: "npc",
        level: 40,
        gm: false,
        mutual_clan_war: false,
        pvp_zone_playable_killer: false,
        festival: false,
        lucky_vs_raid: false,
        player_rate_drop_pct: 1.0,
        player_drop_limit: 5,
        candidates: &candidates,
        rolls: &[0.005, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01],
    });
    if mob_capped.dropped.len() != 5 {
        gaps.push(format!("white_mob_drop_expected_exact_cap_5: dropped={}", mob_capped.dropped.len()));
    }
    if PK_DROP_MIN_PK != 6 {
        gaps.push(format!("PK_DROP_MIN_PK={PK_DROP_MIN_PK} != 6"));
    }
    if pk_drop_enabled(240, 5) {
        gaps.push("pk_drop_enabled(karma=240, pk=5) returned true (C4 requires pk >= 6)".to_string());
    }
    if !pk_drop_enabled(240, 6) {
        gaps.push("pk_drop_enabled(karma=240, pk=6) returned false (positive control)".to_string());
    }
    if PK_DROP_MAX_DROPS != 5 {
        gaps.push(format!("PK_DROP_MAX_DROPS={PK_DROP_MAX_DROPS} != 5"));
    }
    if (l2_c4_rules_core::DEFAULT_PLAYER_RATE_DROP_PCT - 1.0).abs() > 1e-9 {
        gaps.push(format!(
            "DEFAULT_PLAYER_RATE_DROP_PCT={} != 1.0",
            l2_c4_rules_core::DEFAULT_PLAYER_RATE_DROP_PCT
        ));
    }
    if l2_c4_rules_core::DEFAULT_PLAYER_DROP_LIMIT != 5 {
        gaps.push(format!(
            "DEFAULT_PLAYER_DROP_LIMIT={} != 5",
            l2_c4_rules_core::DEFAULT_PLAYER_DROP_LIMIT
        ));
    }
    struct CountingZeroRng(usize);
    impl ColdRng for CountingZeroRng {
        fn next_f64(&mut self) -> f64 {
            self.0 += 1;
            0.0
        }
    }
    let pk_cands = vec![PkDropCandidate { equipped: false, is_weapon: false }; 10];
    let mut pk_rng = CountingZeroRng(0);
    let pk_picks = roll_pk_drop_plan_for_karma(&pk_cands, 3000, false, 1.0, &mut pk_rng);
    if pk_picks.len() != 5 || pk_rng.0 != 5 {
        gaps.push(format!(
            "roll_pk_drop_plan_for_karma cap mismatch: picks={} draws={} (expected 5, 5)",
            pk_picks.len(),
            pk_rng.0
        ));
    }
    let pvp_min_karma = l2_c4_rules_core::pvp::PK_KILL_MIN_KARMA;
    if pvp_min_karma <= 0 {
        gaps.push("invalid PK_KILL_MIN_KARMA".to_string());
    }
    let low_lvl = plan_npc_death_drop(&NpcDeathDropInput {
        killer_kind: "npc",
        level: 4,
        gm: false,
        mutual_clan_war: false,
        pvp_zone_playable_killer: false,
        festival: false,
        lucky_vs_raid: false,
        player_rate_drop_pct: 1.0,
        player_drop_limit: 5,
        candidates: &candidates,
        rolls: &[0.005, 0.005],
    });
    if low_lvl.drop_roll_hit || !low_lvl.dropped.is_empty() {
        gaps.push("level_4_player_was_not_exempt_from_npc_death_drop".to_string());
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "death drop PK>=6 / max-5 / white mob drop core gap",
            gaps.join("; "),
        ));
    }

    // LIVE TCP E2E on isolated 0-bot server with deterministic drop chance gates;
    // playerDropLimit is intentionally omitted so compiled-in default (5) is exercised live.
    let env = crate::oracles::oracle_env();
    let ini = format!(
        "{}\n[General]\npkDeathDropChance = 1.0\nplayerRateDrop = 100\n",
        crate::oracles::oracle_base_ini_content()
    );
    let opts = crate::server_harness::HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d2-drop-",
        ..crate::server_harness::HarnessOptions::default()
    };
    let harness = crate::server_harness::ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(|e| fail_ev("spawn death-drop server failed", e))?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();

    let live_res: Result<String, String> = (|| {
        // 1. Live PK=5 negative control vs PK=6 positive control + max-5 cap.
        let (mut pkk, _) = login_or_create_char(game_port, "headless_pkk", "HeadlessPkK", 0, timeout)?;
        let (mut pkv, _) = login_or_create_char(game_port, "headless_pkv", "HeadlessPkV", 0, timeout)?;
        let (mut pka, _) = login_or_create_char(game_port, "headless_pka", "HeadlessPkA", HUMAN_MYSTIC_CLASS_ID, timeout)?;
        let pkk_id = pkk.actor_id().ok_or("missing pkk actor_id")?;
        let pkv_id = pkv.actor_id().ok_or("missing pkv actor_id")?;

        admin_set_level(&mut pkk, 60, timeout)?;
        admin_give_adena(&mut pkk, "HeadlessPkK", 500_000, timeout)?;
        let swords = admin_shop_buy(&mut pkk, "weapon-none", 2, 1, timeout)?;
        let sword = swords.iter().find(|i| i.item_id == 2).ok_or("Long Sword (2) missing")?;
        pkk.use_item(sword.object_id)?;
        pkk.pump(Duration::from_millis(120));
        // Buy 70 non-starter Cotton Cloaks (53, mass=250, price=607) -> P(<5 raw hits at 30%)<1e-6.
        let _ = buy_n_nonstackable(&mut pkk, "armor-none", 53, 70, timeout)?;
        let before_pk_items = count_non_adena_items_ro(&db_path, "HeadlessPkK")?;
        if before_pk_items < 70 {
            return Err(format!("HeadlessPkK expected >=70 non-adena items, got {before_pk_items}"));
        }

        admin_set_level(&mut pka, 20, timeout)?;
        admin_change_class(&mut pka, WIZARD_CLASS_ID, timeout)?;
        admin_set_level(&mut pka, 74, timeout)?;
        admin_change_class(&mut pka, SORCERER_CLASS_ID, timeout)?;
        admin_give_adena(&mut pka, "HeadlessPkA", 5_000_000, timeout)?;
        let _ = equip_mage_weapon_and_bssp(&mut pka, "HeadlessPkA", 50, timeout)?;

        let pk_kill_once = |k: &mut C4WireClient, v: &mut C4WireClient| -> Result<(), String> {
            admin_teleport_and_appear(k, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            admin_teleport_and_appear(v, OPEN_SPOT.0 + 30, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            select_target(k, pkv_id, OPEN_SPOT.0 + 30, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            let seq_v = v.next_seq();
            k.attack(pkv_id, OPEN_SPOT.0 + 30, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            wait_for_die_on(v, seq_v, pkv_id, Duration::from_secs(12))?;
            let _ = stop_auto_attack(k, OPEN_SPOT);
            restart_to_town(v, pkv_id, timeout)?;
            Ok(())
        };
        for kill_idx in 1..=5 {
            pk_kill_once(&mut pkk, &mut pkv)
                .map_err(|e| format!("PK kill {kill_idx}/5 failed: {e}"))?;
        }
        pkk.pump(Duration::from_millis(200));
        let (_, pk5, karma5) = read_char_pvp_pk_karma_ro(&db_path, "HeadlessPkK")?;
        if pk5 != 5 || karma5 <= 0 {
            return Err(format!("expected pk=5 karma>0 before negative control, got pk={pk5} karma={karma5}"));
        }

        let kill_pkk_with_pka = |k: &mut C4WireClient, a: &mut C4WireClient| -> Result<usize, String> {
            admin_teleport_and_appear(k, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            admin_teleport_and_appear(a, OPEN_SPOT.0 + 120, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            select_target(a, pkk_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            let seq_k = k.next_seq();
            let deadline = Instant::now() + Duration::from_secs(25);
            while Instant::now() < deadline {
                let _ = a.skill_use(1230, true, false);
                k.pump(Duration::from_millis(900));
                if k.packets_from(seq_k).any(|p| {
                    p.opcode == Some(0x06)
                        && p.body.len() >= 5
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == pkk_id
                }) {
                    k.pump(Duration::from_millis(300));
                    let spawns = k.packets_from(seq_k).filter(|p| p.opcode == Some(0x0b)).count();
                    return Ok(spawns);
                }
            }
            Err("HeadlessPkA failed to kill HeadlessPkK within 25s".to_string())
        };

        // Negative control: PK=5 with karma>0 (2400 -> 24% bag rate over 70 cloaks) MUST drop 0 items.
        let spawn_pk5 = kill_pkk_with_pka(&mut pkk, &mut pka)?;
        let after_pk5_items = count_non_adena_items_ro(&db_path, "HeadlessPkK")?;
        if spawn_pk5 != 0 || after_pk5_items != before_pk_items {
            return Err(format!(
                "PK=5 negative control dropped items: spawn_0x0b={spawn_pk5}, items={before_pk_items}->{after_pk5_items}"
            ));
        }
        pkk.logout_graceful(Duration::from_secs(2));

        // Positive control + exact cap 5 on a fresh PK=6 killer (`HeadlessPkP`) who has NOT died first
        // (dying at PK=5 washes karma=2400 down to 0, leaving only 840 karma = 5% rate after kill 6;
        // a fresh 6-PK killer holds karma=3240 -> 30% bag rate over 70 cloaks -> P(<5 raw hits)<1e-6).
        let (mut pkp, _) = login_or_create_char(game_port, "headless_pkp", "HeadlessPkP", 0, timeout)?;
        let pkp_id = pkp.actor_id().ok_or("missing pkp actor_id")?;
        admin_set_level(&mut pkp, 60, timeout)?;
        admin_give_adena(&mut pkp, "HeadlessPkP", 500_000, timeout)?;
        let swords_p = admin_shop_buy(&mut pkp, "weapon-none", 2, 1, timeout)?;
        let sword_p = swords_p.iter().find(|i| i.item_id == 2).ok_or("Long Sword (2) missing for pkp")?;
        pkp.use_item(sword_p.object_id)?;
        pkp.pump(Duration::from_millis(120));
        let _ = buy_n_nonstackable(&mut pkp, "armor-none", 53, 70, timeout)?;
        let before_pk6_items = count_non_adena_items_ro(&db_path, "HeadlessPkP")?;
        if before_pk6_items < 70 {
            return Err(format!("HeadlessPkP expected >=70 non-adena items, got {before_pk6_items}"));
        }
        for kill_idx in 1..=6 {
            pk_kill_once(&mut pkp, &mut pkv)
                .map_err(|e| format!("PK6 kill {kill_idx}/6 failed: {e}"))?;
        }
        pkp.pump(Duration::from_millis(200));
        let (_, pk6, karma6) = read_char_pvp_pk_karma_ro(&db_path, "HeadlessPkP")?;
        if pk6 != 6 || karma6 < 2900 {
            return Err(format!("expected pk=6 karma>=2900 before positive control, got pk={pk6} karma={karma6}"));
        }
        let kill_pk_target_with_pka = |target_id: i32, k: &mut C4WireClient, a: &mut C4WireClient| -> Result<usize, String> {
            admin_teleport_and_appear(k, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            admin_teleport_and_appear(a, OPEN_SPOT.0 + 120, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            select_target(a, target_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            let seq_k = k.next_seq();
            let deadline = Instant::now() + Duration::from_secs(25);
            while Instant::now() < deadline {
                let _ = a.skill_use(1230, true, false);
                k.pump(Duration::from_millis(900));
                if k.packets_from(seq_k).any(|p| {
                    p.opcode == Some(0x06)
                        && p.body.len() >= 5
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == target_id
                }) {
                    k.pump(Duration::from_millis(300));
                    let spawns = k.packets_from(seq_k).filter(|p| p.opcode == Some(0x0b)).count();
                    return Ok(spawns);
                }
            }
            Err(format!("HeadlessPkA failed to kill {target_id} within 25s"))
        };
        let spawn_pk6 = kill_pk_target_with_pka(pkp_id, &mut pkp, &mut pka)?;
        let after_pk6_items = count_non_adena_items_ro(&db_path, "HeadlessPkP")?;
        let dropped_pk6 = before_pk6_items - after_pk6_items;
        if dropped_pk6 != 5 || spawn_pk6 != 5 {
            return Err(format!(
                "PK=6 positive control/exact cap-5 failed: karma={karma6}, spawn_0x0b={spawn_pk6}, dropped={dropped_pk6} (expected 5; items {before_pk6_items}->{after_pk6_items})"
            ));
        }
        pkp.logout_graceful(Duration::from_secs(2));
        pkv.logout_graceful(Duration::from_secs(2));

        // 2. White player mob death drop: Lv4 negative control vs Lv5 positive control (cap 5) vs player-killer negative control.
        let (mut wd, _) = login_or_create_char(game_port, "headless_wd1", "HeadlessWd1", 0, timeout)?;
        let wd_id = wd.actor_id().ok_or("missing wd1 actor_id")?;
        admin_set_level(&mut wd, 4, timeout)?;
        admin_give_adena(&mut wd, "HeadlessWd1", 200_000, timeout)?;
        // Buy 28 Cotton Cloaks (70% drop chance each) -> P(<5 raw hits) < 1e-9.
        let _ = buy_n_nonstackable(&mut wd, "armor-none", 53, 28, timeout)?;
        let wd_before_lv4 = count_non_adena_items_ro(&db_path, "HeadlessWd1")?;
        if wd_before_lv4 < 28 {
            return Err(format!("HeadlessWd1 expected >=28 non-adena items, got {wd_before_lv4}"));
        }

        let die_to_hostile_mob = |c: &mut C4WireClient, cid: i32| -> Result<usize, String> {
            admin_teleport_and_appear(c, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
            let h_mob = wait_for_mob(c, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 2500.0, timeout)?;
            let seq_die = c.next_seq();
            admin_teleport_and_appear(c, h_mob.x, h_mob.y, h_mob.z, timeout)?;
            wait_for_die_on(c, seq_die, cid, Duration::from_secs(30))?;
            c.pump(Duration::from_millis(300));
            Ok(c.packets_from(seq_die).filter(|p| p.opcode == Some(0x0b)).count())
        };

        // Negative control: Lv4 white player killed by mob -> 0 drops.
        let spawn_lv4 = die_to_hostile_mob(&mut wd, wd_id)?;
        let wd_after_lv4 = count_non_adena_items_ro(&db_path, "HeadlessWd1")?;
        if spawn_lv4 != 0 || wd_after_lv4 != wd_before_lv4 {
            return Err(format!(
                "Lv4 white mob death negative control dropped items: spawn_0x0b={spawn_lv4}, items={wd_before_lv4}->{wd_after_lv4}"
            ));
        }

        // Positive control + exact cap 5: Lv5 white player killed by mob -> exactly 5 drops.
        restart_to_town(&mut wd, wd_id, timeout)?;
        admin_set_level(&mut wd, 5, timeout)?;
        let spawn_lv5 = die_to_hostile_mob(&mut wd, wd_id)?;
        let wd_after_lv5 = count_non_adena_items_ro(&db_path, "HeadlessWd1")?;
        let dropped_lv5 = wd_after_lv4 - wd_after_lv5;
        if dropped_lv5 != 5 || spawn_lv5 != 5 {
            return Err(format!(
                "Lv5 white mob death positive control/exact cap-5 failed: spawn_0x0b={spawn_lv5}, dropped={dropped_lv5} (expected 5; items {wd_after_lv4}->{wd_after_lv5})"
            ));
        }

        // Negative control: Lv5 white player killed by another player -> 0 drops.
        restart_to_town(&mut wd, wd_id, timeout)?;
        admin_set_level(&mut wd, 5, timeout)?;
        admin_teleport_and_appear(&mut wd, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut pka, OPEN_SPOT.0 + 120, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut pka, wd_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let seq_w_pvp = wd.next_seq();
        let _ = pka.skill_use(1230, true, false);
        wait_for_die_on(&mut wd, seq_w_pvp, wd_id, Duration::from_secs(15))?;
        wd.pump(Duration::from_millis(300));
        let spawn_w_pvp = wd.packets_from(seq_w_pvp).filter(|p| p.opcode == Some(0x0b)).count();
        let wd_after_pvp = count_non_adena_items_ro(&db_path, "HeadlessWd1")?;
        if spawn_w_pvp != 0 || wd_after_pvp != wd_after_lv5 {
            return Err(format!(
                "white Lv5 player-kill negative control dropped items: spawn_0x0b={spawn_w_pvp}, items={wd_after_lv5}->{wd_after_pvp}"
            ));
        }
        wd.logout_graceful(Duration::from_secs(2));
        pka.logout_graceful(Duration::from_secs(2));

        Ok(format!(
            "PK=5 dropped=0, PK=6 dropped={dropped_pk6} (cap<=5), Lv4 mob dropped=0, Lv5 mob dropped={dropped_lv5} (cap<=5), white player-kill dropped=0; core defaults 1%/cap5/PK>=6 verified live"
        ))
    })();

    drop(harness);
    live_res.map_err(|e| fail_ev("live PK>=6 / cap-5 / white mob drop verification failed", e))
}

fn check_4_9_pvp_flag_duration_20s(
    game_port: u16,
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // Core constant and phase checks matching `l2_c4_rules_core::pvp::pvp_flag_phase`.
    if PVP_FLAG_MS != 20_000 {
        gaps.push(format!("PVP_FLAG_MS={PVP_FLAG_MS}ms (expected 20000ms)"));
    }
    let (phase_active, _, flagged_active) = pvp_flag_phase(10_000, 0, PVP_FLAG_MS, true);
    if phase_active != "active" || !flagged_active {
        gaps.push(format!("pvp_flag_phase_10s_expected_active(got={phase_active},flagged={flagged_active})"));
    }
    let (phase_blink, _, flagged_blink) = pvp_flag_phase(17_000, 0, PVP_FLAG_MS, true);
    if phase_blink != "blink" || phase_blink == "inactive" || !flagged_blink {
        gaps.push(format!("pvp_flag_phase_17s_expected_blink(got={phase_blink},flagged={flagged_blink})"));
    }
    let (phase_inactive, _, flagged_inactive) = pvp_flag_phase(21_000, 0, PVP_FLAG_MS, true);
    if phase_inactive != "inactive" || flagged_inactive {
        gaps.push(format!("pvp_flag_phase_21s_expected_inactive(got={phase_inactive},flagged={flagged_inactive})"));
    }
    if PVP_FLAG_BLINK_MS != 5_000 {
        gaps.push(format!("PVP_FLAG_BLINK_MS={PVP_FLAG_BLINK_MS}ms (expected 5000ms)"));
    }

    let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;
    let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    admin_set_level(c2, 20, timeout).map_err(fail_msg)?;

    // Negative 1 (Peace Zone): even with ctrl=true, attacking white c2 inside Giran peace zone
    // must be refused with the peace-zone chat message, 0 HP+CP damage, and c1 unflagged.
    let seq_pz_c1 = admin_teleport_and_appear(c1, GIRAN_PEACE_SPOT.0, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout).map_err(fail_msg)?;
    let hp_pz_before = latest_actor_hp_plus_cp(c2, c2_id, 0);
    let seq_pz_c2 = c2.next_seq();
    select_target(c1, c2_id, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout).map_err(fail_msg)?;
    let seq_pz_atk = c1.next_seq();
    c1.attack(c2_id, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, true).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(700));
    c2.pump(Duration::from_millis(300));
    let pz_refused = c1.packets_from(seq_pz_atk).any(|p| {
        p.opcode == Some(0x4a)
            && crate::wire_client::decode_speak(&p.body)
                .is_ok_and(|sp| sp.text.to_ascii_lowercase().contains("peace zone"))
    });
    let hp_pz_after = latest_actor_hp_plus_cp(c2, c2_id, seq_pz_c2).or(hp_pz_before);
    let pz_c1_flag = latest_user_info_for(c1, c1_id, seq_pz_c1)
        .or_else(|| latest_user_info_for(c1, c1_id, 0))
        .map(|ui| ui.pvp_flag);
    stop_auto_attack(c1, GIRAN_PEACE_SPOT).map_err(fail_msg)?;
    if !pz_refused {
        gaps.push("neg1_peace_zone_attack_missing_peace_zone_refusal_chat".to_string());
    }
    if hp_pz_before.is_none() {
        gaps.push("neg1_peace_zone_missing_c2_hp_cp".to_string());
    } else if hp_pz_before.zip(hp_pz_after).is_some_and(|(b, a)| a < b) {
        gaps.push(format!("neg1_peace_zone_dealt_damage({hp_pz_before:?}->{hp_pz_after:?})"));
    }
    match pz_c1_flag {
        Some(0) => {}
        Some(f) => gaps.push(format!("neg1_peace_zone_flagged_attacker(pvp_flag={f})")),
        None => gaps.push("neg1_peace_zone_missing_c1_userinfo".to_string()),
    }

    // Move to open field outside peace zone.
    let seq_tp1 = admin_teleport_and_appear(c1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(fail_msg)?;
    if let Some(ui_init) = latest_user_info_for(c1, c1_id, seq_tp1)
        && ui_init.pvp_flag != 0
    {
        gaps.push(format!("c1_started_already_flagged(pvp_flag={})", ui_init.pvp_flag));
    }

    // Negative 2 (No-Ctrl on white): attacking white unflagged c2 with ctrl=false must be refused.
    let hp_nc_before = latest_actor_hp_plus_cp(c2, c2_id, 0);
    let seq_nc_c2 = c2.next_seq();
    select_target(c1, c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(fail_msg)?;
    let seq_nc_atk = c1.next_seq();
    c1.attack(c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, false).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(700));
    c2.pump(Duration::from_millis(300));
    let nc_refused = c1.packets_from(seq_nc_atk).any(|p| p.opcode == Some(0x25));
    let hp_nc_after = latest_actor_hp_plus_cp(c2, c2_id, seq_nc_c2).or(hp_nc_before);
    let nc_c1_flag = latest_user_info_for(c1, c1_id, seq_tp1)
        .or_else(|| latest_user_info_for(c1, c1_id, 0))
        .map(|ui| ui.pvp_flag);
    stop_auto_attack(c1, OPEN_SPOT).map_err(fail_msg)?;
    if !nc_refused {
        gaps.push("neg2_no_ctrl_white_attack_not_refused".to_string());
    }
    if hp_nc_before.is_none() {
        gaps.push("neg2_no_ctrl_missing_c2_hp_cp".to_string());
    } else if hp_nc_before.zip(hp_nc_after).is_some_and(|(b, a)| a < b) {
        gaps.push(format!("neg2_no_ctrl_white_dealt_damage({hp_nc_before:?}->{hp_nc_after:?})"));
    }
    match nc_c1_flag {
        Some(0) => {}
        Some(f) => gaps.push(format!("neg2_no_ctrl_white_flagged_attacker(pvp_flag={f})")),
        None => gaps.push("neg2_no_ctrl_white_missing_c1_userinfo".to_string()),
    }

    // Positive (Flag -> Damage -> Repeat-Hit Refresh -> Blink -> Clear):
    // Re-position c1 next to c2, hit once (ctrl=true) verifying real HP loss + flag=1,
    // stop immediately, wait 6s, hit a second time (refresh!), stop immediately,
    // then verify blink (2) at 13.5..=17.5s and clear (0) at 18.5..=21.5s after hit 2.
    admin_teleport_and_appear(c1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(fail_msg)?;
    select_target(c1, c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(fail_msg)?;

    let hp_hit1_before = latest_actor_hp_plus_cp(c2, c2_id, 0);
    let seq_hit1_c2 = c2.next_seq();
    let mut cursor = c1.next_seq();
    let mut flag_start1: Option<Instant> = None;
    let mut saw_flag = false;
    let mut saw_blink = false;
    let mut blink_elapsed: Option<f64> = None;
    let mut clear_elapsed: Option<f64> = None;
    let mut last_sysmsg: Option<i32> = None;
    let mut cleared_early_after_refresh = false;
    let wait_flag_until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < wait_flag_until && !saw_flag {
        c1.attack(c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, true).map_err(fail_msg)?;
        let _ = c1.poll_packet(Duration::from_millis(220));
        let _ = c2.poll_packet(Duration::from_millis(80));
        for pkt in c1.packets_from(cursor) {
            cursor = pkt.seq.saturating_add(1);
            if pkt.opcode == Some(0x64)
                && let Ok(sm) = decode_system_message(&pkt.body)
            {
                last_sysmsg = Some(sm.message_id);
            }
            if pkt.opcode == Some(0x04)
                && let Ok(ui) = decode_user_info(&pkt.body)
                && ui.actor_id == c1_id
                && ui.pvp_flag == 1
            {
                saw_flag = true;
                flag_start1 = Some(Instant::now());
                break;
            }
        }
    }
    if saw_flag {
        // Wait up to 4s for at least one hit to land (avoids single-swing evasion flakiness),
        // then stop immediately before running the 6s wait + refresh hit.
        let hit1_deadline = Instant::now() + Duration::from_secs(4);
        let mut hp_hit1_after = latest_actor_hp_plus_cp(c2, c2_id, seq_hit1_c2).or(hp_hit1_before);
        while Instant::now() < hit1_deadline
            && !hp_hit1_before.zip(hp_hit1_after).is_some_and(|(b, a)| a < b)
        {
            let _ = c1.attack(c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, true);
            c1.pump(Duration::from_millis(200));
            c2.pump(Duration::from_millis(300));
            hp_hit1_after = latest_actor_hp_plus_cp(c2, c2_id, seq_hit1_c2).or(hp_hit1_before);
        }
        stop_auto_attack(c1, OPEN_SPOT).map_err(fail_msg)?;
        if !hp_hit1_before.zip(hp_hit1_after).is_some_and(|(b, a)| a < b) {
            gaps.push(format!(
                "pos_hit1_did_not_damage_c2({hp_hit1_before:?}->{hp_hit1_after:?})"
            ));
        }

        // Wait ~6s, confirm still flagged, then deliver hit 2 to refresh the 20s flag timer.
        std::thread::sleep(Duration::from_secs(6));
        c1.pump(Duration::from_millis(120));
        let t0_first = flag_start1.unwrap_or_else(Instant::now);
        let still_flagged = latest_user_info_for(c1, c1_id, 0).is_some_and(|ui| ui.pvp_flag != 0);
        if !still_flagged {
            gaps.push(format!("pos_flag_dropped_before_refresh_at_{:.1}s", t0_first.elapsed().as_secs_f64()));
        }

        admin_teleport_and_appear(c1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(fail_msg)?;
        select_target(c1, c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(fail_msg)?;
        let seq_hit2 = c1.next_seq();
        c1.attack(c2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, true).map_err(fail_msg)?;
        let t_hit2 = Instant::now();
        c1.pump(Duration::from_millis(400));
        stop_auto_attack(c1, OPEN_SPOT).map_err(fail_msg)?;

        let mut exp_cursor = seq_hit2;
        let deadline = t_hit2 + Duration::from_secs(24);
        while Instant::now() < deadline {
            let _ = c1.poll_packet(Duration::from_millis(200));
            for pkt in c1.packets_from(exp_cursor) {
                exp_cursor = pkt.seq.saturating_add(1);
                if pkt.opcode == Some(0x04)
                    && let Ok(ui) = decode_user_info(&pkt.body)
                    && ui.actor_id == c1_id
                {
                    let el = t_hit2.elapsed().as_secs_f64();
                    if ui.pvp_flag == 2 {
                        saw_blink = true;
                        if blink_elapsed.is_none() {
                            blink_elapsed = Some(el);
                        }
                    } else if ui.pvp_flag == 0 && clear_elapsed.is_none() {
                        if el < 17.5 {
                            cleared_early_after_refresh = true;
                        }
                        clear_elapsed = Some(el);
                    }
                }
            }
            if clear_elapsed.is_some() {
                break;
            }
        }
    }

    if !saw_flag {
        gaps.push(format!("live_pvp_hit_did_not_set_pvpFlag_1(last_sysmsg={last_sysmsg:?})"));
    } else if let Some(secs) = clear_elapsed {
        if cleared_early_after_refresh {
            gaps.push(format!("repeat_hit_did_not_refresh_flag_cleared_early_at={secs:.2}s"));
        } else if !(18.5..=21.5).contains(&secs) {
            gaps.push(format!("live_pvp_flag_duration_after_refresh={secs:.2}s (expected 20.0+-1.5s)"));
        }
        match blink_elapsed {
            Some(bs) if (13.5..=17.5).contains(&bs) => {}
            Some(bs) => gaps.push(format!("live_pvp_flag_blink_at={bs:.2}s (expected 13.5..=17.5s)")),
            None => gaps.push("missing_pvp_flag_blink_phase_2".to_string()),
        }
    } else {
        gaps.push("live_pvp_flag_did_not_clear_within_24s_after_refresh".to_string());
    }

    // Negative 3 (Red target): spawn two temp accounts so c1/c2 remain white.
    // red_a PK-kills red_v to legitimately gain karma >= 240 (zero SQL writes).
    if saw_flag {
        let red_res = (|| -> Result<(), String> {
            let (mut red_a, _) = login_or_create_char(game_port, "headless_reda", "HeadlessRedA", 0, timeout)?;
            let (mut red_v, _) = login_or_create_char(game_port, "headless_redv", "HeadlessRedV", 0, timeout)?;
            let red_a_id = red_a.actor_id().ok_or("missing red_a actor_id")?;
            let red_v_id = red_v.actor_id().ok_or("missing red_v actor_id")?;
            admin_set_level(&mut red_a, 25, timeout)?;
            admin_set_level(&mut red_v, 1, timeout)?;
            admin_full_buff(&mut red_a, timeout)?;
            admin_give_adena(&mut red_a, "HeadlessRedA", 500_000, timeout)?;
            let ra_items = admin_shop_buy(&mut red_a, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)?;
            if let Some(wpn) = ra_items.iter().find(|i| i.item_id == SWORD_OF_REVOLUTION_ID) {
                red_a.use_item(wpn.object_id)?;
                red_a.pump(Duration::from_millis(150));
            }
            admin_teleport_and_appear(&mut red_a, OPEN_SPOT.0 + 120, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            admin_teleport_and_appear(&mut red_v, OPEN_SPOT.0 + 160, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            kill_target_player(&mut red_a, &mut red_v, red_v_id, (OPEN_SPOT.0 + 160, OPEN_SPOT.1, OPEN_SPOT.2), true, timeout)?;
            red_a.pump(Duration::from_millis(300));
            let karma_after_pk = latest_user_info_for(&red_a, red_a_id, 0).map_or(0, |ui| ui.karma);
            if karma_after_pk < 240 {
                red_a.close_now();
                red_v.close_now();
                return Err(format!("red_a failed to gain PK karma >= 240 (got {karma_after_pk})"));
            }

            // White c1 attacks red_a with ctrl=false outside peace zone: damage lands, c1 stays pvp_flag == 0.
            let seq_c1_red = admin_teleport_and_appear(c1, OPEN_SPOT.0 + 80, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            red_a.pump(Duration::from_millis(200));
            let red_hp_before = latest_actor_hp_plus_cp(&red_a, red_a_id, 0);
            let seq_ra_atk = red_a.next_seq();
            select_target(c1, red_a_id, OPEN_SPOT.0 + 120, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            let red_hit_deadline = Instant::now() + Duration::from_secs(5);
            let mut red_hp_after = red_hp_before;
            while Instant::now() < red_hit_deadline
                && !red_hp_before.zip(red_hp_after).is_some_and(|(b, a)| a < b)
            {
                c1.attack(red_a_id, OPEN_SPOT.0 + 120, OPEN_SPOT.1, OPEN_SPOT.2, false)?;
                c1.pump(Duration::from_millis(250));
                red_a.pump(Duration::from_millis(350));
                red_hp_after = latest_actor_hp_plus_cp(&red_a, red_a_id, seq_ra_atk).or(red_hp_before);
            }
            let c1_flag_vs_red = latest_user_info_for(c1, c1_id, seq_c1_red)
                .or_else(|| latest_user_info_for(c1, c1_id, 0))
                .ok_or_else(|| "missing c1 UserInfo after attacking red target".to_string())?
                .pvp_flag;
            stop_auto_attack(c1, (OPEN_SPOT.0 + 80, OPEN_SPOT.1, OPEN_SPOT.2))?;
            if !red_hp_before.zip(red_hp_after).is_some_and(|(b, a)| a < b) {
                red_a.close_now();
                red_v.close_now();
                return Err(format!("no-ctrl attack on red target did not land damage ({red_hp_before:?}->{red_hp_after:?})"));
            }
            if c1_flag_vs_red != 0 {
                red_a.close_now();
                red_v.close_now();
                return Err(format!("attacking red target wrongly flagged c1 (pvp_flag={c1_flag_vs_red})"));
            }

            // Inside Giran peace zone, even attacking red_a with ctrl=true must be refused with peace-zone message.
            admin_teleport_and_appear(c1, GIRAN_PEACE_SPOT.0, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;
            admin_teleport_and_appear(&mut red_a, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;
            let seq_ra_pz = red_a.next_seq();
            let red_pz_before = latest_actor_hp_plus_cp(&red_a, red_a_id, 0);
            select_target(c1, red_a_id, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;
            let seq_pz_red = c1.next_seq();
            c1.attack(red_a_id, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, true)?;
            c1.pump(Duration::from_millis(600));
            red_a.pump(Duration::from_millis(200));
            let red_pz_refused = c1.packets_from(seq_pz_red).any(|p| {
                p.opcode == Some(0x4a)
                    && crate::wire_client::decode_speak(&p.body)
                        .is_ok_and(|sp| sp.text.to_ascii_lowercase().contains("peace zone"))
            });
            let red_pz_after = latest_actor_hp_plus_cp(&red_a, red_a_id, seq_ra_pz).or(red_pz_before);
            stop_auto_attack(c1, GIRAN_PEACE_SPOT)?;
            red_a.logout_graceful(Duration::from_secs(2));
            red_v.logout_graceful(Duration::from_secs(2));
            if red_pz_before.is_none()
                || !red_pz_refused
                || red_pz_before.zip(red_pz_after).is_some_and(|(b, a)| a < b)
            {
                return Err(format!("peace-zone red-target attack was not refused (refused={red_pz_refused}, ehp={red_pz_before:?}->{red_pz_after:?})"));
            }
            Ok(())
        })();
        if let Err(e) = red_res {
            gaps.push(format!("neg3_red_target_failed: {e}"));
        }
    }

    if !gaps.is_empty() {
        return Err(fail_ev(
            format!("PvP flag Double-Lock check failed (saw_flag={saw_flag}, saw_blink={saw_blink}, blink={blink_elapsed:?}, clear={clear_elapsed:?})"),
            gaps.join("; "),
        ));
    }
    Ok(format!("PvP flag Double-Lock ok: peace/no-ctrl/red-target controls passed, repeat-hit refreshed timer, blink={blink_elapsed:?}s, clear={clear_elapsed:?}s, PVP_FLAG_MS={PVP_FLAG_MS}"))
}

fn check_live_pvp_pk_karma_wash(config: &OracleConfig, timeout: Duration) -> Result<String, (String, Option<String>)> {
    let env = crate::oracles::oracle_env();
    let ini = format!(
        "{}\n[General]\nexpRate = 250\n",
        crate::oracles::oracle_base_ini_content()
    );
    let opts = crate::server_harness::HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d0-pvp-wash-",
        ..crate::server_harness::HarnessOptions::default()
    };
    let mut harness = crate::server_harness::ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(|e| fail_ev("spawn expRate=250 PvP/PK/karma-wash server failed", e))?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, String> {
        let (mut p1, _) = login_or_create_char(game_port, "headless_p1", "HeadlessPvpA", 0, timeout)?;
        let (mut p2, _) = login_or_create_char(game_port, "headless_p2", "HeadlessPvpB", 0, timeout)?;
        let p1_id = p1.actor_id().ok_or("missing p1 actor_id")?;
        let p2_id = p2.actor_id().ok_or("missing p2 actor_id")?;

        admin_set_level(&mut p1, 15, timeout)?;
        admin_set_level(&mut p2, 15, timeout)?;

        // Phase A — Mutual PvP Kill: p1 hits p2 unfarmed/unbuffed (ctrl=true -> flagged),
        // p2 hits back (flagged), then p1 buffs + equips D-grade sword, casts live hostile
        // Power Strike (3), and kills p2.
        admin_teleport_and_appear(&mut p1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut p2, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let seq_p1_a = p1.next_seq();
        select_target(&mut p1, p2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        p1.attack(p2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
        let p1_flagged = p1
            .wait_packet(seq_p1_a, Duration::from_secs(5), |p| {
                p.opcode == Some(0x04)
                    && decode_user_info(&p.body)
                        .is_ok_and(|ui| ui.actor_id == p1_id && ui.pvp_flag != 0)
            })
            .is_ok();
        stop_auto_attack(&mut p1, OPEN_SPOT)?;
        if !p1_flagged {
            return Err("Phase A failed: p1 did not become flagged after hitting p2".to_string());
        }
        // Make p2 flag by hitting p1 back (ctrl=false works since p1 is already flagged!).
        let seq_p2_a = p2.next_seq();
        select_target(&mut p2, p1_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        p2.attack(p1_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, false)?;
        let p2_flagged = p2
            .wait_packet(seq_p2_a, Duration::from_secs(5), |p| {
                p.opcode == Some(0x04)
                    && decode_user_info(&p.body)
                        .is_ok_and(|ui| ui.actor_id == p2_id && ui.pvp_flag != 0)
            })
            .is_ok();
        stop_auto_attack(&mut p2, (OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2))?;
        if !p2_flagged {
            return Err("Phase A failed: p2 did not become flagged after hitting flagged p1 back".to_string());
        }
        // Now raise p1 to Lv 20 (D-grade expertise, zero grade penalty!), buff p1,
        // and equip Sword of Revolution (129) for Phase A kill + Phases B & C.
        admin_set_level(&mut p1, 20, timeout)?;
        admin_full_buff(&mut p1, timeout)?;
        admin_give_adena(&mut p1, "HeadlessPvpA", 500_000, timeout)?;
        let p1_items = admin_shop_buy(&mut p1, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)?;
        if let Some(wpn) = p1_items.iter().find(|i| i.item_id == SWORD_OF_REVOLUTION_ID) {
            p1.use_item(wpn.object_id)?;
            p1.pump(Duration::from_millis(150));
        }
        // Cast live hostile skill Power Strike (3) against flagged p2 before finishing melee kill.
        admin_teleport_and_appear(&mut p1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut p2, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut p1, p2_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let seq_ps = p1.next_seq();
        p1.skill_use(3, true, false)?;
        let saw_power_strike = p1
            .wait_packet(seq_ps, Duration::from_secs(5), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|m| m.actor_id == p1_id && m.skill_id == 3)
            })
            .is_ok();
        if !saw_power_strike {
            return Err("Phase A failed: hostile Power Strike (3) against flagged p2 did not emit MagicSkillUse (0x48)".to_string());
        }
        p1.pump(Duration::from_millis(600));
        p2.pump(Duration::from_millis(300));
        // Finish p2 via melee only if still alive after Power Strike.
        let p2_already_dead = p2.packets_from(seq_p2_a).any(|p| p.opcode == Some(0x06));
        if !p2_already_dead {
            kill_target_player(&mut p1, &mut p2, p2_id, (OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2), true, timeout)?;
        }
        p1.pump(Duration::from_millis(400));
        let (db_pvp_a, db_pk_a, db_karma_a) = read_char_pvp_pk_karma_ro(&db_path, "HeadlessPvpA")?;
        let ui_p1_a = latest_user_info_for(&p1, p1_id, 0).ok_or("Phase A missing p1 UserInfo")?;
        if db_pvp_a != 1 || db_pk_a != 0 || db_karma_a != 0 || ui_p1_a.pvp != 1 || ui_p1_a.pk != 0 || ui_p1_a.karma != 0 {
            return Err(format!(
                "Phase A tally mismatch: db=({db_pvp_a},{db_pk_a},{db_karma_a}) wire=({},{},{}) expected=(1,0,0)",
                ui_p1_a.pvp, ui_p1_a.pk, ui_p1_a.karma
            ));
        }
        // Respawn p2 cleanly in town (Revive 0x07 or TeleportToLocation 0x28).
        let seq_resp_a = p2.next_seq();
        p2.restart_point(0)?;
        p2.wait_packet(seq_resp_a, timeout, |p| p.opcode == Some(0x07) || p.opcode == Some(0x28))?;
        p2.pump(Duration::from_millis(300));
        let p2_alive_hp = latest_actor_hp(&p2, p2_id, seq_resp_a)
            .or_else(|| latest_user_info_for(&p2, p2_id, 0).and_then(|ui| u32::try_from(ui.hp).ok()));
        if !p2_alive_hp.is_some_and(|hp| hp > 0) {
            return Err(format!("Phase A respawn failed: p2 not alive with hp > 0 (got {p2_alive_hp:?})"));
        }

        // Phase B — Unflagged PK Kill: p2 returns white (pvp_flag==0), p1 kills p2 with ctrl=true.
        admin_teleport_and_appear(&mut p1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let _ = admin_teleport_and_appear(&mut p2, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let p2_b_ui = latest_user_info_for(&p2, p2_id, 0)
            .ok_or_else(|| "Phase B missing p2 UserInfo after death+respawn".to_string())?;
        if p2_b_ui.pvp_flag != 0 {
            return Err(format!("Phase B failed: p2 still flagged after death+respawn (pvp_flag={})", p2_b_ui.pvp_flag));
        }
        kill_target_player(&mut p1, &mut p2, p2_id, (OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2), true, timeout)?;
        p1.pump(Duration::from_millis(400));
        let (db_pvp_b, db_pk_b, db_karma_b) = read_char_pvp_pk_karma_ro(&db_path, "HeadlessPvpA")?;
        let ui_p1_b = latest_user_info_for(&p1, p1_id, 0).ok_or("Phase B missing p1 UserInfo")?;
        if db_pvp_b != 1 || db_pk_b != 1 || db_karma_b < 240 || ui_p1_b.pvp != 1 || ui_p1_b.pk != 1 || ui_p1_b.karma != db_karma_b {
            return Err(format!(
                "Phase B PK/karma mismatch: db=({db_pvp_b},{db_pk_b},{db_karma_b}) wire=({},{},{}) expected=(1,1,>=240)",
                ui_p1_b.pvp, ui_p1_b.pk, ui_p1_b.karma
            ));
        }
        let seq_resp_b = p2.next_seq();
        p2.restart_point(0)?;
        p2.wait_packet(seq_resp_b, timeout, |p| p.opcode == Some(0x07) || p.opcode == Some(0x28))?;
        p2.pump(Duration::from_millis(300));
        let p2_resp_hp = latest_actor_hp(&p2, p2_id, seq_resp_b)
            .or_else(|| latest_user_info_for(&p2, p2_id, 0).and_then(|ui| u32::try_from(ui.hp).ok()));
        if !p2_resp_hp.is_some_and(|hp| hp > 0) {
            return Err(format!("Phase B respawn failed: p2 not alive with hp > 0 (got {p2_resp_hp:?})"));
        }
        p2.logout_graceful(Duration::from_secs(2));

        // Phase C — Live Mob Karma Wash: red p1 kills Gora Werewolves (12) (or nearest
        // visible live attackable mob if template 12 spawns are exhausted) until karma == 0.
        admin_teleport_and_appear(&mut p1, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let mut cur_karma = db_karma_b;
        let mut killed_ids = BTreeSet::new();
        let mut karma_drops = 0usize;
        for _attempt in 0..25 {
            if cur_karma == 0 {
                break;
            }
            let exclude: std::collections::HashSet<i32> = killed_ids.iter().copied().collect();
            let mob = match wait_for_mob(&mut p1, GORA_WEREWOLF_ID, true, &exclude, 3000.0, Duration::from_secs(2)) {
                Ok(m) => m,
                Err(_) => {
                    let mut dead = exclude.clone();
                    for pkt in p1.packet_log() {
                        if pkt.opcode == Some(0x06) && pkt.body.len() >= 5 {
                            let id = i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]);
                            dead.insert(id);
                        }
                    }
                    let (ax, ay, _) = p1.actor_loc();
                    let mut best: Option<(f64, crate::wire_client::NpcInfoHeader)> = None;
                    for pkt in p1.packet_log() {
                        if pkt.opcode != Some(0x16) {
                            continue;
                        }
                        if let Ok(info) = crate::wire_client::decode_npc_info_header(&pkt.body)
                            && info.attackable != 0
                            && !dead.contains(&info.object_id)
                        {
                            let d = dist_2d(ax, ay, info.x, info.y);
                            if d <= 3000.0 && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                                best = Some((d, info));
                            }
                        }
                    }
                    best.map(|(_, m)| m)
                        .ok_or_else(|| format!("Phase C no live attackable mob within 3000u at karma={cur_karma} (killed={})", killed_ids.len()))?
                }
            };
            killed_ids.insert(mob.object_id);
            let die_seq = p1.next_seq();
            select_target(&mut p1, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
            let kill_deadline = Instant::now() + Duration::from_secs(12);
            let mut last_atk = Instant::now() - Duration::from_secs(1);
            while Instant::now() < kill_deadline {
                if last_atk.elapsed() >= Duration::from_millis(600) {
                    let _ = p1.attack(mob.object_id, mob.x, mob.y, mob.z, false);
                    last_atk = Instant::now();
                }
                let _ = p1.poll_packet(Duration::from_millis(120));
                if p1.packets_from(die_seq).any(|p| {
                    p.opcode == Some(0x06)
                        && p.body.len() >= 5
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]])
                            == mob.object_id
                }) {
                    break;
                }
            }
            p1.pump(Duration::from_millis(250));
            let (_, _, next_db_karma) = read_char_pvp_pk_karma_ro(&db_path, "HeadlessPvpA")?;
            if next_db_karma < cur_karma {
                karma_drops += 1;
                cur_karma = next_db_karma;
            }
        }
        let (db_pvp_c, db_pk_c, _) = read_char_pvp_pk_karma_ro(&db_path, "HeadlessPvpA")?;
        let ui_p1_c = latest_user_info_for(&p1, p1_id, 0).ok_or("Phase C missing p1 UserInfo")?;
        p1.logout_graceful(Duration::from_secs(2));
        if cur_karma != 0
            || ui_p1_c.karma != 0
            || karma_drops == 0
            || db_pvp_c != 1
            || db_pk_c != 1
            || ui_p1_c.pvp != 1
            || ui_p1_c.pk != 1
        {
            return Err(format!(
                "Phase C karma wash incomplete: db=({db_pvp_c},{db_pk_c},{cur_karma}) wire=({},{},{}) drops={karma_drops} kills={}",
                ui_p1_c.pvp,
                ui_p1_c.pk,
                ui_p1_c.karma,
                killed_ids.len()
            ));
        }
        Ok(format!(
            "Mutual PvP kill (pvp=1,pk=0,karma=0), unflagged PK kill (pvp=1,pk=1,karma={db_karma_b}), and live mob karma wash to 0 in {} kills ({karma_drops} decrements) verified",
            killed_ids.len()
        ))
    })();

    let stop = harness.stop_keep_db();
    harness.shutdown();
    if !stop.clean || stop.first_error_line.is_some() {
        return Err(fail_ev(
            "PvP/PK/karma-wash server shutdown not clean",
            format!("exit={:?} err={:?} res={res:?}", stop.exit_code, stop.first_error_line),
        ));
    }
    res.map_err(|e| fail_ev("live PvP / PK / karma-wash contract failed", e))
}

fn check_4_10_mp_consume_split(
    c3: &mut C4WireClient,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let map = load_active_skills_map(data_dir).map_err(fail_msg)?;
    let wind_strike = map.get(&1177).ok_or_else(|| fail_msg("Wind Strike (1177) missing"))?;
    let lv0 = wind_strike
        .get("levels")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .ok_or_else(|| fail_msg("Wind Strike levels missing"))?;
    let mp1_exp = lv0.get("mpConsume1").and_then(Value::as_i64).unwrap_or(0);
    let mp2_exp = lv0.get("mpConsume2").and_then(Value::as_i64).unwrap_or(0);
    let has_split = mp1_exp > 0 && mp2_exp > 0 && mp1_exp + mp2_exp == 9;
    let (core_mp1, core_mp2) = c4_split_mp_consume(mp1_exp as f64, mp2_exp as f64, 9.0, true);
    let core_song2 = c4_dance_song_mp_cost(60.0, 1, 1.0);
    if !has_split || core_mp1 != 2.0 || core_mp2 != 7.0 || core_song2 != 120.0 {
        gaps.push(format!("skill_1177_catalog_single_mp_field={lv0} core=({core_mp1},{core_mp2},{core_song2})"));
    }

    // Live TCP split MP probe: Human Mystic casts Wind Strike (1177, hitTime=4000ms) on Young Keltir (545).
    // C4 deducts mpConsume1 immediately on cast start (0x48) and mpConsume2 on completion (0x76).
    if let Some(c3_id) = c3.actor_id() {
        if let Err(e) = admin_teleport_and_appear(c3, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout) {
            gaps.push(format!("live_wind_strike_teleport_failed: {e}"));
        } else {
            let empty = std::collections::HashSet::new();
            match wait_for_mob(c3, YOUNG_KELTIR_ID, false, &empty, 2500.0, timeout) {
                Ok(mob) => {
                    if let Err(e) = select_target(c3, mob.object_id, mob.x, mob.y, mob.z, timeout) {
                        gaps.push(format!("live_wind_strike_select_target_failed: {e}"));
                    } else {
                        // Negative control: interrupt/cancel mid-cast -> mpConsume1 deducted, mpConsume2 NOT deducted!
                        let mp_before = latest_actor_mp(c3, c3_id, 0);
                        let seq_cast = c3.next_seq();
                        c3.skill_use(1177, false, false).map_err(fail_msg)?;
                        let saw_msu = c3
                            .wait_packet(seq_cast, timeout, |p| {
                                p.opcode == Some(0x48)
                                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1177)
                            })
                            .is_ok();
                        if saw_msu {
                            c3.pump(Duration::from_millis(350));
                            let mp_mid = latest_actor_mp(c3, c3_id, seq_cast);
                            let _ = c3.walk(YOUNG_KELTIR_SPOT.0 + 120, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2);
                            c3.pump(Duration::from_millis(500));
                            let mp_after_cancel = latest_actor_mp(c3, c3_id, seq_cast).or(mp_mid);
                            match (mp_before, mp_mid, mp_after_cancel) {
                                (Some(b), Some(m), Some(ac)) => {
                                    let start_spent = i64::from(b) - i64::from(m);
                                    let total_spent = i64::from(b) - i64::from(ac);
                                    if !(1..=3).contains(&start_spent) {
                                        gaps.push(format!("cancel_mp_not_split_at_start(before={b}, mid={m}, start_spent={start_spent}, expected=1..=3 for mpConsume1=2)"));
                                    }
                                    if total_spent >= 9 {
                                        gaps.push(format!("cancel_wrongly_deducted_mpConsume2(before={b}, after_cancel={ac}, total_spent={total_spent})"));
                                    }
                                }
                                _ => gaps.push(format!("cancel_missing_mp_update(before={mp_before:?}, mid={mp_mid:?}, after={mp_after_cancel:?})")),
                            }
                        } else {
                            gaps.push("live_wind_strike_1177_cancel_did_not_emit_0x48".to_string());
                        }

                        // Positive control: full cast completion deducts mpConsume1 on start AND mpConsume2 on completion.
                        // Wait past Wind Strike (1177) 6s reuse delay and target Gora Werewolf (Lv23) so c3 does not level up and refill MP.
                        std::thread::sleep(Duration::from_millis(6500));
                        let _ = admin_teleport_and_appear(c3, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout);
                        if let Ok(mob2) = wait_for_mob(c3, GORA_WEREWOLF_ID, true, &empty, 2500.0, timeout) {
                            let _ = admin_teleport_and_appear(c3, mob2.x + 450, mob2.y, mob2.z, timeout);
                            let _ = select_target(c3, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout);
                            c3.pump(Duration::from_millis(150));
                            let mp_b2 = latest_actor_mp(c3, c3_id, 0);
                            let seq_full = c3.next_seq();
                            c3.skill_use(1177, false, false).map_err(fail_msg)?;
                            if c3.wait_packet(seq_full, Duration::from_secs(8), |p| p.opcode == Some(0x48)).is_ok() {
                                c3.pump(Duration::from_millis(300));
                                let mp_m2 = latest_actor_mp(c3, c3_id, seq_full);
                                // Wait for cast completion (0x76 MagicSkillLaunched / hit).
                                let _ = c3.wait_packet(seq_full, Duration::from_secs(8), |p| p.opcode == Some(0x76));
                                c3.pump(Duration::from_millis(450));
                                let mp_end = latest_actor_mp(c3, c3_id, seq_full);
                                match (mp_b2, mp_m2, mp_end) {
                                    (Some(b), Some(m), Some(e)) => {
                                        let s1 = i64::from(b) - i64::from(m);
                                        let s2 = i64::from(m) - i64::from(e);
                                        if !(1..=3).contains(&s1) || !(4..=8).contains(&s2) {
                                            gaps.push(format!("full_cast_split_mismatch(before={b}, mid={m}, end={e}, s1={s1}, s2={s2}, expected=2/7 with regen)"));
                                        }
                                    }
                                    _ => gaps.push(format!("full_cast_missing_mp_updates(b={mp_b2:?}, m={mp_m2:?}, e={mp_end:?})")),
                                }
                            } else {
                                gaps.push("full_cast_1177_did_not_emit_0x48".to_string());
                            }
                        } else {
                            gaps.push("full_cast_gora_werewolf_not_found".to_string());
                        }
                    }
                }
                Err(e) => gaps.push(format!("live_wind_strike_mob_545_not_found: {e}")),
            }
        }
    } else {
        gaps.push("live_wind_strike_missing_c3_actor_id".to_string());
    }

    if !gaps.is_empty() {
        return Err(fail_ev(
            "split mp_consume1 (start) / mp_consume2 (finish) parity gap",
            gaps.join("; "),
        ));
    }
    Ok("split mpConsume1/mpConsume2 verified in catalog and live Wind Strike (1177) cancel+complete".to_string())
}

fn refill_mp_fixture(c: &mut C4WireClient, actor_id: i32, timeout: Duration) -> Result<u32, String> {
    admin_restore_mp(c, actor_id, timeout)
}

fn kill_war_player(
    attacker: &mut C4WireClient,
    victim: &mut C4WireClient,
    victim_id: i32,
    spot: (i32, i32, i32),
    ctrl: bool,
    timeout: Duration,
) -> Result<(), String> {
    let die_seq = victim.next_seq();
    select_target(attacker, victim_id, spot.0, spot.1, spot.2, timeout)?;
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut last_atk = Instant::now() - Duration::from_secs(5);
    while Instant::now() < deadline {
        if last_atk.elapsed() >= Duration::from_millis(2400) {
            let _ = attacker.attack(victim_id, spot.0, spot.1, spot.2, ctrl);
            last_atk = Instant::now();
        }
        let _ = victim.poll_packet(Duration::from_millis(100));
        let _ = attacker.poll_packet(Duration::from_millis(60));
        if victim.packets_from(die_seq).any(|p| p.opcode == Some(0x06)) {
            let _ = stop_auto_attack(attacker, spot);
            return Ok(());
        }
    }
    let _ = stop_auto_attack(attacker, spot);
    Err(format!("victim {victim_id} did not receive Die (0x06) within 35s (ehp={:?})", latest_actor_hp_plus_cp(victim, victim_id, 0)))
}

fn latest_death_exp_row_ro(
    db_path: &Path,
    char_name: &str,
) -> Result<Option<(i64, String)>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("lookup char id '{char_name}': {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT expLost, COALESCE(deathContext, '') FROM character_death_experience WHERE characterId = ?1",
        )
        .map_err(|e| format!("prepare death_exp query: {e}"))?;
    let mut rows = stmt
        .query_map(rusqlite::params![char_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| format!("run death_exp query: {e}"))?;
    match rows.next() {
        Some(Ok(row)) => Ok(Some(row)),
        Some(Err(e)) => Err(format!("read death_exp row: {e}")),
        None => Ok(None),
    }
}

fn buy_and_equip_item(
    c: &mut C4WireClient,
    category: &str,
    item_id: i32,
    timeout: Duration,
) -> Result<i32, String> {
    let items = admin_shop_buy(c, category, item_id, 1, timeout)?;
    let obj_id = items
        .into_iter()
        .find(|it| it.item_id == item_id)
        .map(|it| it.object_id)
        .ok_or_else(|| format!("bought item {item_id} missing from ItemsList"))?;
    c.use_item(obj_id)?;
    c.pump(Duration::from_millis(200));
    Ok(obj_id)
}

fn revive_to_town_and_reset_lv(
    c: &mut C4WireClient,
    actor_id: i32,
    level: i32,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(), String> {
    let seq = c.next_seq();
    restart_point_and_appear(c, actor_id, 0, timeout)?;
    c.wait_packet(seq, timeout, |p| p.opcode == Some(0x07))
        .map_err(|e| format!("wait Revive (0x07): {e}"))?;
    c.pump(Duration::from_millis(200));
    admin_set_level(c, level, timeout)?;
    admin_teleport_and_appear(c, spot.0, spot.1, spot.2, timeout)?;
    Ok(())
}

fn raise_clan_to_lv3(
    c: &mut C4WireClient,
    char_name: &str,
    clan_name: &str,
    timeout: Duration,
) -> Result<(), String> {
    const TI_GRAND_MASTER_BITZ_ID: i32 = 7026;
    const TI_GRAND_MASTER_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
    admin_teleport_and_appear(c, TI_GRAND_MASTER_SPOT.0, TI_GRAND_MASTER_SPOT.1, TI_GRAND_MASTER_SPOT.2, timeout)?;
    let _ = talk_to_npc_at(c, TI_GRAND_MASTER_BITZ_ID, TI_GRAND_MASTER_SPOT, timeout)?;
    let seq_cr = c.next_seq();
    c.bypass(&format!("clan create {clan_name}"))?;
    c.wait_packet(seq_cr, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x04) | Some(0x4a)))?;
    c.pump(Duration::from_millis(200));
    admin_give_adena(c, char_name, 10_000_000, timeout)?;
    send_admin_give_sp(c, char_name, 2_000_000, timeout)?;
    let _ = admin_shop_buy(c, "supply-misc", 1419, 1, timeout)?;
    let _ = talk_to_npc_at(c, TI_GRAND_MASTER_BITZ_ID, TI_GRAND_MASTER_SPOT, timeout)?;
    for target_lv in 1..=3 {
        let seq_up = c.next_seq();
        c.bypass("clan level-up")?;
        let _ = c.wait_packet(seq_up, timeout, |p| matches!(p.opcode, Some(0x0f) | Some(0x4a) | Some(0x04)))
            .map_err(|e| format!("clan {clan_name} level-up to {target_lv} failed: {e}"))?;
        c.pump(Duration::from_millis(200));
    }
    admin_teleport_and_appear(c, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
    Ok(())
}

fn recruit_clan_members_live(
    game_port: u16,
    leader: &mut C4WireClient,
    prefix: &str,
    char_prefix: &str,
    count: usize,
    timeout: Duration,
) -> Result<(), String> {
    for idx in 1..=count {
        let acct = format!("{prefix}{idx}");
        let ch = format!("{char_prefix}{idx}");
        let (mut m, _) = login_or_create_char(game_port, &acct, &ch, 0, timeout)?;
        let mid = m.actor_id().ok_or_else(|| format!("missing actor_id for {ch}"))?;
        let seq_tp = leader.next_seq();
        admin_teleport_and_appear(&mut m, OPEN_SPOT.0 + 30, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let _ = leader.wait_packet(seq_tp, Duration::from_secs(2), |p| p.opcode == Some(0x03));
        let seq_inv = m.next_seq();
        leader.request_join_pledge(mid)?;
        m.wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x32))
            .map_err(|e| format!("{ch} did not receive RequestJoinPledge AskJoinPledge (0x32): {e}"))?;
        let seq_acc = m.next_seq();
        m.request_answer_join_pledge(1)?;
        m.wait_packet(seq_acc, timeout, |p| p.opcode == Some(0x33) || p.opcode == Some(0x04))
            .map_err(|e| format!("{ch} clan join answer failed: {e}"))?;
        m.logout_graceful(Duration::from_secs(1));
    }
    Ok(())
}

fn check_4_11_one_sided_clan_war_exp_quarter(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const PAST_KNIGHT_ID: i32 = 956;
    const PAST_KNIGHT_SPOT: (i32, i32, i32) = (107_424, -894, -3_132);
    const CW_A: &str = "CwOneA";
    const CW_B: &str = "CwOneB";

    let mut gaps = Vec::new();
    if l2_cold_world_core::death::c4_death_exp_loss_half_bps(25, false) != 1400 {
        gaps.push("c4_death_exp_loss_half_bps_lv25_mismatch".to_string());
    }
    let cw_thresholds: Vec<u64> = (0u64..=26).map(|i| i * 1_000).collect();
    let full_loss = l2_cold_world_core::death::c4_death_experience_loss(25, 26, &cw_thresholds, false);
    let qtr_loss = l2_cold_world_core::death::c4_death_experience_loss(25, 26, &cw_thresholds, true);
    if full_loss != 70 || qtr_loss != 17 {
        gaps.push(format!(
            "c4_death_experience_loss_lv25_quarter_mismatch(full={full_loss}, qtr={qtr_loss})"
        ));
    }

    let (mut c1, _) = login_or_create_char(game_port, "headless_cw1", "HeadlessCw1", 0, timeout)
        .map_err(fail_msg)?;
    let (mut c2, _) = login_or_create_char(game_port, "headless_cw2", "HeadlessCw2", 0, timeout)
        .map_err(fail_msg)?;
    let (mut c3, _) = login_or_create_char(game_port, "headless_cw3", "HeadlessCw3", 0, timeout)
        .map_err(fail_msg)?;

    let live_res: Result<String, String> = (|| {
        let c1_id = c1.actor_id().ok_or("missing cw1 actor_id")?;
        let c2_id = c2.actor_id().ok_or("missing cw2 actor_id")?;
        for c in [&mut c1, &mut c2, &mut c3] {
            admin_set_level(c, 25, timeout)?;
            admin_teleport_and_appear(c, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        }
        admin_give_adena(&mut c1, "HeadlessCw1", 5_000_000, timeout)?;
        admin_give_adena(&mut c2, "HeadlessCw2", 5_000_000, timeout)?;
        admin_give_adena(&mut c3, "HeadlessCw3", 5_000_000, timeout)?;
        for (c, nm) in [(&mut c1, "HeadlessCw1"), (&mut c2, "HeadlessCw2"), (&mut c3, "HeadlessCw3")] {
            let _ = buy_and_equip_item(c, "weapon-d", SWORD_OF_REVOLUTION_ID, timeout)?;
            let _ = admin_shop_buy(c, "supply-soulshots", 1463, 200, timeout)?;
            c.auto_soulshot(1463, true)?;
            let _ = nm;
        }

        // 1. Neutral control (no war): c3 kills c1 -> full 7% loss.
        let before_n = read_char_ro(db_path, "HeadlessCw1")?.exp;
        kill_war_player(&mut c3, &mut c1, c1_id, OPEN_SPOT, true, timeout)?;
        c1.pump(Duration::from_millis(300));
        let (neutral_loss, neutral_ctx) = latest_death_exp_row_ro(db_path, "HeadlessCw1")?
            .ok_or("missing death_experience row after neutral kill")?;
        let after_n = read_char_ro(db_path, "HeadlessCw1")?.exp;
        if neutral_loss <= 0 || before_n - after_n != neutral_loss || !neutral_ctx.contains("\"clanWar\":false") {
            gaps.push(format!(
                "neutral_kill_mismatch(loss={neutral_loss}, delta={}, ctx={neutral_ctx})",
                before_n - after_n
            ));
        }
        revive_to_town_and_reset_lv(&mut c1, c1_id, 25, OPEN_SPOT, timeout)?;

        // 2. Create two Lv3 clans live and declare ONE-SIDED war: CwOneA -> CwOneB only.
        raise_clan_to_lv3(&mut c1, "HeadlessCw1", CW_A, timeout)?;
        raise_clan_to_lv3(&mut c2, "HeadlessCw2", CW_B, timeout)?;
        recruit_clan_members_live(game_port, &mut c1, "hcwa_", "HeadCwA", 14, timeout)?;
        recruit_clan_members_live(game_port, &mut c2, "hcwb_", "HeadCwB", 14, timeout)?;
        let seq_war = c1.next_seq();
        let seq_rel = c1.next_seq();
        let seq_rel_def = c2.next_seq();
        c1.clan_war_declare(CW_B)?;
        let war_pkt = c1.wait_packet(seq_war, Duration::from_secs(3), |p| p.opcode == Some(0x4a))
            .map_err(|e| format!("ClanWarDeclare did not emit Speak: {e}"))?;
        let war_msg = decode_speak(&war_pkt.body).map_err(|e| format!("decode war Speak: {e:?}"))?.text;
        if !war_msg.contains("declared") {
            return Err(format!("ClanWarDeclare refused: {war_msg:?}"));
        }
        let rel_ok = c1.wait_packet(seq_rel, Duration::from_secs(3), |p| {
            p.opcode == Some(0xce) && p.body.len() >= 13 && {
                let oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                let rel = u32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                oid == c2_id && (rel & 0x10000) != 0 && (rel & 0x08000) == 0
            }
        }).is_ok();
        let def_rel_pkt = c2.wait_packet(seq_rel_def, Duration::from_secs(3), |p| {
            p.opcode == Some(0xce) && p.body.len() >= 13 && {
                let oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                oid == c1_id
            }
        });
        let def_mutual = def_rel_pkt
            .as_ref()
            .is_ok_and(|p| {
                let rel = u32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                (rel & 0x08000) != 0
            });
        let def_saw_rel = def_rel_pkt.is_ok();
        if !rel_ok || !def_saw_rel || def_mutual {
            gaps.push(format!("clan_war_declare_relation_mismatch(declarer_1sided={rel_ok}, defender_saw_rel={def_saw_rel}, defender_mutual={def_mutual})"));
        }
        c1.pump(Duration::from_millis(200));
        c2.pump(Duration::from_millis(200));

        // 3. Outgoing one-sided war: CwOneA (c1) kills CwOneB (c2) -> 1/4 death EXP loss.
        let before_out = read_char_ro(db_path, "HeadlessCw2")?.exp;
        kill_war_player(&mut c1, &mut c2, c2_id, OPEN_SPOT, true, timeout)?;
        c2.pump(Duration::from_millis(300));
        let (out_loss, out_ctx) = latest_death_exp_row_ro(db_path, "HeadlessCw2")?
            .ok_or("missing death_experience row after outgoing war kill")?;
        let after_out = read_char_ro(db_path, "HeadlessCw2")?.exp;
        let expected_q = neutral_loss / 4;
        if (out_loss - expected_q).abs() > 1 || before_out - after_out != out_loss || !out_ctx.contains("\"clanWar\":true") {
            gaps.push(format!(
                "outgoing_one_sided_not_quartered(out={out_loss}, expected={expected_q}, delta={}, ctx={out_ctx})",
                before_out - after_out
            ));
        }
        revive_to_town_and_reset_lv(&mut c2, c2_id, 25, OPEN_SPOT, timeout)?;

        // 4. Incoming one-sided war: CwOneB (c2) kills CwOneA (c1) -> 1/4 death EXP loss!
        let before_in = read_char_ro(db_path, "HeadlessCw1")?.exp;
        kill_war_player(&mut c2, &mut c1, c1_id, OPEN_SPOT, true, timeout)?;
        c1.pump(Duration::from_millis(300));
        let (in_loss, in_ctx) = latest_death_exp_row_ro(db_path, "HeadlessCw1")?
            .ok_or("missing death_experience row after incoming war kill")?;
        let after_in = read_char_ro(db_path, "HeadlessCw1")?.exp;
        if (in_loss - expected_q).abs() > 1 || before_in - after_in != in_loss || !in_ctx.contains("\"clanWar\":true") {
            gaps.push(format!(
                "incoming_one_sided_not_quartered(in={in_loss}, expected={expected_q}, delta={}, ctx={in_ctx})",
                before_in - after_in
            ));
        }
        revive_to_town_and_reset_lv(&mut c1, c1_id, 25, PAST_KNIGHT_SPOT, timeout)?;

        // 5. Negative control: hostile NPC (Past Knight 956) kills CwOneA member -> full 7% loss!
        let npc_mob = wait_for_mob(&mut c1, PAST_KNIGHT_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        admin_teleport_and_appear(&mut c1, npc_mob.x + 30, npc_mob.y, npc_mob.z, timeout)?;
        let before_npc = read_char_ro(db_path, "HeadlessCw1")?.exp;
        let seq_die = c1.next_seq();
        select_target(&mut c1, npc_mob.object_id, npc_mob.x, npc_mob.y, npc_mob.z, timeout)?;
        let _ = c1.attack(npc_mob.object_id, npc_mob.x, npc_mob.y, npc_mob.z, false);
        let _ = stop_auto_attack(&mut c1, (npc_mob.x + 30, npc_mob.y, npc_mob.z));
        c1.wait_packet(seq_die, Duration::from_secs(20), |p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c1_id
        })
        .map_err(|e| format!("Past Knight 956 did not kill Lv25 victim: {e}"))?;
        c1.pump(Duration::from_millis(300));
        let (npc_loss, npc_ctx) = latest_death_exp_row_ro(db_path, "HeadlessCw1")?
            .ok_or("missing death_experience row after NPC kill")?;
        let after_npc = read_char_ro(db_path, "HeadlessCw1")?.exp;
        if (npc_loss - neutral_loss).abs() > 1 || before_npc - after_npc != npc_loss || !npc_ctx.contains("\"clanWar\":false") {
            gaps.push(format!(
                "npc_killer_wrongly_quartered(npc={npc_loss}, neutral={neutral_loss}, delta={}, ctx={npc_ctx})",
                before_npc - after_npc
            ));
        }

        Ok(format!(
            "neutral={neutral_loss}, outgoing={out_loss}, incoming={in_loss}, npc={npc_loss}"
        ))
    })();

    c1.logout_graceful(Duration::from_secs(2));
    c2.logout_graceful(Duration::from_secs(2));
    c3.logout_graceful(Duration::from_secs(2));
    let summary = live_res.map_err(fail_msg)?;
    if !gaps.is_empty() {
        return Err(fail_ev(
            "live one-sided clan war 1/4 EXP loss parity gap",
            gaps.join("; "),
        ));
    }
    Ok(format!("live two-clan one-sided war 1/4 EXP loss verified ({summary})"))
}

fn check_4_15_raid_boss_curse(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let empty = std::collections::HashSet::new();

    // Part A: Physical attack curse (4515 Petrification) on isolated Fighter char.
    let (mut rc_a, ui_a) = login_or_create_char(game_port, "headless_rb1", "HeadlessRcA", 0, timeout)
        .map_err(|e| fail_ev("raid curse fighter login failed", e))?;
    let res_a = (|| -> Result<(), (String, Option<String>)> {
        let a_id = ui_a.actor_id;
        admin_give_adena(&mut rc_a, "HeadlessRcA", 50_000, timeout)
            .map_err(|e| fail_ev("raid curse fighter adena failed", e))?;
        if let Ok(items) = admin_shop_buy(&mut rc_a, "weapon-none", 1, 1, timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
        {
            let _ = rc_a.use_item(wpn.object_id);
            rc_a.pump(Duration::from_millis(120));
        }

        // Negative control (+8 = Lv33 vs Pan Dryad Lv25): MUST land a confirmed >0 dmg hit with NO 4515/4215.
        admin_set_level(&mut rc_a, 33, timeout).map_err(|e| fail_ev("raid neg level failed", e))?;
        admin_teleport_and_appear(
            &mut rc_a,
            PAN_DRYAD_SPOT.0,
            PAN_DRYAD_SPOT.1,
            PAN_DRYAD_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("raid boss curse setup teleport failed", e))?;
        let boss = wait_for_mob(&mut rc_a, PAN_DRYAD_ID, true, &empty, 3000.0, timeout)
            .map_err(|_| {
                fail_ev(
                    "raid boss level-gap curse (4515/4215 at >+8 levels) setup failed",
                    format!("raid_boss_{PAN_DRYAD_ID}_not_visible_near_{PAN_DRYAD_SPOT:?}"),
                )
            })?;
        select_target(&mut rc_a, boss.object_id, boss.x, boss.y, boss.z, timeout)
            .map_err(|e| fail_ev("could not select raid boss at Lv33", e))?;
        let seq_neg = rc_a.next_seq();
        rc_a.attack(boss.object_id, boss.x, boss.y, boss.z, false)
            .map_err(|e| fail_ev("raid neg attack send failed", e))?;
        let neg_deadline = Instant::now() + timeout.max(Duration::from_secs(10));
        let mut confirmed_hit = false;
        while Instant::now() < neg_deadline {
            rc_a.pump(Duration::from_millis(250));
            confirmed_hit = rc_a.packets_from(seq_neg).any(|p| {
                p.opcode == Some(0x05)
                    && p.body.len() >= 14
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
                    && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == boss.object_id
                    && i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]) > 0
            });
            if confirmed_hit {
                break;
            }
        }
        // Stop auto-attack AND teleport BEFORE raising level to 34 so a trailing Lv33 swing
        // cycle can never race into Lv34 and prematurely apply 4515 before `seq_pos`.
        let _ = stop_auto_attack(&mut rc_a, PAN_DRYAD_SPOT);
        rc_a.pump(Duration::from_millis(250));
        let cursed_at_plus_8 = rc_a
            .packets_from(seq_neg)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|entries| entries.iter().any(|(sid, _, _)| *sid == 4515 || *sid == 4215));
        if !confirmed_hit {
            gaps.push("physical_plus8_negative_control_no_confirmed_hit_on_10019".to_string());
        }
        if cursed_at_plus_8 {
            gaps.push("attacking_raid_10019_at_lv33_plus8_erroneously_applied_curse".to_string());
        }

        // Exact +9 boundary positive control (Lv34 vs Pan Dryad Lv25):
        // MUST apply 4515 Petrify (120s), block Attack (0x05), and lock out move & attack actions.
        let _ = rc_a.restart_point(0);
        rc_a.pump(Duration::from_millis(250));
        admin_teleport_and_appear(
            &mut rc_a,
            GIRAN_PEACE_SPOT.0,
            GIRAN_PEACE_SPOT.1,
            GIRAN_PEACE_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("raid pos peace teleport failed", e))?;
        admin_set_level(&mut rc_a, 34, timeout).map_err(|e| fail_ev("raid pos level failed", e))?;
        let seq_pos_tp = admin_teleport_and_appear(
            &mut rc_a,
            PAN_DRYAD_SPOT.0,
            PAN_DRYAD_SPOT.1,
            PAN_DRYAD_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("raid pos teleport failed", e))?;
        let _ = stop_auto_attack(&mut rc_a, PAN_DRYAD_SPOT);
        let boss_pos = rc_a
            .wait_packet(seq_pos_tp, timeout, |p| {
                p.opcode == Some(0x16)
                    && decode_npc_info_header(&p.body).is_ok_and(|n| n.template_id == PAN_DRYAD_ID)
            })
            .ok()
            .and_then(|p| decode_npc_info_header(&p.body).ok())
            .ok_or_else(|| fail_ev("raid boss not visible at Lv34 for 4515", format!("since_tp={seq_pos_tp}")))?;
        select_target(&mut rc_a, boss_pos.object_id, boss_pos.x, boss_pos.y, boss_pos.z, timeout)
            .map_err(|e| fail_ev("could not select raid boss at Lv34 for 4515", e))?;
        let seq_pos = rc_a.next_seq();
        rc_a.attack(boss_pos.object_id, boss_pos.x, boss_pos.y, boss_pos.z, false)
            .map_err(|e| fail_ev("raid pos attack send failed", e))?;
        let _ = rc_a.wait_packet(seq_pos, timeout, |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|entries| entries.iter().any(|(sid, _, _)| *sid == 4515))
        });
        rc_a.pump(Duration::from_millis(250));
        let petrify_dur = rc_a
            .packets_from(seq_pos)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .flat_map(IntoIterator::into_iter)
            .find(|(sid, _, _)| *sid == 4515)
            .map(|(_, _, dur)| dur);
        let atk_leaked = rc_a.packets_from(seq_pos).any(|p| {
            p.opcode == Some(0x05)
                && p.body.len() >= 9
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == boss_pos.object_id
        });
        match petrify_dur {
            None => gaps.push(format!("attacking_raid_{PAN_DRYAD_ID}_at_lv34_plus9_did_not_apply_4515_petrify")),
            Some(dur) if !(100..=120).contains(&dur) => {
                gaps.push(format!("raid_4515_wrong_duration_sec({dur}, expected 100..=120)"));
            }
            Some(_) => {}
        }
        if atk_leaked {
            gaps.push(format!("cursed_physical_attack_on_{PAN_DRYAD_ID}_emitted_Attack_0x05"));
        }
        // Behavioral lockout under 4515:
        // (1) Lower level back to 33 (+8, where raid_curse_applies(33, 25) == false and
        //     session.effects are preserved) so ActionFailed (0x25) + no Attack (0x05) can
        //     only come from active 4515 Petrification enforcement, not curse re-entry.
        let ui_lock_a = admin_set_level(&mut rc_a, 33, timeout)
            .map_err(|e| fail_ev("raid 4515 lockout level-33 reset failed", e))?;
        let lock_a_lv_ok = ui_lock_a.level == 33;
        let seq_lock_a_atk = rc_a.next_seq();
        rc_a.attack(boss_pos.object_id, boss_pos.x, boss_pos.y, boss_pos.z, false)
            .map_err(|e| fail_ev("raid 4515 lockout attack send failed", e))?;
        let lock_a_atk_fail = rc_a
            .wait_packet(seq_lock_a_atk, timeout, |p| p.opcode == Some(0x25))
            .is_ok();
        rc_a.pump(Duration::from_millis(250));
        let lock_a_atk = rc_a.packets_from(seq_lock_a_atk).any(|p| {
            p.opcode == Some(0x05)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
        });
        let lock_a_reapplied = rc_a
            .packets_from(seq_lock_a_atk)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|entries| entries.iter().any(|(sid, _, _)| *sid == 4515 || *sid == 4215));
        let lock_a_died = rc_a.packets_from(seq_pos).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
        });
        // (2) Test walk lockout on flat grounded open terrain (real floor z=-3232) on its own seq
        //     so walk rejection is genuinely caused by 4515 Petrification (not terrain Z).
        const GROUNDED_WALK_SPOT: (i32, i32, i32) = (10_000, 150_000, -3_232);
        admin_teleport_and_appear(
            &mut rc_a,
            GROUNDED_WALK_SPOT.0,
            GROUNDED_WALK_SPOT.1,
            GROUNDED_WALK_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("raid 4515 lockout teleport failed", e))?;
        let seq_lock_a_walk = rc_a.next_seq();
        rc_a.walk(
            GROUNDED_WALK_SPOT.0 + 64,
            GROUNDED_WALK_SPOT.1,
            GROUNDED_WALK_SPOT.2,
            GROUNDED_WALK_SPOT.0,
            GROUNDED_WALK_SPOT.1,
            GROUNDED_WALK_SPOT.2,
        )
        .map_err(|e| fail_ev("raid 4515 lockout walk send failed", e))?;
        let lock_a_walk_fail = rc_a
            .wait_packet(seq_lock_a_walk, timeout, |p| p.opcode == Some(0x25))
            .is_ok();
        rc_a.pump(Duration::from_millis(250));
        let lock_a_moved = rc_a.packets_from(seq_lock_a_walk).any(|p| {
            p.opcode == Some(0x01)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
        });
        if !lock_a_lv_ok
            || lock_a_died
            || lock_a_atk
            || lock_a_reapplied
            || !lock_a_atk_fail
            || lock_a_moved
            || !lock_a_walk_fail
        {
            gaps.push(format!(
                "raid_4515_behavioral_lockout_failed(lv={},died={lock_a_died},atk={lock_a_atk},reapplied={lock_a_reapplied},atk_fail={lock_a_atk_fail},moved={lock_a_moved},walk_fail={lock_a_walk_fail})",
                ui_lock_a.level
            ));
        }
        Ok(())
    })();
    rc_a.logout_graceful(Duration::from_secs(2));
    res_a?;

    // Part B: Magic skill curse (4215 Silence) on isolated Human Mystic char (Wind Strike 1177).
    let (mut rc_b, ui_b) = login_or_create_char(
        game_port,
        "headless_rb2",
        "HeadlessRcB",
        HUMAN_MYSTIC_CLASS_ID,
        timeout,
    )
    .map_err(|e| fail_ev("raid curse mystic login failed", e))?;
    let res_b = (|| -> Result<(), (String, Option<String>)> {
        let b_id = ui_b.actor_id;
        // Negative control (+8 = Lv33 vs Pan Dryad Lv25): Wind Strike MUST start, launch (0x76),
        // not cancel (0x49), and deal damage (SysMsg 35) with NO 4515/4215.
        // Apply reflect-free MAGE_BUFFS (no Song of Vengeance 305) so overlapping Plains of Dion
        // spawns (68 Monster Eye Destroyer / 1106 Cursed Seer) cannot burst or easily break cast.
        let ui_neg = admin_set_level(&mut rc_b, 33, timeout)
            .map_err(|e| fail_ev("raid magic neg level failed", e))?;
        let mut neg_lv = ui_neg.level;
        admin_full_buff(&mut rc_b, timeout).map_err(|e| fail_ev("raid magic neg full buff failed", e))?;
        let mut neg_cast_reuse_wait = 0u64;
        for neg_attempt in 1..=3usize {
            if neg_lv != 33 {
                return Err(fail_ev(
                    "raid magic neg level was not exact Lv33 before Wind Strike",
                    format!("attempt={neg_attempt}, level={neg_lv}"),
                ));
            }
            admin_teleport_and_appear(
                &mut rc_b,
                PAN_DRYAD_SPOT.0,
                PAN_DRYAD_SPOT.1,
                PAN_DRYAD_SPOT.2,
                timeout,
            )
            .map_err(|e| fail_ev("raid magic neg teleport failed", e))?;
            let boss_m = wait_for_mob(&mut rc_b, PAN_DRYAD_ID, true, &empty, 3000.0, timeout)
                .map_err(|e| fail_ev("raid boss not visible at Lv33 for magic", e))?;
            // Stand near Wind Strike max range (600) west of Pan Dryad, away from melee contact
            // and Cursed Seer territory (x >= 7319).
            let stand_x = boss_m.x - 520;
            admin_teleport_and_appear(&mut rc_b, stand_x, boss_m.y, boss_m.z, timeout)
                .map_err(|e| fail_ev("raid magic neg stand teleport failed", e))?;
            select_target(&mut rc_b, boss_m.object_id, boss_m.x, boss_m.y, boss_m.z, timeout)
                .map_err(|e| fail_ev("could not select raid boss at Lv33 for magic", e))?;
            let seq_m_neg = rc_b.next_seq();
            rc_b.skill_use(1177, false, false)
                .map_err(|e| fail_ev("raid magic neg Wind Strike send failed", e))?;
            let m_started = rc_b.wait_packet(seq_m_neg, timeout, |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                        m.actor_id == b_id && m.target_id == boss_m.object_id && m.skill_id == 1177
                    })
            });
            let total_reuse_ms = match m_started {
                Ok(pkt) => {
                    if let Ok(m) = decode_magic_skill_use(&pkt.body) {
                        let hit_wait = u64::try_from(m.hit_time_ms.max(1200)).unwrap_or(6_000).min(6_000);
                        rc_b.pump(Duration::from_millis(hit_wait + 600));
                        let total_reuse = u64::try_from(m.reuse_ms.max(0)).unwrap_or(0).min(12_000);
                        neg_cast_reuse_wait = total_reuse.saturating_sub(hit_wait);
                        total_reuse
                    } else {
                        let _ = rc_b.wait_packet(seq_m_neg, timeout, |p| p.opcode == Some(0x76));
                        neg_cast_reuse_wait = 4500;
                        4500
                    }
                }
                Err(_) => {
                    let incoming_atk: Vec<(i32, i32)> = rc_b
                        .packets_from(seq_m_neg)
                        .filter(|p| p.opcode == Some(0x05) && p.body.len() >= 13)
                        .filter_map(|p| {
                            let atk = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                            let tgt = i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                            let dmg = i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]);
                            (tgt == b_id && atk != b_id).then_some((atk, dmg))
                        })
                        .collect();
                    let incoming_cc: Vec<(i32, i32)> = rc_b
                        .packets_from(seq_m_neg)
                        .filter(|p| p.opcode == Some(0x48))
                        .filter_map(|p| decode_magic_skill_use(&p.body).ok())
                        .filter(|m| m.target_id == b_id && m.actor_id != b_id)
                        .map(|m| (m.actor_id, m.skill_id))
                        .collect();
                    gaps.push(format!(
                        "magic_plus8_negative_control_no_MagicSkillUse_on_10019(attempt={neg_attempt},incoming_atk={incoming_atk:?},incoming_cc={incoming_cc:?})"
                    ));
                    neg_cast_reuse_wait = 0;
                    break;
                }
            };
            let m_launched = rc_b.packets_from(seq_m_neg).any(|p| {
                p.opcode == Some(0x76)
                    && p.body.len() >= 17
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == b_id
                    && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 1177
            });
            let m_canceled = rc_b.packets_from(seq_m_neg).any(|p| {
                p.opcode == Some(0x49)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == b_id
            });
            let m_hit_msg = rc_b.packets_from(seq_m_neg).any(|p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|sm| sm.message_id == 35)
            });
            let m_cursed_plus_8 = rc_b
                .packets_from(seq_m_neg)
                .filter(|p| p.opcode == Some(0x7f))
                .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
                .any(|entries| entries.iter().any(|(sid, _, _)| *sid == 4515 || *sid == 4215));
            if m_cursed_plus_8 {
                gaps.push("casting_on_raid_10019_at_lv33_plus8_erroneously_applied_curse".to_string());
                break;
            }
            if m_launched && !m_canceled && m_hit_msg {
                break;
            }
            let incoming_atk: Vec<(i32, i32)> = rc_b
                .packets_from(seq_m_neg)
                .filter(|p| p.opcode == Some(0x05) && p.body.len() >= 13)
                .filter_map(|p| {
                    let atk = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                    let tgt = i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                    let dmg = i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]);
                    (tgt == b_id && atk != b_id).then_some((atk, dmg))
                })
                .collect();
            let incoming_cc: Vec<(i32, i32)> = rc_b
                .packets_from(seq_m_neg)
                .filter(|p| p.opcode == Some(0x48))
                .filter_map(|p| decode_magic_skill_use(&p.body).ok())
                .filter(|m| m.target_id == b_id && m.actor_id != b_id)
                .map(|m| (m.actor_id, m.skill_id))
                .collect();
            let incoming_abn: Vec<i32> = rc_b
                .packets_from(seq_m_neg)
                .filter(|p| p.opcode == Some(0x7f))
                .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
                .flat_map(IntoIterator::into_iter)
                .map(|(sid, _, _)| sid)
                .collect();
            let non_boss_interrupt = m_canceled
                && (incoming_atk.iter().any(|(a, _)| *a != boss_m.object_id)
                    || incoming_cc.iter().any(|(a, _)| *a != boss_m.object_id));
            if non_boss_interrupt && neg_attempt < 3 {
                let _ = rc_b.restart_point(0);
                rc_b.pump(Duration::from_millis(250));
                admin_teleport_and_appear(
                    &mut rc_b,
                    GIRAN_PEACE_SPOT.0,
                    GIRAN_PEACE_SPOT.1,
                    GIRAN_PEACE_SPOT.2,
                    timeout,
                )
                .map_err(|e| fail_ev("raid magic neg retry peace teleport failed", e))?;
                rc_b.pump(Duration::from_millis(total_reuse_ms.saturating_add(800)));
                // Death penalty from an overlapping Dion mob delevels exact Lv33 (0%) to Lv32 (+7).
                neg_lv = admin_set_level(&mut rc_b, 33, timeout)
                    .map_err(|e| fail_ev("raid magic neg retry level-33 reset failed", e))?
                    .level;
                admin_full_buff(&mut rc_b, timeout)
                    .map_err(|e| fail_ev("raid magic neg retry full buff failed", e))?;
                continue;
            }
            gaps.push(format!(
                "magic_plus8_negative_control_incomplete_hit(attempt={neg_attempt},launched={m_launched},canceled={m_canceled},sysmsg35={m_hit_msg},incoming_atk={incoming_atk:?},incoming_cc={incoming_cc:?},abn={incoming_abn:?})"
            ));
            break;
        }

        // Exact +9 boundary positive control (Lv34 vs Pan Dryad Lv25):
        // MUST apply 4215 Silence (3600s), block 0x48, block subsequent skill casts, and still allow movement.
        let _ = rc_b.restart_point(0);
        rc_b.pump(Duration::from_millis(250));
        // Wait out Wind Strike reuse safely in peace zone so Pan Dryad / minions cannot hit or kill rc_b.
        admin_teleport_and_appear(
            &mut rc_b,
            GIRAN_PEACE_SPOT.0,
            GIRAN_PEACE_SPOT.1,
            GIRAN_PEACE_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("raid magic pos peace teleport failed", e))?;
        if neg_cast_reuse_wait > 0 {
            rc_b.pump(Duration::from_millis(neg_cast_reuse_wait + 800));
        }
        admin_set_level(&mut rc_b, 34, timeout).map_err(|e| fail_ev("raid magic pos level failed", e))?;
        let seq_m_tp = admin_teleport_and_appear(
            &mut rc_b,
            PAN_DRYAD_SPOT.0,
            PAN_DRYAD_SPOT.1,
            PAN_DRYAD_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("raid magic pos teleport failed", e))?;
        let boss_m_pos = rc_b
            .wait_packet(seq_m_tp, timeout, |p| {
                p.opcode == Some(0x16)
                    && decode_npc_info_header(&p.body).is_ok_and(|n| n.template_id == PAN_DRYAD_ID)
            })
            .ok()
            .and_then(|p| decode_npc_info_header(&p.body).ok())
            .ok_or_else(|| fail_ev("raid boss not visible at Lv34 for 4215", format!("since_tp={seq_m_tp}")))?;
        admin_teleport_and_appear(&mut rc_b, boss_m_pos.x - 520, boss_m_pos.y, boss_m_pos.z, timeout)
            .map_err(|e| fail_ev("raid magic pos stand teleport failed", e))?;
        select_target(&mut rc_b, boss_m_pos.object_id, boss_m_pos.x, boss_m_pos.y, boss_m_pos.z, timeout)
            .map_err(|e| fail_ev("could not select raid boss at Lv34 for 4215", e))?;
        let seq_m_pos = rc_b.next_seq();
        rc_b.skill_use(1177, false, false)
            .map_err(|e| fail_ev("raid magic pos Wind Strike send failed", e))?;
        let _ = rc_b.wait_packet(seq_m_pos, timeout, |p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|entries| entries.iter().any(|(sid, _, _)| *sid == 4215))
        });
        rc_b.pump(Duration::from_millis(250));
        let silence_dur = rc_b
            .packets_from(seq_m_pos)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .flat_map(IntoIterator::into_iter)
            .find(|(sid, _, _)| *sid == 4215)
            .map(|(_, _, dur)| dur);
        let cast_leaked = rc_b.packets_from(seq_m_pos).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.actor_id == b_id && m.target_id == boss_m_pos.object_id)
        });
        match silence_dur {
            None => gaps.push(format!("casting_on_raid_{PAN_DRYAD_ID}_at_lv34_plus9_did_not_apply_4215_silence")),
            Some(dur) if !(3500..=3600).contains(&dur) => {
                gaps.push(format!("raid_4215_wrong_duration_sec({dur}, expected 3500..=3600)"));
            }
            Some(_) => {}
        }
        if cast_leaked {
            gaps.push(format!("cursed_skill_cast_on_{PAN_DRYAD_ID}_emitted_MagicSkillUse_0x48"));
        }
        // Behavioral lockout under 4215:
        // (1) Lower level back to 33 (+8, where raid_curse_applies(33, 25) == false and
        //     session.effects are preserved) so ActionFailed (0x25) + no MagicSkillUse (0x48)
        //     can only come from active 4215 Silence enforcement, not curse re-entry.
        //     (1177 is off cooldown because the cursed cast aborted before setting reuse.)
        let ui_lock_b = admin_set_level(&mut rc_b, 33, timeout)
            .map_err(|e| fail_ev("raid 4215 lockout level-33 reset failed", e))?;
        let lock_b_lv_ok = ui_lock_b.level == 33;
        let seq_lock_b_cast = rc_b.next_seq();
        rc_b.skill_use(1177, false, false)
            .map_err(|e| fail_ev("raid 4215 lockout skill send failed", e))?;
        let lock_b_fail = rc_b
            .wait_packet(seq_lock_b_cast, timeout, |p| p.opcode == Some(0x25))
            .is_ok();
        rc_b.pump(Duration::from_millis(250));
        let lock_b_cast = rc_b.packets_from(seq_lock_b_cast).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == b_id)
        });
        let lock_b_reapplied = rc_b
            .packets_from(seq_lock_b_cast)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|entries| entries.iter().any(|(sid, _, _)| *sid == 4215 || *sid == 4515));
        let lock_b_died = rc_b.packets_from(seq_m_pos).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == b_id
        });
        // (2) Move to flat grounded open terrain (real floor z=-3232) and confirm movement
        //     remains allowed under 4215 Silence on its own seq.
        const GROUNDED_WALK_SPOT: (i32, i32, i32) = (10_000, 150_000, -3_232);
        admin_teleport_and_appear(
            &mut rc_b,
            GROUNDED_WALK_SPOT.0,
            GROUNDED_WALK_SPOT.1,
            GROUNDED_WALK_SPOT.2,
            timeout,
        )
        .map_err(|e| fail_ev("raid 4215 lockout teleport failed", e))?;
        let seq_lock_b_walk = rc_b.next_seq();
        rc_b.walk(
            GROUNDED_WALK_SPOT.0 + 64,
            GROUNDED_WALK_SPOT.1,
            GROUNDED_WALK_SPOT.2,
            GROUNDED_WALK_SPOT.0,
            GROUNDED_WALK_SPOT.1,
            GROUNDED_WALK_SPOT.2,
        )
        .map_err(|e| fail_ev("raid 4215 lockout walk send failed", e))?;
        let lock_b_moved = rc_b
            .wait_packet(seq_lock_b_walk, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == b_id
            })
            .is_ok();
        if !lock_b_lv_ok
            || lock_b_died
            || lock_b_cast
            || lock_b_reapplied
            || !lock_b_fail
            || !lock_b_moved
        {
            let lock_b_ops: Vec<Option<u8>> = rc_b
                .packets_from(seq_lock_b_cast)
                .map(|p| p.opcode)
                .collect();
            let hp_now = latest_actor_hp(&rc_b, b_id, 0);
            let abns: Vec<_> = rc_b
                .packets_from(seq_m_pos)
                .filter(|p| p.opcode == Some(0x7f))
                .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
                .collect();
            gaps.push(format!(
                "raid_4215_behavioral_lockout_failed(lv={},died={lock_b_died},cast={lock_b_cast},reapplied={lock_b_reapplied},fail={lock_b_fail},moved={lock_b_moved},ops={lock_b_ops:?},hp={hp_now:?},abns={abns:?})",
                ui_lock_b.level
            ));
        }
        Ok(())
    })();
    rc_b.logout_graceful(Duration::from_secs(2));
    res_b?;

    if !gaps.is_empty() {
        return Err(fail_ev(
            "raid boss level-gap curse (4515/4215 at >+8 levels) failed",
            gaps.join("; "),
        ));
    }
    Ok("raid boss level-gap curse (confirmed +8 physical/magic hits with no curse; exact +9 applies 4515 Petrify 120s w/ move+attack lockout and 4215 Silence 3600s w/ cast lockout + move allowed) verified".to_string())
}

fn check_new_1_1_reflect_skill(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let reflects = c4_skill_reflect_applies_bucket(true, 1, 0.0, 30.0, 0.0, 10.0);
    let misses = c4_skill_reflect_applies_bucket(true, 1, 0.0, 30.0, 0.0, 90.0);
    let debuff_refl = c4_skill_reflect_applies_bucket(true, 1, 0.0, 30.0, 0.0, 10.0);
    let heal_refl = c4_skill_reflect_applies_bucket(false, 1, 100.0, 100.0, 0.0, 0.0);
    if !reflects || misses || !debuff_refl || heal_refl {
        return Err(fail_ev(
            "skill_reflects core sanity failed",
            format!("reflects={reflects}, misses={misses}, debuff_refl={debuff_refl}, heal_refl={heal_refl}"),
        ));
    }
    let mut gaps = Vec::new();
    // Both reflectSkillMagic AND reflectSkillPhysic must overwrite (30 -> 20, NOT sum to 50) — direct field checks.
    {
        let mut mods = l2_hot_combat_core::effects::EffectStatModifiers::default();
        mods.apply_stat("reflectSkillMagic", 30.0);
        mods.apply_stat("reflectSkillMagic", 20.0);
        if (mods.reflect_skill_magic - 20.0).abs() > f64::EPSILON {
            gaps.push(format!(
                "reflectSkillMagic_did_not_overwrite(got={})",
                mods.reflect_skill_magic
            ));
        }
        mods.apply_stat("reflectSkillPhysic", 30.0);
        mods.apply_stat("reflectSkillPhysic", 20.0);
        if (mods.reflect_skill_physic - 20.0).abs() > f64::EPSILON {
            gaps.push(format!(
                "reflectSkillPhysic_did_not_overwrite(got={})",
                mods.reflect_skill_physic
            ));
        }
    }

    // Live TCP: Duelist (88, Lv77) toggles Riposte Stance (340: reflectSkillMagic=30, reflectSkillPhysic=30).
    // Enemy magic debuffs (1164/1168/1269) AND physical debuff (Bleed 96) must reflect onto caster's 0x7f;
    // friendly Heal (1015) and friendly buffs (Shield 1040, Might 1068) MUST NOT reflect!
    let (mut duel, _) = login_or_create_char(game_port, "headless_rfl_d", "HeadlessReflD", 0, timeout)
        .map_err(fail_msg)?;
    let (mut cast, _) = login_or_create_char(game_port, "headless_rfl_c", "HeadlessReflC", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut rogue, _) = login_or_create_char(game_port, "headless_rfl_p", "HeadlessReflP", 0, timeout)
        .map_err(fail_msg)?;
    let live_res: Result<(), String> = (|| {
        let duel_id = duel.actor_id().ok_or("missing duel actor_id")?;
        admin_set_level(&mut duel, 20, timeout)?;
        admin_change_class(&mut duel, WARRIOR_CLASS_ID, timeout)?;
        admin_set_level(&mut duel, 40, timeout)?;
        admin_change_class(&mut duel, GLADIATOR_CLASS_ID, timeout)?;
        admin_set_level(&mut duel, 77, timeout)?;
        admin_change_class(&mut duel, 88, timeout)?;
        admin_set_level(&mut cast, 20, timeout)?;
        admin_change_class(&mut cast, WIZARD_CLASS_ID, timeout)?;
        admin_set_level(&mut cast, 77, timeout)?;
        admin_change_class(&mut cast, 13, timeout)?;
        let cast_bssp = equip_mage_weapon_and_bssp(&mut cast, "HeadlessReflC", 30, timeout)?;
        admin_set_level(&mut rogue, 20, timeout)?;
        admin_change_class(&mut rogue, ROGUE_CLASS_ID, timeout)?;
        admin_set_level(&mut rogue, 40, timeout)?;
        admin_change_class(&mut rogue, 8, timeout)?;
        admin_set_level(&mut rogue, 77, timeout)?;
        admin_give_adena(&mut rogue, "HeadlessReflP", 5_000_000, timeout)?;
        let dagger = admin_shop_buy(&mut rogue, "weapon-d", 224, 1, timeout)?
            .into_iter()
            .find(|i| i.item_id == 224)
            .ok_or("Maingauche (224) missing from weapon-d shop")?;
        rogue.use_item(dagger.object_id)?;
        admin_teleport_and_appear(&mut duel, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut cast, OPEN_SPOT.0 + 45, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut rogue, OPEN_SPOT.0 - 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let cast_id = cast.actor_id().ok_or("missing cast actor_id")?;
        let rogue_id = rogue.actor_id().ok_or("missing rogue actor_id")?;
        let seq_rs = duel.next_seq();
        duel.skill_use(340, false, false)?;
        let _ = wait_for_effect(&mut duel, seq_rs, 340, Duration::from_secs(4))?;

        select_target(&mut cast, duel_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        // Negative controls: friendly Battle Heal (1015) and friendly buffs (Shield 1040, Might 1068) must NOT reflect onto caster.
        for friendly_sid in [1015, 1040, 1068] {
            let seq_f = cast.next_seq();
            cast.skill_use(friendly_sid, false, false)?;
            cast.wait_packet(seq_f, timeout.max(Duration::from_secs(6)), |p| p.opcode == Some(0x76))
                .map_err(|e| format!("friendly_skill_{friendly_sid}_missing_0x76: {e}"))?;
            cast.pump(Duration::from_millis(900));
            if latest_abnormal_entries(&cast, seq_f).iter().any(|(sid, _, _)| *sid == friendly_sid) {
                gaps.push(format!("friendly_skill_{friendly_sid}_wrongly_reflected_onto_caster"));
            }
        }
        // Positive magic: cycle Necromancer debuffs (1164/1168/1269) with Sword of Miracles + BSSP,
        // tracking per-skill cooldown/reuse_ms so 1269 (15s) is never fired early, until Riposte Stance (30%) reflects one onto caster.
        let mut reflected_magic = false;
        let debuffs: &[(i32, u64)] = &[(1164, 8_000), (1168, 12_000), (1269, 15_000)];
        let mut next_ready = [Instant::now(); 3];
        for _attempt in 0..24 {
            let (idx, _) = next_ready
                .iter()
                .enumerate()
                .min_by_key(|&(_, t)| *t)
                .expect("non-empty debuffs");
            let wait_until = next_ready[idx];
            while Instant::now() < wait_until {
                let rem = wait_until.saturating_duration_since(Instant::now());
                cast.pump(rem.min(Duration::from_millis(200)));
            }
            let (sid, default_reuse_ms) = debuffs[idx];
            if let Some(obj) = cast_bssp {
                let _ = cast.use_item(obj);
            }
            let seq_p = cast.next_seq();
            let sent_at = Instant::now();
            cast.skill_use(sid, true, false)?;
            let msu_pkt = cast.wait_packet(seq_p, timeout.max(Duration::from_secs(6)), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|m| m.actor_id == cast_id && m.skill_id == sid)
            });
            match msu_pkt.ok().and_then(|p| decode_magic_skill_use(&p.body).ok()) {
                Some(msu) => {
                    let cast_started = Instant::now();
                    let hit_ms = u64::try_from(msu.hit_time_ms.max(200)).unwrap_or(4_000);
                    let reuse_ms = u64::try_from(msu.reuse_ms.max(0))
                        .ok()
                        .filter(|&v| v > 0)
                        .unwrap_or(default_reuse_ms);
                    next_ready[idx] = cast_started + Duration::from_millis(reuse_ms.saturating_add(400));
                    let launch_wait = timeout.max(Duration::from_millis(hit_ms.saturating_add(3_000)));
                    let _ = cast.wait_packet(seq_p, launch_wait, |p| {
                        p.opcode == Some(0x76)
                            && decode_magic_skill_launched(&p.body)
                                .is_ok_and(|l| l.actor_id == cast_id && l.skill_id == sid)
                    });
                    cast.pump(Duration::from_millis(900));
                    if latest_abnormal_entries(&cast, seq_p).iter().any(|(id, _, _)| *id == sid) {
                        reflected_magic = true;
                        break;
                    }
                }
                None => {
                    next_ready[idx] = sent_at + Duration::from_millis(2_000);
                }
            }
        }
        if !reflected_magic {
            gaps.push("riposte_stance_340_never_reflected_magic_debuff_onto_caster".to_string());
        }
        // Restore duel MP and verify Riposte Stance (340) is still active before the Bleed (96) loop
        // so worst-case retries cannot silently drop the toggle from MP drain.
        let _ = admin_restore_mp(&mut duel, duel_id, timeout)?;
        duel.pump(Duration::from_millis(120));
        if !latest_abnormal_entries(&duel, 0).iter().any(|(id, _, _)| *id == 340) {
            let seq_rs2 = duel.next_seq();
            duel.skill_use(340, false, false)?;
            let _ = wait_for_effect(&mut duel, seq_rs2, 340, timeout.max(Duration::from_secs(4)))?;
        }
        // Positive physical: Lv77 Treasure Hunter (8) with Maingauche (224) casts Bleed (96, BaseLandRate=100%, is_magic=false, reuse=13s).
        // Physical skills emit 0x48 (not 0x76), so wait on 0x48 and pump past reuse_ms before each retry (up to 24 real casts).
        select_target(&mut rogue, duel_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut reflected_phys = false;
        let mut phys_next_ready = Instant::now();
        for attempt in 0..24 {
            while Instant::now() < phys_next_ready {
                let rem = phys_next_ready.saturating_duration_since(Instant::now());
                rogue.pump(rem.min(Duration::from_millis(200)));
                duel.pump(Duration::from_millis(10));
            }
            if attempt > 0 && attempt % 4 == 0 {
                let _ = admin_restore_mp(&mut duel, duel_id, timeout)?;
                if !latest_abnormal_entries(&duel, 0).iter().any(|(id, _, _)| *id == 340) {
                    gaps.push(format!("riposte_stance_340_dropped_before_bleed_attempt_{attempt}"));
                    break;
                }
            }
            let seq_ph = rogue.next_seq();
            let sent_at = Instant::now();
            rogue.skill_use(96, true, false)?;
            let msu_pkt = rogue.wait_packet(seq_ph, timeout.max(Duration::from_secs(6)), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|m| m.actor_id == rogue_id && m.skill_id == 96)
            });
            match msu_pkt.ok().and_then(|p| decode_magic_skill_use(&p.body).ok()) {
                Some(msu) => {
                    let cast_started = Instant::now();
                    let hit_ms = u64::try_from(msu.hit_time_ms.max(200)).unwrap_or(1_080);
                    let reuse_ms = u64::try_from(msu.reuse_ms.max(0))
                        .ok()
                        .filter(|&v| v > 0)
                        .unwrap_or(13_000)
                        .max(13_000);
                    phys_next_ready = cast_started + Duration::from_millis(reuse_ms.saturating_add(400));
                    let settle_until = cast_started + Duration::from_millis(hit_ms.saturating_add(900));
                    while Instant::now() < settle_until {
                        let rem = settle_until.saturating_duration_since(Instant::now());
                        rogue.pump(rem.min(Duration::from_millis(200)));
                    }
                    if latest_abnormal_entries(&rogue, seq_ph).iter().any(|(id, _, _)| *id == 96) {
                        reflected_phys = true;
                        break;
                    }
                }
                None => {
                    phys_next_ready = sent_at + Duration::from_millis(2_000);
                }
            }
        }
        if !reflected_phys {
            gaps.push("riposte_stance_340_never_reflected_physical_bleed_96_onto_rogue".to_string());
        }
        Ok(())
    })();
    duel.logout_graceful(Duration::from_secs(2));
    cast.logout_graceful(Duration::from_secs(2));
    rogue.logout_graceful(Duration::from_secs(2));
    if let Err(e) = live_res {
        gaps.push(format!("live_reflect_skill_err: {e}"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "reflectSkill debuff-only or overwrite semantics gap",
            gaps.join("; "),
        ));
    }
    Ok("reflectSkillMagic/Physic overwrite and live Riposte Stance (340) debuff reflection verified".to_string())
}

fn check_new_1_2_debuff_land_rate_0_to_95(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // High advantage case must cap strictly at 95% (non-zero, NOT 99% or 100%).
    let max_rate = calc_skill_effect_success_rate(
        80.0, true, 5000.0, 50.0, false, false, true, 76.0, 20.0, 70.0, 2.0, 1.0, STAT_MEN, 10,
    );
    if max_rate <= 0.0 || max_rate > 95.0 {
        gaps.push(format!("upper_cap={max_rate:.2}% out of (0, 95]"));
    }
    // Extreme disadvantage case must reach 0% (no artificial 1% floor).
    let min_rate = calc_skill_effect_success_rate(
        40.0, true, 10.0, 50_000.0, false, false, false, 10.0, 80.0, 10.0, 2.0, 1.0, STAT_MEN, 45,
    );
    if min_rate > 0.0 {
        gaps.push(format!("lower_floor={min_rate:.2}% > 0% (expected 0%, no artificial 1% floor)"));
    }
    // Immunity (resist=0) gives 0%.
    let immune = calc_skill_effect_success_rate(
        80.0, true, 500.0, 500.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 0.0, STAT_NONE, 20,
    );
    if immune != 0.0 {
        gaps.push(format!("immune_rate={immune:.2}% != 0%"));
    }
    // Magic ratio curve check: doubling mDef roughly halves rate (ratio <= 0.65).
    let r_base = calc_skill_effect_success_rate(
        50.0, true, 400.0, 400.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_MEN, 20,
    );
    let r_double_mdef = calc_skill_effect_success_rate(
        50.0, true, 400.0, 800.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, STAT_MEN, 20,
    );
    if r_base <= 5.0 || r_double_mdef / r_base > 0.65 {
        gaps.push(format!(
            "magic_mdef_curve_invalid: r_base={r_base:.2}% r_double={r_double_mdef:.2}%"
        ));
    }
    // Physical debuff CON scaling positive/negative control.
    let p_con20 = calc_skill_effect_success_rate(
        60.0, false, 0.0, 0.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, l2_c4_rules_core::STAT_CON, 20,
    );
    let p_con43 = calc_skill_effect_success_rate(
        60.0, false, 0.0, 0.0, false, false, false, 40.0, 40.0, 40.0, 2.0, 1.0, l2_c4_rules_core::STAT_CON, 43,
    );
    if p_con20 <= p_con43 || p_con43 <= 0.0 || p_con20 > 95.0 {
        gaps.push(format!("physical_con_scaling_invalid: con20={p_con20:.2}% con43={p_con43:.2}%"));
    }

    // Live TCP: Lv7 vs Lv78 extreme disadvantage (delta <= -20) must resist (0%).
    let (mut low_c, _) = login_or_create_char(game_port, "headless_dl_l", "HeadlessDblL", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut hi_t, _) = login_or_create_char(game_port, "headless_dl_h", "HeadlessDblH", 0, timeout)
        .map_err(fail_msg)?;
    let live_res: Result<(), String> = (|| {
        let hi_id = hi_t.actor_id().ok_or("missing hi_t actor_id")?;
        admin_set_level(&mut low_c, 7, timeout)?;
        admin_set_level(&mut hi_t, 78, timeout)?;
        admin_teleport_and_appear(&mut low_c, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut hi_t, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut low_c, hi_id, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let seq_low = hi_t.next_seq();
        let mut low_casts_fired = 0usize;
        for attempt in 0..2 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(12_500));
            }
            let seq_lc = low_c.next_seq();
            low_c.skill_use(1168, true, false)?;
            let started = low_c
                .wait_packet(seq_lc, Duration::from_secs(6), |p| p.opcode == Some(0x48))
                .is_ok();
            let launched = low_c
                .wait_packet(seq_lc, Duration::from_secs(7), |p| p.opcode == Some(0x76))
                .is_ok();
            if started && launched {
                low_casts_fired += 1;
            }
            hi_t.pump(Duration::from_millis(900));
        }
        if low_casts_fired == 0 {
            gaps.push("lv7_poison_1168_0pct_control_never_completed_0x48_0x76".to_string());
        }
        if latest_abnormal_entries(&hi_t, seq_low).iter().any(|(sid, _, _)| *sid == 1168) {
            gaps.push("lv7_poison_1168_landed_on_lv78_target_violating_0pct_floor".to_string());
        }
        // Positive: Lv74 caster casts Poison (1168) on Lv10 target -> lands in 0x7f.
        admin_set_level(&mut low_c, 74, timeout)?;
        admin_set_level(&mut hi_t, 10, timeout)?;
        std::thread::sleep(Duration::from_millis(12_500));
        let mut landed = false;
        for attempt in 0..4 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(12_500));
            }
            let seq_hi = hi_t.next_seq();
            let seq_hc = low_c.next_seq();
            low_c.skill_use(1168, true, false)?;
            let _ = low_c.wait_packet(seq_hc, Duration::from_secs(7), |p| p.opcode == Some(0x76));
            hi_t.pump(Duration::from_millis(900));
            if latest_abnormal_entries(&hi_t, seq_hi).iter().any(|(sid, _, _)| *sid == 1168) {
                landed = true;
                break;
            }
        }
        if !landed {
            gaps.push("lv74_poison_1168_did_not_land_on_lv10_target".to_string());
        }
        Ok(())
    })();
    low_c.logout_graceful(Duration::from_secs(2));
    hi_t.logout_graceful(Duration::from_secs(2));
    if let Err(e) = live_res {
        gaps.push(format!("live_debuff_land_err: {e}"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "debuff land rate range or live land/resist does not match C4 [0%, 95%]",
            gaps.join("; "),
        ));
    }
    Ok(format!("debuff land rate [0%, 95%] verified core+live (min={min_rate}, max={max_rate:.2})"))
}

fn check_new_1_3_dispel_cancel_bane_mass(
    game_port: u16,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let map = load_active_skills_map(data_dir).map_err(fail_msg)?;
    let mut gaps = Vec::new();
    for (sid, label) in [(1056, "Cancel"), (1350, "Warrior Bane"), (1351, "Mage Bane")] {
        if let Some(s) = map.get(&sid) {
            let lv0 = s.get("levels").and_then(Value::as_array).and_then(|a| a.first());
            if lv0.and_then(|l| l.get("magicLevel")).is_none() {
                gaps.push(format!("{label}_{sid}_missing_magicLevel_for_dispel_formula"));
            }
        } else {
            gaps.push(format!("{label}_{sid}_missing_from_active_json"));
        }
    }
    // Positive control: select_cancel_effects_with_vuln MUST remove a normal dispellable buff on roll=0.0.
    let normal_buff = CleanEffectEntry {
        key: "might",
        category: "buff",
        stack_family: Some("pAtk"),
        kind_type: "buff",
        level: 3,
        magic_level: 40,
        dispellable: true,
        debuff: false,
    };
    let sel_pos = select_cancel_effects_with_vuln(&[normal_buff], 5, &[0.0], true, 0.0, 1.0);
    if sel_pos.removed != vec!["might"] {
        gaps.push(format!("cancel_positive_control_failed(removed={:?})", sel_pos.removed));
    }
    // Negative control: `magic_level == -1` buffs MUST be immune when prob < 100.
    let immune_buff = CleanEffectEntry {
        key: "noblesse_immune",
        category: "buff",
        stack_family: None,
        kind_type: "buff",
        level: 1,
        magic_level: -1,
        dispellable: true,
        debuff: false,
    };
    let sel_imm = select_cancel_effects_with_vuln(&[immune_buff.clone()], 5, &[0.0], true, 0.0, 1.0);
    if !sel_imm.removed.is_empty() {
        gaps.push("cancel_removed_magic_level_minus_1_immune_buff".to_string());
    }
    // Positive override control: base_prob >= 100.0 MUST override magic_level == -1 immunity!
    let sel_ovr = select_cancel_effects_with_vuln(&[immune_buff], 5, &[0.0], true, 100.0, 1.0);
    if sel_ovr.removed != vec!["noblesse_immune"] {
        gaps.push(format!(
            "cancel_base_prob_100_did_not_override_magic_level_minus_1(removed={:?})",
            sel_ovr.removed
        ));
    }
    // c4_dispel_effect_chance checks: delta level, remaining duration bonus, -1 immunity.
    let dc_imm = c4_dispel_effect_chance(74, -1, 25.0, 600.0);
    let dc_ovr = c4_dispel_effect_chance(74, -1, 100.0, 600.0);
    let dc_hi = c4_dispel_effect_chance(74, 40, 25.0, 1200.0);
    let dc_lo = c4_dispel_effect_chance(40, 74, 25.0, 0.0);
    if dc_imm != 0.0 || dc_ovr != 100.0 || dc_hi <= dc_lo || dc_hi > 75.0 || dc_lo < 25.0 {
        gaps.push(format!(
            "c4_dispel_effect_chance_invalid(imm={dc_imm}, ovr={dc_ovr}, hi={dc_hi}, lo={dc_lo})"
        ));
    }
    // Mass Bane family check via select_bane_effects.
    let haste = CleanEffectEntry {
        key: "haste",
        category: "buff",
        stack_family: Some("pAtkSpeedUp"),
        kind_type: "buff",
        level: 2,
        magic_level: 52,
        dispellable: true,
        debuff: false,
    };
    let shield_b = CleanEffectEntry {
        key: "shield",
        category: "buff",
        stack_family: Some("pDef"),
        kind_type: "buff",
        level: 3,
        magic_level: 44,
        dispellable: true,
        debuff: false,
    };
    let mb_sel = select_bane_effects(&[haste, shield_b], "pAtkSpeedUp", 1, 0.0);
    if mb_sel.removed != vec!["haste"] || mb_sel.kept != vec!["shield"] {
        gaps.push(format!(
            "select_bane_effects_family_filter_mismatch(removed={:?}, kept={:?})",
            mb_sel.removed, mb_sel.kept
        ));
    }
    let r_lv1 = cancel_rate(1);
    let r_lv10 = cancel_rate(10);
    if (r_lv1 - 75.0).abs() < 0.01 && (r_lv10 - 25.0).abs() < 0.01 {
        gaps.push(format!(
            "cancel_rate_uses_legacy_150_div_1_plus_lv(lv1={r_lv1:.1}, lv10={r_lv10:.1})"
        ));
    }

    // Live TCP: Arcana Lord (96, Lv78) casts Warrior Bane (1350) and Mage Bane (1351);
    // Sorcerer (12, Lv74) casts Cancel (1056) against 4+ Prophet buffs + non-dispellable toggle (Vicious Stance 312).
    let (mut tgt, _) = login_or_create_char(game_port, "headless_dsp_t", "HeadlessDispT", 0, timeout)
        .map_err(fail_msg)?;
    let (mut pp, _) = login_or_create_char(game_port, "headless_dsp_p", "HeadlessDispP", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut bane, _) = login_or_create_char(game_port, "headless_dsp_b", "HeadlessDispB", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut sorc, _) = login_or_create_char(game_port, "headless_dsp_s", "HeadlessDispS", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let live_res: Result<(), String> = (|| {
        let tgt_id = tgt.actor_id().ok_or("missing tgt actor_id")?;
        admin_set_level(&mut tgt, 20, timeout)?;
        admin_change_class(&mut tgt, WARRIOR_CLASS_ID, timeout)?;
        admin_set_level(&mut tgt, 52, timeout)?;
        admin_set_level(&mut pp, 20, timeout)?;
        admin_change_class(&mut pp, CLERIC_CLASS_ID, timeout)?;
        admin_set_level(&mut pp, 52, timeout)?;
        admin_change_class(&mut pp, 17, timeout)?;
        admin_set_level(&mut bane, 20, timeout)?;
        admin_change_class(&mut bane, WIZARD_CLASS_ID, timeout)?;
        admin_set_level(&mut bane, 40, timeout)?;
        admin_change_class(&mut bane, 14, timeout)?;
        admin_set_level(&mut bane, 78, timeout)?;
        admin_change_class(&mut bane, 96, timeout)?;
        let bane_bssp = equip_mage_weapon_and_bssp(&mut bane, "HeadlessDispB", 20, timeout)?;
        admin_set_level(&mut sorc, 20, timeout)?;
        admin_change_class(&mut sorc, WIZARD_CLASS_ID, timeout)?;
        admin_set_level(&mut sorc, 74, timeout)?;
        admin_change_class(&mut sorc, SORCERER_CLASS_ID, timeout)?;
        let sorc_bssp = equip_mage_weapon_and_bssp(&mut sorc, "HeadlessDispS", 20, timeout)?;
        admin_teleport_and_appear(&mut tgt, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut pp, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut bane, OPEN_SPOT.0 - 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut sorc, OPEN_SPOT.0, OPEN_SPOT.1 + 40, OPEN_SPOT.2, timeout)?;
        select_target(&mut pp, tgt_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        for sid in [1040, 1068, 1086, 1085] {
            let seq_b = tgt.next_seq();
            pp.skill_use(sid, false, false)?;
            let _ = wait_for_effect(&mut tgt, seq_b, sid, Duration::from_secs(6));
        }
        tgt.pump(Duration::from_millis(200));
        let pre_icons = latest_abnormal_entries(&tgt, 0);
        if !pre_icons.iter().any(|(sid, _, _)| *sid == 1086)
            || !pre_icons.iter().any(|(sid, _, _)| *sid == 1085)
        {
            return Err(format!("prophet_buffs_missing_before_bane(icons={pre_icons:?})"));
        }
        let ui_buffed = latest_user_info_for(&tgt, tgt_id, 0).ok_or("missing buffed UserInfo")?;
        select_target(&mut bane, tgt_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let cast_single_bane_once = |caster: &mut C4WireClient, sid: i32| -> Result<(), String> {
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            loop {
                if let Some(obj) = bane_bssp {
                    let _ = caster.use_item(obj);
                }
                let seq_try = caster.next_seq();
                caster.skill_use(sid, true, false)?;
                if caster
                    .wait_packet(seq_try, Duration::from_millis(1200), |p| {
                        p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == sid)
                    })
                    .is_ok()
                {
                    let _ = caster.wait_packet(seq_try, Duration::from_secs(8), |p| p.opcode == Some(0x76));
                    return Ok(());
                }
                if std::time::Instant::now() >= deadline {
                    return Err(format!("single_bane_{sid}_cast_timed_out"));
                }
                caster.pump(Duration::from_millis(750));
            }
        };
        let mut wb_ok = false;
        for _attempt in 0..10 {
            let seq_wb = tgt.next_seq();
            cast_single_bane_once(&mut bane, 1350)?;
            tgt.pump(Duration::from_millis(400));
            let icons = if tgt.packets_from(seq_wb).any(|p| p.opcode == Some(0x7f)) {
                latest_abnormal_entries(&tgt, seq_wb)
            } else {
                latest_abnormal_entries(&tgt, 0)
            };
            if !icons.iter().any(|(sid, _, _)| *sid == 1086) {
                wb_ok = true;
                // Negative control: unrelated buffs Shield (1040) & Might (1068) MUST survive Bane!
                if !icons.iter().any(|(sid, _, _)| *sid == 1040) || !icons.iter().any(|(sid, _, _)| *sid == 1068) {
                    gaps.push(format!("warrior_bane_1350_removed_unrelated_buffs(icons={icons:?})"));
                }
                let ui_wait = timeout.max(Duration::from_secs(4));
                let _ = tgt.wait_packet(seq_wb, ui_wait, |p| {
                    p.opcode == Some(0x04)
                        && decode_user_info(&p.body)
                            .is_ok_and(|u| u.actor_id == tgt_id && u.atk_spd < ui_buffed.atk_spd)
                });
                let ui_wb = latest_user_info_for(&tgt, tgt_id, 0).unwrap_or(ui_buffed.clone());
                if ui_wb.atk_spd >= ui_buffed.atk_spd {
                    gaps.push(format!("warrior_bane_1350_did_not_drop_atk_spd({}->{})", ui_buffed.atk_spd, ui_wb.atk_spd));
                }
                break;
            }
        }
        if !wb_ok {
            gaps.push("warrior_bane_1350_did_not_remove_haste_1086_live".to_string());
        }
        let mut mb_ok = false;
        for _attempt in 0..10 {
            let seq_mb = tgt.next_seq();
            cast_single_bane_once(&mut bane, 1351)?;
            tgt.pump(Duration::from_millis(400));
            let icons = if tgt.packets_from(seq_mb).any(|p| p.opcode == Some(0x7f)) {
                latest_abnormal_entries(&tgt, seq_mb)
            } else {
                latest_abnormal_entries(&tgt, 0)
            };
            if !icons.iter().any(|(sid, _, _)| *sid == 1085) {
                mb_ok = true;
                if !icons.iter().any(|(sid, _, _)| *sid == 1040) || !icons.iter().any(|(sid, _, _)| *sid == 1068) {
                    gaps.push(format!("mage_bane_1351_removed_unrelated_buffs(icons={icons:?})"));
                }
                let ui_wait = timeout.max(Duration::from_secs(4));
                let _ = tgt.wait_packet(seq_mb, ui_wait, |p| {
                    p.opcode == Some(0x04)
                        && decode_user_info(&p.body)
                            .is_ok_and(|u| u.actor_id == tgt_id && u.cast_spd < ui_buffed.cast_spd)
                });
                let ui_mb = latest_user_info_for(&tgt, tgt_id, 0).unwrap_or(ui_buffed.clone());
                if ui_mb.cast_spd >= ui_buffed.cast_spd {
                    gaps.push(format!("mage_bane_1351_did_not_drop_cast_spd({}->{})", ui_buffed.cast_spd, ui_mb.cast_spd));
                }
                break;
            }
        }
        if !mb_ok {
            gaps.push("mage_bane_1351_did_not_remove_acumen_1085_live".to_string());
        }
        // Live Mass Warrior Bane (1344) & Mass Mage Bane (1345) via Lv78 Soultaker (classId 95) inside radius 300.
        let (mut staker, _) = login_or_create_char(game_port, "headless_dsp_m", "HeadlessDispM", HUMAN_MYSTIC_CLASS_ID, timeout)?;
        let mass_res: Result<(), String> = (|| {
            admin_set_level(&mut staker, 20, timeout)?;
            admin_change_class(&mut staker, WIZARD_CLASS_ID, timeout)?;
            admin_set_level(&mut staker, 40, timeout)?;
            admin_change_class(&mut staker, 13, timeout)?;
            admin_set_level(&mut staker, 78, timeout)?;
            admin_change_class(&mut staker, 95, timeout)?;
            let staker_bssp = equip_mage_weapon_and_bssp(&mut staker, "HeadlessDispM", 40, timeout)?;
            admin_teleport_and_appear(&mut staker, OPEN_SPOT.0, OPEN_SPOT.1 - 80, OPEN_SPOT.2, timeout)?;
            // Buff staker with Acumen (1085) so 30s-reuse Mass Banes cycle faster.
            if let Some(staker_id) = staker.actor_id() {
                select_target(&mut pp, staker_id, OPEN_SPOT.0, OPEN_SPOT.1 - 80, OPEN_SPOT.2, timeout)?;
                let seq_st_ac = staker.next_seq();
                pp.skill_use(1085, false, false)?;
                let _ = wait_for_effect(&mut staker, seq_st_ac, 1085, Duration::from_secs(6));
            }
            let pp_id = pp.actor_id().ok_or("missing pp actor_id")?;
            admin_restore_mp(&mut pp, pp_id, timeout)?;
            select_target(&mut pp, tgt_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            for sid in [1040, 1068, 1086, 1085] {
                let seq_pp = pp.next_seq();
                let seq_mb0 = tgt.next_seq();
                pp.skill_use(sid, false, false)?;
                let _ = pp.wait_packet(seq_pp, Duration::from_secs(8), |p| p.opcode == Some(0x76));
                wait_for_effect(&mut tgt, seq_mb0, sid, Duration::from_secs(6))
                    .map_err(|e| format!("mass_bane_rebuff_{sid}_failed: {e}"))?;
            }
            select_target(&mut staker, tgt_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            // Helper: wait out actual skill reuse (1344/1345 have 30s base reuse) until 0x48 starts, then await 0x76.
            let cast_mass_bane_once = |caster: &mut C4WireClient, sid: i32| -> Result<(), String> {
                let deadline = std::time::Instant::now() + Duration::from_secs(40);
                loop {
                    if let Some(obj) = staker_bssp {
                        let _ = caster.use_item(obj);
                    }
                    let seq_try = caster.next_seq();
                    caster.skill_use(sid, true, false)?;
                    if caster
                        .wait_packet(seq_try, Duration::from_millis(1200), |p| {
                            p.opcode == Some(0x48)
                                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == sid)
                        })
                        .is_ok()
                    {
                        let _ = caster.wait_packet(seq_try, Duration::from_secs(8), |p| p.opcode == Some(0x76));
                        return Ok(());
                    }
                    if std::time::Instant::now() >= deadline {
                        return Err(format!("mass_bane_{sid}_never_accepted_0x48_within_40s"));
                    }
                    std::thread::sleep(Duration::from_millis(1000));
                }
            };
            // Interleave 1344 & 1345 casts because they have independent 30s reuse timers:
            // firing 1345 immediately during 1344's cooldown halves wall time while requiring a
            // fresh post-cast 0x7f (never falling back to seq=0) and verifying mutual buff isolation
            // (1344 must not remove Acumen 1085; 1345 must not remove Haste 1086).
            let mut mwb_ok = false;
            let mut mmb_ok = false;
            for _round in 0..10 {
                if !mwb_ok {
                    let seq_mw = tgt.next_seq();
                    cast_mass_bane_once(&mut staker, 1344)?;
                    tgt.pump(Duration::from_millis(900));
                    if tgt.packets_from(seq_mw).any(|p| p.opcode == Some(0x7f)) {
                        let icons = latest_abnormal_entries(&tgt, seq_mw);
                        if !mmb_ok && !icons.iter().any(|(sid, _, _)| *sid == 1085) {
                            gaps.push(format!("mass_warrior_bane_1344_removed_mage_buff_1085(icons={icons:?})"));
                        }
                        if !icons.iter().any(|(sid, _, _)| *sid == 1086) {
                            mwb_ok = true;
                            if !icons.iter().any(|(sid, _, _)| *sid == 1040) || !icons.iter().any(|(sid, _, _)| *sid == 1068) {
                                gaps.push(format!("mass_warrior_bane_1344_removed_unrelated_buffs(icons={icons:?})"));
                            }
                        }
                    }
                }
                if !mmb_ok {
                    let seq_mm = tgt.next_seq();
                    cast_mass_bane_once(&mut staker, 1345)?;
                    tgt.pump(Duration::from_millis(900));
                    if tgt.packets_from(seq_mm).any(|p| p.opcode == Some(0x7f)) {
                        let icons = latest_abnormal_entries(&tgt, seq_mm);
                        if !mwb_ok && !icons.iter().any(|(sid, _, _)| *sid == 1086) {
                            gaps.push(format!("mass_mage_bane_1345_removed_warrior_buff_1086(icons={icons:?})"));
                        }
                        if !icons.iter().any(|(sid, _, _)| *sid == 1085) {
                            mmb_ok = true;
                            if !icons.iter().any(|(sid, _, _)| *sid == 1040) || !icons.iter().any(|(sid, _, _)| *sid == 1068) {
                                gaps.push(format!("mass_mage_bane_1345_removed_unrelated_buffs(icons={icons:?})"));
                            }
                        }
                    }
                }
                if mwb_ok && mmb_ok {
                    break;
                }
            }
            if !mwb_ok {
                gaps.push("mass_warrior_bane_1344_did_not_remove_haste_1086_live".to_string());
            }
            if !mmb_ok {
                gaps.push("mass_mage_bane_1345_did_not_remove_acumen_1085_live".to_string());
            }
            Ok(())
        })();
        staker.logout_graceful(Duration::from_secs(2));
        mass_res?;
        // Live Cancel (1056) probe: re-buff target with 6 buffs + non-dispellable toggle Vicious Stance (312).
        for sid in [1040, 1068, 1086, 1085, 1204, 1036] {
            let seq_rb = tgt.next_seq();
            pp.skill_use(sid, false, false)?;
            wait_for_effect(&mut tgt, seq_rb, sid, Duration::from_secs(6))
                .map_err(|e| format!("cancel_rebuff_{sid}_failed: {e}"))?;
        }
        let seq_vs = tgt.next_seq();
        tgt.skill_use(312, false, false)?;
        let _ = wait_for_effect(&mut tgt, seq_vs, 312, Duration::from_secs(5))
            .map_err(|e| format!("Vicious Stance (312) toggle failed before Cancel probe: {e}"))?;
        tgt.pump(Duration::from_millis(200));
        let pre_cancel_buffs: BTreeSet<i32> = latest_abnormal_entries(&tgt, 0)
            .into_iter()
            .map(|(id, _, _)| id)
            .filter(|&id| id != 312)
            .collect();
        if pre_cancel_buffs.len() < 6 {
            gaps.push(format!(
                "cancel_1056_pre_buff_count_{}_below_6_cap_not_exercised(buffs={pre_cancel_buffs:?})",
                pre_cancel_buffs.len()
            ));
        }
        select_target(&mut sorc, tgt_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut cancel_ok = false;
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(12_500));
            }
            if let Some(obj) = sorc_bssp {
                let _ = sorc.use_item(obj);
            }
            let seq_cn = tgt.next_seq();
            let seq_cn_s = sorc.next_seq();
            sorc.skill_use(1056, true, false)?;
            let _ = sorc.wait_packet(seq_cn_s, Duration::from_secs(8), |p| p.opcode == Some(0x76));
            tgt.pump(Duration::from_millis(900));
            let after_entries = if tgt.packets_from(seq_cn).any(|p| p.opcode == Some(0x7f)) {
                latest_abnormal_entries(&tgt, seq_cn)
            } else {
                latest_abnormal_entries(&tgt, 0)
            };
            if !after_entries.iter().any(|(id, _, _)| *id == 312) {
                gaps.push("cancel_1056_wrongly_removed_non_dispellable_toggle_312".to_string());
            }
            let after_buffs: BTreeSet<i32> = after_entries
                .into_iter()
                .map(|(id, _, _)| id)
                .filter(|&id| id != 312)
                .collect();
            let removed_count = pre_cancel_buffs.difference(&after_buffs).count();
            if removed_count > 5 {
                gaps.push(format!("cancel_1056_removed_{removed_count}_buffs_exceeding_cap_5"));
                cancel_ok = true;
                break;
            }
            if (1..=5).contains(&removed_count) {
                cancel_ok = true;
                break;
            }
        }
        if !cancel_ok {
            gaps.push("cancel_1056_never_removed_1_to_5_buffs_live".to_string());
        }
        Ok(())
    })();
    tgt.logout_graceful(Duration::from_secs(2));
    pp.logout_graceful(Duration::from_secs(2));
    bane.logout_graceful(Duration::from_secs(2));
    sorc.logout_graceful(Duration::from_secs(2));
    if let Err(e) = live_res {
        gaps.push(format!("live_bane_err: {e}"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "dispel/cancel/bane rules diverge from C4 (magic_level -1 immunity, formula, live Bane)",
            gaps.join("; "),
        ));
    }
    Ok("Cancel, Warrior Bane (1350), Mage Bane (1351) formulas, controls, and live stat recalc verified".to_string())
}

fn check_new_1_4_blow_backstab_caps_shield_dex_crit(
    _repo_root: &Path,
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // 1. Fatal Blow behind cap: exact upper bound 80% AND positive lower bound (< 80% when low).
    let fb_behind_cap = c4_blow_land_chance_with_mode(1.25, 1.0, 7300.0, 1.5, 25.0, true, false, false);
    if (fb_behind_cap - 80.0).abs() > 1e-6 {
        gaps.push(format!("fatal_blow_behind_cap={fb_behind_cap:.4}% (expected 80.0%)"));
    }
    let fb_behind_low = c4_blow_land_chance_with_mode(1.01, 1.0, 73.0, 1.0, 0.0, true, false, false);
    if !(1.0..10.0).contains(&fb_behind_low) {
        gaps.push(format!("fatal_blow_behind_low={fb_behind_low:.4}% out of (1, 10)"));
    }
    // Overflow product * 0.0 must never produce NaN.
    let inf_zero = c4_blow_land_chance_with_mode(1e200, 1e200, 0.0, 0.0, 0.0, true, false, false);
    if !inf_zero.is_finite() || inf_zero != 0.0 {
        gaps.push(format!("c4_blow_inf_zero_not_guarded({inf_zero})"));
    }
    // 2. DEX-scaled 2x blow crit exact values & roll boundaries.
    let low_dex_crit = c4_blow_crit_chance_pct(0.9, 25.0);
    let high_dex_crit = c4_blow_crit_chance_pct(1.2, 25.0);
    if (low_dex_crit - 0.225).abs() > 1e-9 || (high_dex_crit - 0.30).abs() > 1e-9 {
        gaps.push(format!("blow_crit_exact_mismatch: low={low_dex_crit} high={high_dex_crit}"));
    }
    if !c4_blow_crit_rolls(1.2, 25.0, 0.0029) || c4_blow_crit_rolls(1.2, 25.0, 0.0031) {
        gaps.push("blow_crit_roll_boundary_invalid".to_string());
    }
    // 3. Backstab front/side cap in Layer-1-wired `c4_blow_land_chance_with_mode`: strictly in (0%, 3%]
    //    when `require_behind && !behind`, 100% rear cap for Backstab, and > 3% for non-backstab frontal blows.
    let c4_bs_front = c4_blow_land_chance_with_mode(1.25, 1.5, 40.0, 1.5, 0.0, false, true, true);
    let c4_bs_side = c4_blow_land_chance_with_mode(1.25, 1.5, 40.0, 1.5, 0.0, false, false, true);
    let c4_bs_behind = c4_blow_land_chance_with_mode(1.25, 1.0, 7300.0, 1.5, 25.0, true, false, true);
    let c4_non_bs_front = c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 1.0, 0.0, false, true, false);
    if !(c4_bs_front > 0.0 && c4_bs_front <= 3.0) || !(c4_bs_side > 0.0 && c4_bs_side <= 3.0) {
        gaps.push(format!("c4_backstab_front_side_out_of_range(front={c4_bs_front:.4}%, side={c4_bs_side:.4}%)"));
    }
    if (c4_bs_behind - 100.0).abs() > 1e-6 || c4_non_bs_front <= 3.0 {
        gaps.push(format!("c4_blow_mode_mismatch(bs_behind={c4_bs_behind:.4}%, non_bs_front={c4_non_bs_front:.4}%)"));
    }
    // 4. 3x shield block rate against blows (facing) and 0% from behind.
    let (p1, s1) = c4_shield_chances(20.0, 1.01, true, false);
    let (pb, sb) = c4_blow_shield_chances(20.0, 1.01, true, false);
    if ((pb + sb) - (p1 + s1) * 3.0).abs() > 1e-9 {
        gaps.push(format!("blow_shield_not_3x: base={}, blow={}", p1 + s1, pb + sb));
    }
    if c4_blow_roll_shield(20.0, 1.01, true, false, 0.50, 0.50) != SHIELD_DEFENSE_SUCCEED
        || c4_roll_shield(20.0, 1.01, true, false, 0.50, 0.50) != SHIELD_DEFENSE_FAILED
        || c4_blow_roll_shield(20.0, 1.01, false, false, 0.01, 0.50) != SHIELD_DEFENSE_FAILED
    {
        gaps.push("blow_shield_3x_roll_control_failed".to_string());
    }

    // 5. Live GameServer TCP E2E:
    //    - Phase 1a/1c: Frontal Mortal Blow (16) across 10 THs against Lv74 Paladin with Shield Mastery Lv4
    //      (rShldMul 2.0 -> 40% base, DEX 30 factor 1.10 -> 1x = 44% vs 3x = 132% -> 100% block) and
    //      Shield of Nightmare (2498, A-grade, pDef=256 so even a 0.495% 2x blow crit on a blocked hit
    //      stays <= 0.71 * un_med < 0.80 * un_med). Collect >= 10 shielded hits + >= 8 unshielded hits
    //      and assert EVERY shielded hit is blocked (`max(sh) <= un_med * 0.80`): reverting 3x -> 1x fails >99.97%.
    //    - Phase 1b: Frontal Backstab (30) across all 10 THs proves live frontal Backstab is capped (<= 3/10).
    //    - Phase 2: Behind Backstab (30) across 10 THs x 4 rounds (40 casts) proves the 100% rear cap live
    //      (`stats.cap_hits >= 34 && stats.cap_misses == 0`; reverting to 80% fails with `P(0 misses in 40) = 0.013%`).
    const PALADIN_CLASS_ID: i32 = 5;
    const TREASURE_HUNTER_CLASS_ID: i32 = 8;
    const NIGHTMARE_SHIELD_ID: i32 = 2498;
    const DAGGER_ID: i32 = 10;
    struct BlowLiveStats {
        shielded: Vec<i32>,
        unshielded: Vec<i32>,
        front_bs_hits: usize,
        front_bs_misses: usize,
        cap_hits: usize,
        cap_misses: usize,
        cap_rejects: usize,
    }
    let live_res: Result<BlowLiveStats, String> = (|| {
        let (mut tank, _) = login_or_create_char(game_port, "headless_bs_t", "HeadlessBsT", 0, timeout)?;
        admin_set_level(&mut tank, 20, timeout)?;
        admin_change_class(&mut tank, KNIGHT_CLASS_ID, timeout)?;
        admin_set_level(&mut tank, 40, timeout)?;
        admin_change_class(&mut tank, PALADIN_CLASS_ID, timeout)?;
        admin_set_level(&mut tank, 74, timeout)?;
        let tank_id = tank.actor_id().ok_or("missing tank actor_id")?;
        admin_give_adena(&mut tank, "HeadlessBsT", 5_000_000, timeout)?;
        let inv_sh = admin_shop_buy(&mut tank, "armor-a", NIGHTMARE_SHIELD_ID, 1, timeout)?;
        let shield_obj = inv_sh
            .iter()
            .find(|i| i.item_id == NIGHTMARE_SHIELD_ID)
            .map(|i| i.object_id)
            .ok_or("Shield of Nightmare 2498 missing")?;
        tank.use_item(shield_obj)?;
        tank.pump(Duration::from_millis(250));
        // Locate a passive Young Keltir for exact geodata floor Z, then walk +40 along +X
        // and verify MoveToLocation (0x01) filtered by exact tank_id so heading settles at +X (head = 0).
        let (tx, ty, tz) = {
            admin_teleport_and_appear(&mut tank, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
            let keltir = wait_for_mob(&mut tank, YOUNG_KELTIR_ID, true, &std::collections::HashSet::new(), 2500.0, timeout)?;
            admin_teleport_and_appear(&mut tank, keltir.x, keltir.y, keltir.z, timeout)?;
            let seq_w = tank.next_seq();
            tank.walk(keltir.x + 40, keltir.y, keltir.z, keltir.x, keltir.y, keltir.z)?;
            let mv_pkt = tank
                .wait_packet(seq_w, timeout, |p| {
                    p.opcode == Some(0x25)
                        || (p.opcode == Some(0x01)
                            && p.body.len() >= 17
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == tank_id)
                })
                .map_err(|e| format!("tank walk +X wait 0x01: {e}"))?;
            if mv_pkt.opcode != Some(0x01) || mv_pkt.body.len() < 17 {
                return Err(format!("tank walk +X rejected or malformed (op={:?}, len={})", mv_pkt.opcode, mv_pkt.body.len()));
            }
            let dx = i32::from_le_bytes([mv_pkt.body[5], mv_pkt.body[6], mv_pkt.body[7], mv_pkt.body[8]]);
            let dy = i32::from_le_bytes([mv_pkt.body[9], mv_pkt.body[10], mv_pkt.body[11], mv_pkt.body[12]]);
            let dz = i32::from_le_bytes([mv_pkt.body[13], mv_pkt.body[14], mv_pkt.body[15], mv_pkt.body[16]]);
            tank.pump(Duration::from_millis(900));
            (dx, dy, dz)
        };

        let spawn_th_at = |idx: usize, dx: i32, dy: i32| -> Result<C4WireClient, String> {
            let acc = format!("headless_bm{idx}");
            let name = format!("HeadlessBm{idx}");
            let (mut c, _) = login_or_create_char(game_port, &acc, &name, 0, timeout)?;
            admin_set_level(&mut c, 20, timeout)?;
            admin_change_class(&mut c, ROGUE_CLASS_ID, timeout)?;
            admin_set_level(&mut c, 40, timeout)?;
            admin_change_class(&mut c, TREASURE_HUNTER_CLASS_ID, timeout)?;
            admin_give_adena(&mut c, &name, 50_000, timeout)?;
            let inv_w = admin_shop_buy(&mut c, "weapon-none", DAGGER_ID, 1, timeout)?;
            let w_obj = inv_w
                .iter()
                .find(|it| it.item_id == DAGGER_ID)
                .map(|it| it.object_id)
                .ok_or("Dagger 10 missing")?;
            c.use_item(w_obj)?;
            c.pump(Duration::from_millis(160));
            admin_teleport_and_appear(&mut c, tx + dx, ty + dy, tz, timeout)?;
            select_target(&mut c, tank_id, tx, ty, tz, timeout)?;
            Ok(c)
        };

        // Spawn all 10 Treasure Hunters up front at (+30, 0) for Phase 1a/1b/1c, then reuse behind for Phase 2.
        let mut attackers = Vec::new();
        for i in 0..10 {
            attackers.push(spawn_th_at(i, 30, 0)?);
        }

        let collect_hits_until = |tank_c: &mut C4WireClient,
                                  atks: &mut [C4WireClient],
                                  skill_id: i32,
                                  min_hits: usize,
                                  min_rounds: usize,
                                  max_rounds: usize|
         -> Result<(Vec<i32>, usize, usize, Instant), String> {
            let mut dmgs = Vec::new();
            let mut misses = 0usize;
            let mut rejects = 0usize;
            let mut last_cast_at = Instant::now();
            for r in 0..max_rounds {
                admin_set_level(tank_c, 74, timeout)?;
                for c in atks.iter_mut() {
                    if let Some(aid) = c.actor_id()
                        && latest_actor_mp(c, aid, 0).unwrap_or(0) < 120
                    {
                        admin_restore_mp(c, aid, timeout)?;
                    }
                }
                let seqs: Vec<u64> = atks.iter().map(|c| c.next_seq()).collect();
                last_cast_at = Instant::now();
                for c in atks.iter_mut() {
                    c.skill_use(skill_id, true, false)?;
                }
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut resolved = vec![false; atks.len()];
                while Instant::now() < deadline && resolved.iter().any(|&done| !done) {
                    for (idx, (c, &sq)) in atks.iter_mut().zip(seqs.iter()).enumerate() {
                        if resolved[idx] {
                            continue;
                        }
                        let _ = c.poll_packet(Duration::from_millis(30));
                        for pkt in c.packets_from(sq) {
                            if pkt.opcode == Some(0x25) {
                                rejects += 1;
                                resolved[idx] = true;
                                break;
                            }
                            if pkt.opcode == Some(0x64)
                                && let Ok(sm) = decode_system_message(&pkt.body)
                                && (sm.message_id == 35 || sm.message_id == 43)
                            {
                                if sm.message_id == 35
                                    && let Some(SysMsgParam::Int { value, .. }) = sm.params.first()
                                {
                                    dmgs.push(*value);
                                } else {
                                    misses += 1;
                                }
                                resolved[idx] = true;
                                break;
                            }
                        }
                    }
                    let _ = tank_c.poll_packet(Duration::from_millis(15));
                }
                if r + 1 >= min_rounds && dmgs.len() >= min_hits {
                    break;
                }
                if r + 1 < max_rounds {
                    let elapsed = last_cast_at.elapsed();
                    if elapsed < Duration::from_secs(12) {
                        std::thread::sleep(Duration::from_secs(12) - elapsed);
                    }
                }
            }
            Ok((dmgs, misses, rejects, last_cast_at))
        };

        // Phase 1a: Shielded frontal Mortal Blow (16) -> collect >= 12 landed hits (all must be blocked).
        let (shielded_dmgs, _, _, last_mb_cast) = collect_hits_until(&mut tank, &mut attackers, 16, 12, 2, 5)?;

        // Wait for Mortal Blow's post-hit coolTime (720ms) to finish before casting Backstab (30).
        std::thread::sleep(Duration::from_millis(1500));

        // Phase 1b: Frontal Backstab (30) while attackers are in front -> proves 3% front cap live (<= 3/10).
        let (front_bs_dmgs, front_bs_misses, front_bs_rejects, last_front_bs_cast) =
            collect_hits_until(&mut tank, &mut attackers, 30, 0, 1, 1)?;
        if front_bs_rejects > 2 {
            return Err(format!("front_bs_excessive_rejects({front_bs_rejects})"));
        }

        // Phase 1c: Unequip shield for unshielded frontal Mortal Blow (16) negative control (>= 10 hits).
        tank.use_item(shield_obj)?;
        tank.pump(Duration::from_millis(250));
        if last_mb_cast.elapsed() < Duration::from_secs(12) {
            std::thread::sleep(Duration::from_secs(12) - last_mb_cast.elapsed());
        }
        let (unshielded_dmgs, _, _, _) = collect_hits_until(&mut tank, &mut attackers, 16, 10, 2, 5)?;

        // Phase 2: 100% Backstab rear cap live check — equip S-grade heavy armor (no shield) + full buffs
        // on `tank` so 10 simultaneous rear Backstabs cannot kill it mid-round (`admin_set_level` does not revive).
        for armor_id in [6373, 6374, 6375, 6376, 6378] {
            buy_and_equip_active_skill_item(&mut tank, "armor-s", armor_id, timeout)?;
        }
        admin_full_buff(&mut tank, timeout)?;
        let tank_p2_seq = tank.next_seq();
        // Move all 10 THs behind tank (-30, 0) and run 4 rounds (40 casts).
        for c in attackers.iter_mut() {
            admin_teleport_and_appear(c, tx - 30, ty, tz, timeout)?;
            select_target(c, tank_id, tx, ty, tz, timeout)?;
        }
        if last_front_bs_cast.elapsed() < Duration::from_secs(12) {
            std::thread::sleep(Duration::from_secs(12) - last_front_bs_cast.elapsed());
        }
        let (cap_dmgs, cap_misses, cap_rejects, _) =
            collect_hits_until(&mut tank, &mut attackers, 30, usize::MAX, 4, 4)?;
        if tank.packets_from(tank_p2_seq).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == tank_id
        }) {
            return Err("tank_died_during_phase_2_backstab_cap".to_string());
        }

        tank.logout_graceful(Duration::from_secs(1));
        for mut c in attackers {
            c.logout_graceful(Duration::from_secs(1));
        }
        Ok(BlowLiveStats {
            shielded: shielded_dmgs,
            unshielded: unshielded_dmgs,
            front_bs_hits: front_bs_dmgs.len(),
            front_bs_misses,
            cap_hits: cap_dmgs.len(),
            cap_misses,
            cap_rejects,
        })
    })();
    let mut live_summary = String::new();
    match live_res {
        Ok(stats) => {
            let sh = &stats.shielded;
            let un = &stats.unshielded;
            if sh.len() < 10 || un.len() < 8 {
                gaps.push(format!(
                    "live_blow_shield_insufficient_hits(shielded_n={} want>=10, unshielded_n={} want>=8)",
                    sh.len(),
                    un.len()
                ));
            } else {
                let sh_avg = sh.iter().map(|&d| d as f64).sum::<f64>() / sh.len() as f64;
                let un_avg = un.iter().map(|&d| d as f64).sum::<f64>() / un.len() as f64;
                let sh_max = *sh.iter().max().unwrap_or(&0);
                let mut un_sorted = un.clone();
                un_sorted.sort_unstable();
                let un_med = un_sorted[un_sorted.len() / 2] as f64;
                live_summary = format!(
                    "shielded_max={sh_max}/avg={sh_avg:.1}(n={}) vs unshielded_med={un_med:.0}/avg={un_avg:.1}(n={}), front_bs={}/{}, bs_rear_cap100={}/{}, rejects={}",
                    sh.len(),
                    un.len(),
                    stats.front_bs_hits,
                    stats.front_bs_hits + stats.front_bs_misses,
                    stats.cap_hits,
                    stats.cap_hits + stats.cap_misses,
                    stats.cap_rejects
                );
                if (sh_max as f64) > un_med * 0.80 || sh_avg >= un_avg * 0.60 {
                    gaps.push(format!(
                        "live_blow_3x_shield_missed_block(sh_max={sh_max}, un_med={un_med:.1}, sh_avg={sh_avg:.1}, un_avg={un_avg:.1}, sh={sh:?}, un={un:?})"
                    ));
                }
            }
            let front_bs_total = stats.front_bs_hits + stats.front_bs_misses;
            if front_bs_total < 8 || stats.front_bs_hits > 3 {
                gaps.push(format!(
                    "live_backstab_front_3pct_cap_failed(hits={}, misses={}, total={front_bs_total})",
                    stats.front_bs_hits, stats.front_bs_misses
                ));
            }
            let cap_total = stats.cap_hits + stats.cap_misses;
            if cap_total < 34 || stats.cap_hits < 34 || stats.cap_misses != 0 {
                gaps.push(format!(
                    "live_backstab_rear_100_cap_failed(hits={}, misses={}, rejects={}, total={cap_total})",
                    stats.cap_hits, stats.cap_misses, stats.cap_rejects
                ));
            }
        }
        Err(e) => gaps.push(format!("live_blow_shield_err: {e}")),
    }

    if !gaps.is_empty() {
        return Err(fail_ev(
            "Fatal Blow / Backstab caps or shield-3x / DEX-crit parity gap",
            gaps.join("; "),
        ));
    }
    Ok(format!("blow/backstab caps, live 3x shield block + 100% Backstab rear cap ({live_summary}), and DEX crit wiring verified"))
}

fn check_new_1_5_resurrect_confirm_dlg(
    game_port: u16,
    db_path: &Path,
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // Protocol decoder + offer guard double-lock: canonical 9-byte DlgAnswer (0xc5, dd).
    let cur_offer = PendingResurrectOffer {
        requester_id: 77,
        restore_pct: 60.0,
        expires_at_ms: 10_000,
    };
    if should_replace_resurrect_offer(Some(&cur_offer), 50.0, 5_000)
        || !should_replace_resurrect_offer(Some(&cur_offer), 70.0, 5_000)
    {
        gaps.push("should_replace_resurrect_offer_guard_invalid".to_string());
    }
    let mut dlg_pkt = [0u8; 9];
    dlg_pkt[0] = 0xc5;
    dlg_pkt[1..5].copy_from_slice(&1510i32.to_le_bytes());
    dlg_pkt[5..9].copy_from_slice(&1i32.to_le_bytes());
    let decoded = l2_c4_protocol::game_requests::decode_game_request(&dlg_pkt);
    if matches!(decoded, Err(l2_c4_protocol::game_requests::RequestDecodeError::UnknownOpcode(0xc5)))
        || decoded.is_err()
    {
        gaps.push(format!("decode_game_request(0xc5)_failed: {decoded:?}"));
    }

    // Live TCP: fresh Lv10 victim + two strong Bishops (16, Lv74) & weak Cleric (15, Lv20)
    // test ConfirmDlg (0xed), better-offer guard, decline (0xc5 answer=0), and accept (0xc5 answer=1) + SQLite EXP restore.
    let _ = c1;
    let (mut victim, _) = login_or_create_char(game_port, "headless_res_v", "HeadlessResV", 0, timeout)
        .map_err(fail_msg)?;
    let (mut strong, _) = login_or_create_char(game_port, "headless_5", "HeadlessChar5", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut strong2, _) = login_or_create_char(game_port, "headless_5b", "HeadlessResB", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut weak, _) = login_or_create_char(game_port, "headless_5w", "HeadlessResW", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let live_res: Result<(), String> = (|| {
        admin_set_level(&mut strong, 20, timeout)?;
        admin_change_class(&mut strong, CLERIC_CLASS_ID, timeout)?;
        admin_set_level(&mut strong, 74, timeout)?;
        admin_change_class(&mut strong, 16, timeout)?;
        admin_set_level(&mut strong2, 20, timeout)?;
        admin_change_class(&mut strong2, CLERIC_CLASS_ID, timeout)?;
        admin_set_level(&mut strong2, 74, timeout)?;
        admin_change_class(&mut strong2, 16, timeout)?;
        admin_set_level(&mut weak, 20, timeout)?;
        admin_change_class(&mut weak, CLERIC_CLASS_ID, timeout)?;
        admin_set_level(&mut victim, 10, timeout)?;
        admin_teleport_and_appear(&mut victim, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let victim_id = victim.actor_id().ok_or("missing victim actor_id")?;
        let mob = wait_for_mob(&mut victim, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 2500.0, timeout)?;
        admin_teleport_and_appear(&mut victim, mob.x + 30, mob.y, mob.z, timeout)?;
        admin_teleport_and_appear(&mut strong, mob.x + 70, mob.y, mob.z, timeout)?;
        admin_teleport_and_appear(&mut strong2, mob.x + 70, mob.y + 30, mob.z, timeout)?;
        admin_teleport_and_appear(&mut weak, mob.x - 40, mob.y, mob.z, timeout)?;
        let seq_die = victim.next_seq();
        select_target(&mut victim, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
        victim.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
        let _ = stop_auto_attack(&mut victim, (mob.x + 30, mob.y, mob.z));
        victim.wait_packet(seq_die, Duration::from_secs(25), |p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == victim_id
        })
        .map_err(|_| "setup_gora_werewolf_did_not_kill_lv10_victim_within_25s".to_string())?;
        victim.pump(Duration::from_millis(250));
        let (exp_dead, pending_dead, lost_exp, _) = read_char_exp_and_pending_res_ro(db_path, "HeadlessResV")?;

        // 1. Strong Bishop casts Resurrection (1016, hitTime=6s) -> MUST send ConfirmDlg (0xed), NOT instant Revive (0x07).
        select_target(&mut strong, victim_id, mob.x + 30, mob.y, mob.z, timeout)?;
        let seq_s1 = victim.next_seq();
        strong.skill_use(1016, false, false)?;
        let strong_dlg = victim
            .wait_packet(seq_s1, Duration::from_secs(9), |p| p.opcode == Some(0xed))
            .ok()
            .and_then(|p| decode_confirm_dlg(&p.body).ok());
        let instant_revive = victim.packets_from(seq_s1).any(|p| p.opcode == Some(0x07));
        let Some(dlg1) = strong_dlg else {
            gaps.push(format!("resurrect_1016_missing_ConfirmDlg_0xed(instant_revive={instant_revive})"));
            let _ = victim.restart_point(0);
            return Ok(());
        };
        if instant_revive {
            gaps.push("resurrect_1016_revived_immediately_without_player_confirmation".to_string());
        }

        // 2. Better-offer guard: weaker Cleric (Lv20 1016) casts on victim while strong offer pending -> MUST emit 0x48+0x76 and MUST NOT emit 0xed!
        select_target(&mut weak, victim_id, mob.x + 30, mob.y, mob.z, timeout)?;
        let seq_wk = victim.next_seq();
        let seq_wk_c = weak.next_seq();
        weak.skill_use(1016, false, false)?;
        weak.wait_packet(seq_wk_c, Duration::from_secs(6), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1016)
        })
        .map_err(|e| format!("weak cleric 1016 did not emit 0x48: {e}"))?;
        weak.wait_packet(seq_wk_c, Duration::from_secs(8), |p| p.opcode == Some(0x76))
            .map_err(|e| format!("weak cleric 1016 did not emit 0x76: {e}"))?;
        victim.pump(Duration::from_millis(900));
        if victim.packets_from(seq_wk).any(|p| p.opcode == Some(0xed)) {
            gaps.push("weaker_resurrect_offer_overwrote_stronger_pending_ConfirmDlg".to_string());
        }

        // 3. Decline control: DlgAnswer(answer=0) MUST leave player dead (no 0x07).
        let seq_dec = victim.next_seq();
        victim.confirm_dlg_answer(dlg1.message_id, 0, dlg1.requester_id.unwrap_or(0))?;
        victim.pump(Duration::from_millis(500));
        if victim.packets_from(seq_dec).any(|p| p.opcode == Some(0x07)) {
            gaps.push("declining_ConfirmDlg_wrongly_revived_player".to_string());
        }

        // 4. Accept control: 2nd strong Bishop casts 1016 (avoids 120s reuse), accept via DlgAnswer(answer=1) -> Revive (0x07) + SQLite EXP restore.
        select_target(&mut strong2, victim_id, mob.x + 30, mob.y, mob.z, timeout)?;
        let seq_s2 = victim.next_seq();
        strong2.skill_use(1016, false, false)?;
        let dlg2_pkt = victim
            .wait_packet(seq_s2, Duration::from_secs(9), |p| p.opcode == Some(0xed))
            .map_err(|e| format!("recast 1016 missing 0xed: {e}"))?;
        let dlg2 = decode_confirm_dlg(&dlg2_pkt.body).map_err(|e| format!("decode 0xed #2: {e}"))?;
        let seq_acc = victim.next_seq();
        victim.confirm_dlg_answer(dlg2.message_id, 1, dlg2.requester_id.unwrap_or(0))?;
        victim.wait_packet(seq_acc, timeout, |p| p.opcode == Some(0x07))
            .map_err(|e| format!("accepting ConfirmDlg (0xc5) did not emit Revive (0x07): {e}"))?;
        victim.pump(Duration::from_millis(300));
        let (exp_after, pending_after, _, reason_after) = read_char_exp_and_pending_res_ro(db_path, "HeadlessResV")?;
        if pending_dead == 0 || lost_exp <= 0 {
            gaps.push(format!("death_did_not_record_pending_exp_loss(pending={pending_dead},lost={lost_exp})"));
        }
        if pending_after != 0 || reason_after != "resurrection" {
            gaps.push(format!("resurrection_did_not_consume_death_entitlement(pending={pending_after},reason={reason_after})"));
        }
        let restored = exp_after - exp_dead;
        let expected_pct = calc_resurrect_restore_pct(70.0, 20);
        let expected_restore = (lost_exp as f64 * expected_pct / 100.0).round() as i64;
        if restored <= 0 || (restored - expected_restore).abs() > 2 {
            gaps.push(format!(
                "accepted_resurrect_exp_mismatch(dead={exp_dead},after={exp_after},restored={restored},expected={expected_restore},pct={expected_pct:.2}%,lost={lost_exp})"
            ));
        }
        Ok(())
    })();
    victim.logout_graceful(Duration::from_secs(2));
    strong.logout_graceful(Duration::from_secs(2));
    strong2.logout_graceful(Duration::from_secs(2));
    weak.logout_graceful(Duration::from_secs(2));
    if let Err(e) = live_res {
        gaps.push(format!("live_resurrect_confirm_err: {e}"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "Resurrection ConfirmDlg (0xed) / offer guard / DlgAnswer (0xc5) gap",
            gaps.join("; "),
        ));
    }
    Ok("Resurrection ConfirmDlg (0xed), better-offer guard, decline, accept (0xc5), and DB EXP restore verified live".to_string())
}

fn check_new_1_6_active_skill_stats_and_flags(
    game_port: u16,
    _c1: &mut C4WireClient,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let ids = load_all_skill_ids(data_dir).map_err(fail_msg)?;
    let required = [
        (113, "Long Shot"),
        (1262, "Transfer Pain"),
        (316, "Aegis"),
        (318, "Aegis Stance"),
        (317, "Focus Attack"),
        (330, "Skill Mastery"),
        (334, "Focus Skill Mastery"),
        (358, "Bluff"),
        (353, "Shield Slam"),
        (347, "Earthquake"),
        (356, "Focus Chance"),
        (355, "Focus Death"),
        (341, "Touch of Life"),
        (1288, "Aura Symphony"),
        (1289, "Inferno"),
    ];
    let mut gaps: Vec<String> = required
        .iter()
        .filter(|(id, _)| !ids.contains(id))
        .map(|(id, name)| format!("missing_catalog:{name}({id})"))
        .collect();

    // 1. Typed core stat & flag behavioral assertions (zero Debug-string checks!).
    let base_bow = PlayerGearInputs {
        level: 52,
        is_spellcaster: false,
        base_str: 40,
        base_dex: 30,
        base_con: 43,
        base_int: 21,
        base_wit: 11,
        base_men: 25,
        tmpl_p_atk: 4.0,
        tmpl_m_atk: 6.0,
        tmpl_p_def: 80.0,
        tmpl_m_def: 41.0,
        tmpl_crit: 40.0,
        tmpl_atk_spd: 300.0,
        tmpl_walk_spd: 80,
        tmpl_run_spd: 115,
        tmpl_swim_spd: 50,
        weapon_equipped: true,
        weapon_kind: WeaponKind::Bow,
        weapon_p_atk: 16.0,
        weapon_p_atk_rnd: 5.0,
        weapon_m_atk: 6.0,
        weapon_atk_spd: 293.0,
        weapon_crit: 120.0,
        weapon_accur: -3.75,
        weapon_attack_range: 500.0,
        weapon_reuse_delay: 1500.0,
        head_p_def: None,
        chest_p_def: None,
        pants_p_def: None,
        full_armor_p_def: None,
        hands_p_def: None,
        feet_p_def: None,
        underwear_p_def: None,
        cloak_p_def: None,
        shield_p_def: 100.0,
        shield_rate: 20.0,
        neck_m_def: None,
        ear_r_m_def: None,
        ear_l_m_def: None,
        ring_r_m_def: None,
        ring_l_m_def: None,
        armor_evasion: 0.0,
    };
    let mut mods = l2_hot_combat_core::effects::EffectStatModifiers::default();
    let plain = compute_player_combat_stats_with_effects(&base_bow, &mods);
    mods.apply_stat("pAtkRangeAdd", 400.0);
    mods.apply_stat("transDam", 50.0);
    mods.apply_stat("shieldDefAngle", 360.0);
    mods.apply_stat("hitMainTarget", 1.0);
    mods.apply_stat("skillMastery", 2.0);
    mods.apply_stat("skillMasteryMul", 2.0);
    mods.apply_stat("debuffVuln", 0.7);
    mods.apply_stat("cancelVuln", 0.4);
    let boosted = compute_player_combat_stats_with_effects(&base_bow, &mods);
    if (plain.attack_range - 500.0).abs() > 1e-6 || (boosted.attack_range - 900.0).abs() > 1e-6 {
        gaps.push(format!("pAtkRangeAdd_bow_mismatch:{}=>{}", plain.attack_range, boosted.attack_range));
    }
    if plain.trans_dam_pct != 0.0 || (boosted.trans_dam_pct - 50.0).abs() > 1e-6 {
        gaps.push(format!("transDam_mismatch:{}=>{}", plain.trans_dam_pct, boosted.trans_dam_pct));
    }
    if is_facing(0.0, 0.0, 0, -100.0, 0.0, plain.shield_def_angle)
        || !is_facing(0.0, 0.0, 0, -100.0, 0.0, boosted.shield_def_angle)
    {
        gaps.push(format!("shieldDefAngle_facing_mismatch:{}=>{}", plain.shield_def_angle, boosted.shield_def_angle));
    }
    if plain.hit_main_target || !boosted.hit_main_target {
        gaps.push(format!("hitMainTarget_mismatch:{}=>{}", plain.hit_main_target, boosted.hit_main_target));
    }
    if plain.skill_mastery != 0.0 || (boosted.skill_mastery - 2.0).abs() > 1e-6 {
        gaps.push(format!("skillMastery_mismatch:{}=>{}", plain.skill_mastery, boosted.skill_mastery));
    }
    if (plain.skill_mastery_mul - 1.0).abs() > 1e-6 || (boosted.skill_mastery_mul - 2.0).abs() > 1e-6 {
        gaps.push(format!("skillMasteryMul_mismatch:{}=>{}", plain.skill_mastery_mul, boosted.skill_mastery_mul));
    }
    if (plain.debuff_vuln_mul - 1.0).abs() > 1e-6 || (boosted.debuff_vuln_mul - 0.7).abs() > 1e-6 {
        gaps.push(format!("debuffVuln_mismatch:{}=>{}", plain.debuff_vuln_mul, boosted.debuff_vuln_mul));
    }
    if (plain.cancel_vuln_mul - 1.0).abs() > 1e-6 || (boosted.cancel_vuln_mul - 0.4).abs() > 1e-6 {
        gaps.push(format!("cancelVuln_mismatch:{}=>{}", plain.cancel_vuln_mul, boosted.cancel_vuln_mul));
    }
    // Verify elemental seed gating & consumption core helpers (positive + negative + expiry controls).
    let mut seeds = vec![("fire".to_string(), 10_000u64)];
    if elemental_seeds_satisfied(&seeds, 5_000, &[("various", 2)]) {
        gaps.push("elemental_seeds_various_2_accepted_single_fire".to_string());
    }
    if elemental_seeds_satisfied(&seeds, 10_000, &[("fire", 1)]) {
        gaps.push("elemental_seeds_expired_seed_accepted".to_string());
    }
    seeds.push(("water".to_string(), 10_000u64));
    if !elemental_seeds_satisfied(&seeds, 5_000, &[("various", 2)]) {
        gaps.push("elemental_seeds_various_2_rejected_fire_plus_water".to_string());
    }
    consume_elemental_seeds(&mut seeds, 5_000, &[("various", 2)]);
    if !seeds.is_empty() {
        gaps.push(format!("consume_elemental_seeds_left_stale:{seeds:?}"));
    }
    // Verify all 15 skill rule definitions carry their audited flags/stats.
    let sem_358 = resolve_rule(358, 1, "Bluff", 0.0, 9000.0, false, 40.0);
    let sem_353 = resolve_rule(353, 1, "Shield Slam", 0.0, 120000.0, false, 40.0);
    let sem_347 = resolve_rule(347, 1, "Earthquake", 4040.0, 0.0, false, 0.0);
    let sem_356 = resolve_rule(356, 1, "Focus Chance", 0.0, 120000.0, false, 0.0);
    let sem_355 = resolve_rule(355, 1, "Focus Death", 0.0, 120000.0, false, 0.0);
    let sem_341 = resolve_rule(341, 1, "Touch of Life", 50.0, 120000.0, false, 40.0);
    if !sem_358.turn_back || !sem_358.remove_target || sem_358.skill_type != "aggroReduceChar" {
        gaps.push("rule_358_bluff_missing_turn_back_remove_target_or_aggroReduceChar".to_string());
    }
    if !sem_353.remove_target {
        gaps.push("rule_353_shield_slam_missing_remove_target".to_string());
    }
    if !sem_347.remove_target || !sem_347.over_hit {
        gaps.push("rule_347_earthquake_missing_remove_target_or_over_hit".to_string());
    }
    if sem_356.situational_stats.len() < 4 || sem_355.situational_stats.len() < 2 {
        gaps.push("rule_355_356_missing_situational_stats".to_string());
    }
    if sem_341.hot.is_none() || sem_341.skill_type != "healPercent" {
        gaps.push("rule_341_touch_of_life_missing_hot_or_healPercent".to_string());
    }

    // Helper: check skills list contains all expected skill IDs.
    let assert_knows = |c: &mut C4WireClient, label: &str, expected: &[i32], gaps: &mut Vec<String>| {
        let seq = c.next_seq();
        if c.send_raw(&[0x3f]).is_err() {
            gaps.push(format!("{label}_send_skills_list_failed"));
            return;
        }
        match c.wait_packet(seq, timeout, |p| p.opcode == Some(0x58)).ok().and_then(|p| decode_skills_list(&p.body).ok()) {
            Some(sl) => {
                for &sid in expected {
                    if !sl.skills.iter().any(|s| s.id == sid) {
                        gaps.push(format!("{label}_missing_skill_{sid}"));
                    }
                }
            }
            None => gaps.push(format!("{label}_failed_decode_0x58")),
        }
    };

    // 2a. LIVE TCP — Long Shot (113) negative control on isolated Lv1 Fighter (headless_9b walks closer at 680u).
    match login_or_create_char(game_port, "headless_9b", "HeadlessChar9b", 0, timeout) {
        Ok((mut c9b, _)) => {
            if admin_give_adena(&mut c9b, "HeadlessChar9b", 500_000, timeout).is_ok()
                && let (Some(c9b_id), Ok(bows), Ok(arrs)) = (
                    c9b.actor_id(),
                    admin_shop_buy(&mut c9b, "weapon-none", SHORT_BOW_ID, 1, timeout),
                    admin_shop_buy(&mut c9b, "supply-arrows", WOODEN_ARROW_ID, 10, timeout),
                )
            {
                if let (Some(bow), Some(arr)) = (
                    bows.into_iter().find(|i| i.item_id == SHORT_BOW_ID),
                    arrs.into_iter().find(|i| i.item_id == WOODEN_ARROW_ID),
                ) {
                    let _ = c9b.use_item(bow.object_id);
                    let _ = c9b.use_item(arr.object_id);
                    c9b.pump(Duration::from_millis(200));
                    if admin_teleport_and_appear(&mut c9b, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).is_ok()
                        && let Ok(mob_neg) = wait_for_mob(&mut c9b, YOUNG_KELTIR_ID, false, &std::collections::HashSet::new(), 2500.0, timeout)
                    {
                        let stand_x = mob_neg.x + 680;
                        if admin_teleport_and_appear(&mut c9b, stand_x, mob_neg.y, mob_neg.z, timeout).is_err() {
                            gaps.push("live_fighter_long_shot_neg_teleport_failed".to_string());
                        } else if select_target(&mut c9b, mob_neg.object_id, mob_neg.x, mob_neg.y, mob_neg.z, timeout).is_err() {
                            gaps.push("live_fighter_long_shot_neg_select_failed".to_string());
                        } else {
                            let seq_neg = c9b.next_seq();
                            let _ = c9b.attack(mob_neg.object_id, mob_neg.x, mob_neg.y, mob_neg.z, false);
                            c9b.pump(Duration::from_millis(900));
                            let neg_moved = c9b.packets_from(seq_neg).any(|p| {
                                matches!(p.opcode, Some(0x01 | 0x60))
                                    && p.body.len() >= 5
                                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c9b_id
                            });
                            let neg_fired = c9b.packets_from(seq_neg).any(|p| {
                                p.opcode == Some(0x05)
                                    && p.body.len() >= 9
                                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c9b_id
                                    && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == mob_neg.object_id
                            });
                            if !neg_moved || neg_fired {
                                gaps.push(format!("live_fighter_without_long_shot_unexpected_680u_result:moved={neg_moved},fired={neg_fired}"));
                            }
                        }
                    } else {
                        gaps.push("live_fighter_long_shot_neg_mob_not_found".to_string());
                    }
                } else {
                    gaps.push("live_fighter_missing_bow_or_arrows".to_string());
                }
            } else {
                gaps.push("live_fighter_shop_or_actor_id_failed".to_string());
            }
            c9b.logout_graceful(Duration::from_secs(2));
        }
        Err(e) => gaps.push(format!("login_headless_9b_failed: {e}")),
    }

    // 2b. LIVE TCP — Long Shot (113) positive control on isolated Hawkeye Lv52 (headless_9 fires from 680u without walking).
    match login_or_create_char(game_port, "headless_9", "HeadlessChar9", 0, timeout) {
        Ok((mut c9, _)) => {
            let hk_setup = admin_set_level(&mut c9, 20, timeout)
                .map(|_| ())
                .and_then(|()| admin_change_class(&mut c9, ROGUE_CLASS_ID, timeout))
                .and_then(|()| admin_set_level(&mut c9, 52, timeout).map(|_| ()))
                .and_then(|()| admin_change_class(&mut c9, HAWKEYE_CLASS_ID, timeout))
                .and_then(|()| admin_give_adena(&mut c9, "HeadlessChar9", 500_000, timeout));
            if let Err(ref e) = hk_setup {
                gaps.push(format!("live_hawkeye_setup_failed:{e}"));
            } else {
                assert_knows(&mut c9, "hawkeye_9", &[113], &mut gaps);
                if let (Some(c9_id), Ok(bows), Ok(arrs)) = (
                    c9.actor_id(),
                    admin_shop_buy(&mut c9, "weapon-none", SHORT_BOW_ID, 1, timeout),
                    admin_shop_buy(&mut c9, "supply-arrows", WOODEN_ARROW_ID, 10, timeout),
                ) {
                    if let (Some(bow), Some(arr)) = (
                        bows.into_iter().find(|i| i.item_id == SHORT_BOW_ID),
                        arrs.into_iter().find(|i| i.item_id == WOODEN_ARROW_ID),
                    ) {
                        let _ = c9.use_item(bow.object_id);
                        let _ = c9.use_item(arr.object_id);
                        c9.pump(Duration::from_millis(200));
                        if admin_teleport_and_appear(&mut c9, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).is_ok()
                            && let Ok(mob) = wait_for_mob(&mut c9, YOUNG_KELTIR_ID, false, &std::collections::HashSet::new(), 2500.0, timeout)
                        {
                            let stand_x = mob.x + 680;
                            match admin_teleport_and_appear(&mut c9, stand_x, mob.y, mob.z, timeout) {
                                Ok(seq_tp) => {
                                    if select_target(&mut c9, mob.object_id, mob.x, mob.y, mob.z, timeout).is_ok() {
                                        let seq_atk = c9.next_seq();
                                        let _ = c9.attack(mob.object_id, mob.x, mob.y, mob.z, false);
                                        c9.pump(Duration::from_millis(1200));
                                        let fired_shot = c9.packets_from(seq_atk).any(|p| {
                                            p.opcode == Some(0x05)
                                                && p.body.len() >= 9
                                                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c9_id
                                                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == mob.object_id
                                        });
                                        let moved_closer = c9.packets_from(seq_atk).any(|p| {
                                            matches!(p.opcode, Some(0x01 | 0x60))
                                                && p.body.len() >= 5
                                                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c9_id
                                        }) || latest_user_info_for(&mut c9, c9_id, seq_tp)
                                            .is_some_and(|ui| dist_2d(ui.x, ui.y, mob.x, mob.y) < 580.0);
                                        if moved_closer {
                                            gaps.push("live_hawkeye_long_shot_113_walked_closer_than_600u_from_680u".to_string());
                                        }
                                        if !fired_shot {
                                            gaps.push("live_hawkeye_long_shot_113_did_not_fire_attack_0x05_from_680u".to_string());
                                        }
                                    } else {
                                        gaps.push("live_hawkeye_long_shot_select_failed".to_string());
                                    }
                                }
                                Err(e) => gaps.push(format!("live_hawkeye_long_shot_teleport_failed:{e}")),
                            }
                        } else {
                            gaps.push("live_hawkeye_long_shot_mob_not_found".to_string());
                        }
                    } else {
                        gaps.push("live_hawkeye_missing_bow_or_arrows".to_string());
                    }
                } else {
                    gaps.push("live_hawkeye_shop_or_actor_id_failed".to_string());
                }
            }
            c9.logout_graceful(Duration::from_secs(2));
        }
        Err(e) => gaps.push(format!("login_headless_9_failed: {e}")),
    }

    // 3. LIVE TCP — Sorcerer (12, headless_6) + Spellsinger (27, headless_7) for Aura Symphony (1288) & Inferno (1289):
    //    Negative controls without seeds -> rejected; positive control with Fire (1285) + Water (1286) -> 1288 casts!
    //    And Fire (1285) + Fire (1285) -> 1289 casts!
    match (
        login_or_create_char(game_port, "headless_6", "HeadlessChar6", HUMAN_MYSTIC_CLASS_ID, timeout),
        login_or_create_char(game_port, "headless_7", "HeadlessChar7", 25, timeout),
    ) {
        (Ok((mut c6, _)), Ok((mut c7, _))) => {
            let ok6 = admin_set_level(&mut c6, 20, timeout).is_ok()
                && admin_change_class(&mut c6, WIZARD_CLASS_ID, timeout).is_ok()
                && admin_set_level(&mut c6, 74, timeout).is_ok()
                && admin_change_class(&mut c6, SORCERER_CLASS_ID, timeout).is_ok()
                && admin_teleport_and_appear(&mut c6, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).is_ok();
            let ok7 = admin_set_level(&mut c7, 20, timeout).is_ok()
                && admin_change_class(&mut c7, 26, timeout).is_ok()
                && admin_set_level(&mut c7, 74, timeout).is_ok()
                && admin_change_class(&mut c7, 27, timeout).is_ok()
                && admin_teleport_and_appear(&mut c7, YOUNG_KELTIR_SPOT.0 + 40, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).is_ok();
            if ok6 && ok7 {
                assert_knows(&mut c6, "sorcerer_12", &[1285, 1288, 1289], &mut gaps);
                assert_knows(&mut c7, "spellsinger_27", &[1286, 1288], &mut gaps);
                if let (Some(c6_id), Ok(mob)) = (
                    c6.actor_id(),
                    wait_for_mob(&mut c6, YOUNG_KELTIR_ID, false, &std::collections::HashSet::new(), 2500.0, timeout),
                ) {
                    c6.pump(Duration::from_millis(250));
                    c7.pump(Duration::from_millis(250));
                    if select_target(&mut c6, mob.object_id, mob.x, mob.y, mob.z, timeout).is_ok() {
                        // Negative control 1 & 2: 1288 and 1289 rejected without seeds.
                        for sid in [1288, 1289] {
                            let seq_neg = c6.next_seq();
                            let _ = c6.skill_use(sid, false, false);
                            c6.pump(Duration::from_millis(400));
                            let cast_without_seeds = c6
                                .packets_from(seq_neg)
                                .filter(|p| p.opcode == Some(0x48))
                                .filter_map(|p| decode_magic_skill_use(&p.body).ok())
                                .any(|m| m.skill_id == sid);
                            if cast_without_seeds {
                                gaps.push(format!("live_sorcerer_{sid}_cast_allowed_without_elemental_seeds"));
                            }
                        }
                        // Positive control: c6 casts Seed of Fire (1285) on self AND c7 casts Seed of Water (1286) on c6 simultaneously.
                        let sel6 = select_target(&mut c6, c6_id, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout);
                        let sel7 = select_target(&mut c7, c6_id, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout);
                        if sel6.is_err() || sel7.is_err() {
                            gaps.push(format!("elemental_seeds_select_c6_failed:c6={},c7={}", sel6.is_ok(), sel7.is_ok()));
                        } else {
                            let seq_s6 = c6.next_seq();
                            let _ = c6.skill_use(1285, false, false);
                            let _ = c7.skill_use(1286, false, false);
                            let got_fire = wait_for_effect(&mut c6, seq_s6, 1285, Duration::from_secs(8)).is_ok();
                            let got_water = wait_for_effect(&mut c6, seq_s6, 1286, Duration::from_secs(8)).is_ok();
                            let _ = c7.pump(Duration::from_millis(100));
                            if !got_fire || !got_water {
                                gaps.push(format!("elemental_seeds_did_not_both_land:fire={got_fire},water={got_water}"));
                            } else if select_target(&mut c6, mob.object_id, mob.x, mob.y, mob.z, timeout).is_err() {
                                gaps.push("sorcerer_12_reselect_mob_failed_for_1288".to_string());
                            } else {
                                // Ensure target mob selected and cast Aura Symphony (1288) inside the 5s refreshed seed window!
                                // Seed consumption runs on cast start (0x48), so 0x7f clearing 1285/1286 must arrive well before 5s expiry.
                                let seq_pos = c6.next_seq();
                                let t_cast = std::time::Instant::now();
                                let _ = c6.skill_use(1288, false, false);
                                let cast_1288 = c6
                                    .wait_packet(seq_pos, Duration::from_secs(3), |p| {
                                        p.opcode == Some(0x48)
                                            && decode_magic_skill_use(&p.body)
                                                .is_ok_and(|m| m.skill_id == 1288)
                                    })
                                    .is_ok();
                                if !cast_1288 {
                                    gaps.push("live_aura_symphony_1288_failed_even_with_fire_plus_water_seeds".to_string());
                                } else {
                                    let cleared_seeds = c6
                                        .wait_packet(seq_pos, Duration::from_secs(2), |p| {
                                            p.opcode == Some(0x7f)
                                                && decode_abnormal_status_entries(&p.body).is_ok_and(|entries| {
                                                    !entries.iter().any(|e| e.0 == 1285 || e.0 == 1286)
                                                })
                                        })
                                        .is_ok();
                                    let elapsed_clear = t_cast.elapsed();
                                    if !cleared_seeds || elapsed_clear >= Duration::from_millis(3000) {
                                        gaps.push(format!(
                                            "live_aura_symphony_1288_seed_icons_not_consumed_on_cast_start:cleared={cleared_seeds},elapsed_ms={}",
                                            elapsed_clear.as_millis()
                                        ));
                                    }
                                    let launched_1288 = c6
                                        .wait_packet(seq_pos, Duration::from_secs(8), |p| {
                                            p.opcode == Some(0x76)
                                                && p.body.len() >= 13
                                                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == c6_id
                                                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 1288
                                        })
                                        .is_ok();
                                    if !launched_1288 {
                                        gaps.push("live_aura_symphony_1288_did_not_launch_0x76".to_string());
                                    }
                                }
                            }
                        }
                    } else {
                        gaps.push("sorcerer_12_select_target_failed".to_string());
                    }
                } else {
                    gaps.push("sorcerer_12_missing_mob_or_id".to_string());
                }
            } else {
                gaps.push("sorcerer_12_or_spellsinger_27_setup_failed".to_string());
            }
            c6.logout_graceful(Duration::from_secs(2));
            c7.logout_graceful(Duration::from_secs(2));
        }
        _ => gaps.push("login_headless_6_7_failed".to_string()),
    }

    // 4. LIVE TCP — Two Sorcerers (headless_8 + headless_13) instill 2x Seed of Fire (1285) -> Inferno (1289) casts!
    match (
        login_or_create_char(game_port, "headless_8", "HeadlessChar8", HUMAN_MYSTIC_CLASS_ID, timeout),
        login_or_create_char(game_port, "headless_13", "HeadlessChar13", HUMAN_MYSTIC_CLASS_ID, timeout),
    ) {
        (Ok((mut c8, _)), Ok((mut c13, _))) => {
            let ok8 = admin_set_level(&mut c8, 20, timeout).is_ok()
                && admin_change_class(&mut c8, WIZARD_CLASS_ID, timeout).is_ok()
                && admin_set_level(&mut c8, 74, timeout).is_ok()
                && admin_change_class(&mut c8, SORCERER_CLASS_ID, timeout).is_ok()
                && admin_teleport_and_appear(&mut c8, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).is_ok();
            let ok13 = admin_set_level(&mut c13, 20, timeout).is_ok()
                && admin_change_class(&mut c13, WIZARD_CLASS_ID, timeout).is_ok()
                && admin_set_level(&mut c13, 74, timeout).is_ok()
                && admin_change_class(&mut c13, SORCERER_CLASS_ID, timeout).is_ok()
                && admin_teleport_and_appear(&mut c13, YOUNG_KELTIR_SPOT.0 + 40, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).is_ok();
            if ok8 && ok13
                && let (Some(c8_id), Some(c13_id)) = (c8.actor_id(), c13.actor_id())
            {
                c8.pump(Duration::from_millis(250));
                c13.pump(Duration::from_millis(250));
                let sel8 = select_target(&mut c8, c8_id, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout);
                let sel13 = select_target(&mut c13, c8_id, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout);
                let mob_inf = wait_for_mob(&mut c8, YOUNG_KELTIR_ID, false, &std::collections::HashSet::new(), 2500.0, timeout);
                if sel8.is_err() || sel13.is_err() {
                    gaps.push(format!("inferno_1289_select_c8_failed:c8={},c13={}", sel8.is_ok(), sel13.is_ok()));
                } else if let Err(mob_err) = mob_inf {
                    gaps.push(format!("inferno_1289_mob_not_found:{mob_err}"));
                } else if let Ok(mob) = mob_inf {
                    // Cast both Seed of Fire (1285, hitTime=4000ms, SeedDurationMs=5000ms) simultaneously
                    // so the first seed cannot expire while the second cast winds up.
                    let seq_s8 = c8.next_seq();
                    let seq_s13 = c13.next_seq();
                    let _ = c8.skill_use(1285, false, false);
                    let _ = c13.skill_use(1285, false, false);
                    let launched_s8 = c8
                        .wait_packet(seq_s8, Duration::from_secs(8), |p| {
                            p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, c8_id, 1285)
                        })
                        .is_ok();
                    let launched_s13 = c13
                        .wait_packet(seq_s13, Duration::from_secs(8), |p| {
                            p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, c13_id, 1285)
                        })
                        .is_ok();
                    let got_fire_fx = wait_for_effect(&mut c8, seq_s8, 1285, Duration::from_secs(4)).is_ok();
                    if !launched_s8 || !launched_s13 || !got_fire_fx {
                        gaps.push(format!(
                            "inferno_1289_two_fire_seeds_incomplete:s8={launched_s8},s13={launched_s13},fx={got_fire_fx}"
                        ));
                    } else if let Err(sel_err) = select_target(&mut c8, mob.object_id, mob.x, mob.y, mob.z, timeout) {
                        gaps.push(format!("inferno_1289_select_mob_failed:id={}: {sel_err}", mob.object_id));
                    } else {
                        let seq_inf = c8.next_seq();
                        let t_inf = std::time::Instant::now();
                        let _ = c8.skill_use(1289, false, false);
                        let cast_1289 = c8
                            .wait_packet(seq_inf, Duration::from_secs(3), |p| {
                                p.opcode == Some(0x48)
                                    && decode_magic_skill_use(&p.body)
                                        .is_ok_and(|m| m.skill_id == 1289)
                            })
                            .is_ok();
                        if !cast_1289 {
                            let msgs: Vec<i32> = c8
                                .packets_from(seq_inf)
                                .filter(|p| p.opcode == Some(0x64))
                                .filter_map(|p| decode_system_message(&p.body).ok().map(|m| m.message_id))
                                .collect();
                            let abn = latest_abnormal_entries(&c8, 0);
                            gaps.push(format!(
                                "live_inferno_1289_failed_even_with_two_fire_seeds(msgs={msgs:?},abn={abn:?})"
                            ));
                        } else {
                            let cleared_inf = c8
                                .wait_packet(seq_inf, Duration::from_secs(2), |p| {
                                    p.opcode == Some(0x7f)
                                        && decode_abnormal_status_entries(&p.body).is_ok_and(|entries| {
                                            !entries.iter().any(|e| e.0 == 1285)
                                        })
                                })
                                .is_ok();
                            if !cleared_inf || t_inf.elapsed() >= Duration::from_millis(3000) {
                                gaps.push(format!(
                                    "live_inferno_1289_fire_seeds_not_consumed_on_cast_start:cleared={cleared_inf},elapsed_ms={}",
                                    t_inf.elapsed().as_millis()
                                ));
                            }
                        }
                    }
                }
            } else {
                gaps.push("inferno_1289_two_sorcerer_setup_failed".to_string());
            }
            c8.logout_graceful(Duration::from_secs(2));
            c13.logout_graceful(Duration::from_secs(2));
        }
        _ => gaps.push("login_headless_8_13_failed".to_string()),
    }

    // 5. LIVE TCP — Dreadnought (89): Focus Attack (317), Skill Mastery (330), Earthquake (347).
    match login_or_create_char(game_port, "headless_10", "HeadlessChar10", 0, timeout) {
        Ok((mut c10, _)) => {
            if admin_set_level(&mut c10, 20, timeout).is_ok()
                && admin_change_class(&mut c10, WARRIOR_CLASS_ID, timeout).is_ok()
                && admin_set_level(&mut c10, 40, timeout).is_ok()
                && admin_change_class(&mut c10, 3, timeout).is_ok()
                && admin_set_level(&mut c10, 78, timeout).is_ok()
                && admin_change_class(&mut c10, 89, timeout).is_ok()
                && admin_give_adena(&mut c10, "HeadlessChar10", 500_000, timeout).is_ok()
            {
                assert_knows(&mut c10, "dreadnought_89", &[317, 330, 347], &mut gaps);
                if let Ok(wpns) = admin_shop_buy(&mut c10, "weapon-none", 15, 1, timeout)
                    && let Some(spear) = wpns.into_iter().find(|i| i.item_id == 15)
                {
                    let _ = c10.use_item(spear.object_id);
                    c10.pump(Duration::from_millis(200));
                    let seq_tog = c10.next_seq();
                    let _ = c10.skill_use(317, false, false);
                    if wait_for_effect(&mut c10, seq_tog, 317, timeout).is_err() {
                        gaps.push("live_focus_attack_317_toggle_did_not_activate".to_string());
                    }
                    let c10_id = c10.actor_id();
                    let s10 = (OPEN_SPOT.0 + 1200, OPEN_SPOT.1, OPEN_SPOT.2);
                    if let (Some(c10_id), Ok((mut e1, _)), Ok((mut e2, _)), Ok((mut ally, _))) = (
                        c10_id,
                        login_or_create_char(game_port, "headless_a1", "HeadlessA1", 0, timeout),
                        login_or_create_char(game_port, "headless_a2", "HeadlessA2", 0, timeout),
                        login_or_create_char(game_port, "headless_al1", "HeadlessAl1", 0, timeout),
                    ) {
                        let e1_id = e1.actor_id().unwrap_or(0);
                        let e2_id = e2.actor_id().unwrap_or(0);
                        let _ = admin_set_level(&mut e1, 65, timeout);
                        let _ = admin_set_level(&mut e2, 65, timeout);
                        let _ = admin_set_level(&mut ally, 65, timeout);
                        let _ = admin_teleport_and_appear(&mut c10, s10.0, s10.1, s10.2, timeout);
                        let _ = set_actor_heading(&mut c10, s10, 0, timeout);
                        let _ = admin_teleport_and_appear(&mut e1, s10.0 + 30, s10.1, s10.2, timeout);
                        let _ = admin_teleport_and_appear(&mut e2, s10.0 + 30, s10.1 + 12, s10.2, timeout);
                        let _ = admin_teleport_and_appear(&mut ally, s10.0 + 30, s10.1 - 12, s10.2, timeout);
                        let party_ok = ensure_party(&mut c10, &mut ally, "HeadlessAl1", timeout).is_ok();
                        // Flag e2 by having e2 poke c10 once so e2 is a valid hostile PvP cleave target (white bystanders are protected).
                        let _ = select_target(&mut e2, c10_id, s10.0, s10.1, s10.2, timeout);
                        let _ = collect_melee_attacks(&mut e2, e2_id, c10_id, s10, true, 1, None, Duration::from_secs(4));
                        // Negative control: 317 OFF -> polearm cleaves hostile e2 and skips party ally.
                        let _ = c10.skill_use(317, false, false);
                        c10.pump(Duration::from_millis(200));
                        let ally_id = ally.actor_id().unwrap_or(0);
                        let _ = select_target(&mut c10, e1_id, s10.0 + 30, s10.1, s10.2, timeout);
                        let cleave_hits = collect_melee_attacks(
                            &mut c10, c10_id, e1_id, (s10.0 + 30, s10.1, s10.2), true, 1, None, Duration::from_secs(4),
                        );
                        let saw_e2 = cleave_hits.iter().any(|a| a.hits().iter().any(|(tid, _, _)| *tid == e2_id));
                        let saw_ally = cleave_hits.iter().any(|a| a.hits().iter().any(|(tid, _, _)| *tid == ally_id));
                        if !saw_e2 {
                            gaps.push(format!("live_focus_attack_317_off_did_not_cleave_hostile_e2:{cleave_hits:?}"));
                        }
                        if saw_ally {
                            gaps.push(format!("live_focus_attack_317_off_cleaved_party_ally:{cleave_hits:?}"));
                        }
                        // Positive control: 317 ON -> polearm hits ONLY main target e1.
                        let seq_317_on = c10.next_seq();
                        let _ = c10.skill_use(317, false, false);
                        if wait_for_effect(&mut c10, seq_317_on, 317, timeout).is_err() {
                            gaps.push("live_focus_attack_317_re_enable_failed".to_string());
                        } else {
                            let focus_hits = collect_melee_attacks(
                                &mut c10, c10_id, e1_id, (s10.0 + 30, s10.1, s10.2), true, 1, None, Duration::from_secs(4),
                            );
                            if focus_hits.is_empty() || focus_hits.iter().any(|a| a.hits().len() != 1) {
                                gaps.push(format!("live_focus_attack_317_on_hit_multiple_targets:{focus_hits:?}"));
                            }
                        }
                        // Earthquake (347): party ally takes 0 damage; enemy e1 takes damage and loses target lock (0x2a).
                        let sel_e1 = select_target(&mut e1, c10_id, s10.0, s10.1, s10.2, timeout).is_ok();
                        let sel_al = select_target(&mut ally, c10_id, s10.0, s10.1, s10.2, timeout).is_ok();
                        let e1_hp_before = latest_actor_hp(&e1, e1_id, 0).unwrap_or(0);
                        let ally_hp_before = latest_actor_hp(&ally, ally_id, 0).unwrap_or(0);
                        if !party_ok || !sel_e1 || !sel_al {
                            gaps.push(format!("earthquake_347_setup_failed:party={party_ok},e1={sel_e1},ally={sel_al}"));
                        } else {
                            let seq_eq = c10.next_seq();
                            let seq_e1 = e1.next_seq();
                            let seq_al = ally.next_seq();
                            let _ = select_target(&mut c10, e1_id, s10.0 + 30, s10.1, s10.2, timeout);
                            let _ = c10.skill_use(347, true, false);
                            let cast_347 = c10.wait_packet(seq_eq, timeout, |p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 347)).is_ok();
                            e1.pump(Duration::from_millis(2600));
                            ally.pump(Duration::from_millis(2600));
                            let e1_lost_tgt = e1.packets_from(seq_e1).any(|p| decode_target_unselected_id(&p.body) == Some(e1_id));
                            let e1_hp_after = latest_actor_hp(&e1, e1_id, seq_e1).unwrap_or(e1_hp_before);
                            let ally_hp_after = latest_actor_hp(&ally, ally_id, seq_al).unwrap_or(ally_hp_before);
                            if !cast_347 || e1_hp_after >= e1_hp_before || (e1_hp_after > 0 && !e1_lost_tgt) {
                                gaps.push(format!("live_earthquake_347_enemy_failed:cast={cast_347},deselect={e1_lost_tgt},hp={e1_hp_before}->{e1_hp_after}"));
                            }
                            if ally_hp_after < ally_hp_before {
                                gaps.push(format!("live_earthquake_347_hit_party_ally:hp={ally_hp_before}->{ally_hp_after}"));
                            }
                        }
                        e1.logout_graceful(Duration::from_secs(2));
                        e2.logout_graceful(Duration::from_secs(2));
                        ally.logout_graceful(Duration::from_secs(2));
                    } else {
                        gaps.push("dreadnought_89_helper_login_failed".to_string());
                    }
                } else {
                    gaps.push("dreadnought_buy_short_spear_15_failed".to_string());
                }
            } else {
                gaps.push("dreadnought_89_setup_failed".to_string());
            }
            c10.logout_graceful(Duration::from_secs(2));
        }
        Err(e) => gaps.push(format!("login_headless_10_failed: {e}")),
    }

    // 6. LIVE TCP — Phoenix Knight (90): Aegis Stance (318), Shield Slam (353), Touch of Life (341).
    match login_or_create_char(game_port, "headless_11", "HeadlessChar11", 0, timeout) {
        Ok((mut c11, _)) => {
            if admin_set_level(&mut c11, 20, timeout).is_ok()
                && admin_change_class(&mut c11, KNIGHT_CLASS_ID, timeout).is_ok()
                && admin_set_level(&mut c11, 46, timeout).is_ok()
                && admin_change_class(&mut c11, 5, timeout).is_ok()
                && admin_set_level(&mut c11, 78, timeout).is_ok()
                && admin_change_class(&mut c11, 90, timeout).is_ok()
                && admin_give_adena(&mut c11, "HeadlessChar11", 500_000, timeout).is_ok()
                && let Some(c11_id) = c11.actor_id()
            {
                assert_knows(&mut c11, "phoenix_knight_90", &[318, 353, 341], &mut gaps);
                if let Ok(armors) = admin_shop_buy(&mut c11, "armor-none", 18, 1, timeout)
                    && let Some(shield) = armors.into_iter().find(|i| i.item_id == 18)
                {
                    let _ = c11.use_item(shield.object_id);
                    c11.pump(Duration::from_millis(200));
                    let s11 = (OPEN_SPOT.0 + 1800, OPEN_SPOT.1, OPEN_SPOT.2);
                    let _ = admin_teleport_and_appear(&mut c11, s11.0, s11.1, s11.2, timeout);
                    let _ = set_actor_heading(&mut c11, s11, 0, timeout);
                    if let (Ok((mut atk, _)), Ok((mut low_t, _))) = (
                        login_or_create_char(game_port, "headless_pk_a", "HeadlessPkAt", 0, timeout),
                        login_or_create_char(game_port, "headless_ss_t", "HeadlessSsT", 0, timeout),
                    ) {
                        let atk_id = atk.actor_id().unwrap_or(0);
                        let low_id = low_t.actor_id().unwrap_or(0);
                        let _ = admin_set_level(&mut atk, 60, timeout);
                        let _ = admin_give_adena(&mut atk, "HeadlessPkAt", 500_000, timeout);
                        if let Ok(ws) = admin_shop_buy(&mut atk, "weapon-none", 10, 1, timeout)
                            && let Some(d) = ws.iter().find(|i| i.item_id == 10)
                        {
                            let _ = atk.use_item(d.object_id);
                        }
                        let _ = admin_teleport_and_appear(&mut atk, s11.0 - 25, s11.1, s11.2, timeout);
                        let _ = select_target(&mut atk, c11_id, s11.0, s11.1, s11.2, timeout);
                        // Negative control: Aegis Stance (318) OFF -> attacker behind sees 0 blocks.
                        let off_hits = collect_melee_attacks(&mut atk, atk_id, c11_id, s11, true, 12, None, Duration::from_secs(12));
                        let off_landed: Vec<_> = off_hits.iter().filter(|h| (h.flags & 0x80) == 0).collect();
                        if off_landed.is_empty() || off_landed.iter().any(|h| (h.flags & l2_hot_combat_core::HITFLAG_SHLD) != 0) {
                            gaps.push(format!("live_aegis_stance_318_off_blocked_from_behind:landed={}", off_landed.len()));
                        }
                        // Positive control: Aegis Stance (318) ON -> attacker behind triggers HITFLAG_SHLD (0x40).
                        let seq_318 = c11.next_seq();
                        let _ = c11.skill_use(318, false, false);
                        if wait_for_effect(&mut c11, seq_318, 318, timeout).is_err() {
                            gaps.push("live_aegis_stance_318_toggle_did_not_activate".to_string());
                        } else {
                            let on_hits = collect_melee_attacks(
                                &mut atk, atk_id, c11_id, s11, true, 40,
                                Some(l2_hot_combat_core::HITFLAG_SHLD), Duration::from_secs(28),
                            );
                            if !on_hits.iter().any(|h| (h.flags & l2_hot_combat_core::HITFLAG_SHLD) != 0) {
                                gaps.push(format!("live_aegis_stance_318_on_never_blocked_from_behind:swings={}", on_hits.len()));
                            }
                        }
                        // Touch of Life (341): damage c11 below 55% maxHP (keeping HP > 1621 cost), cast 341 -> jump + HoT.
                        let ui11 = latest_user_info_for(&c11, c11_id, 0);
                        let max_hp11 = ui11.as_ref().and_then(|u| u32::try_from(u.max_hp).ok()).unwrap_or(0);
                        let seq_dmg = c11.next_seq();
                        let _ = admin_set_level(&mut atk, 78, timeout);
                        if let Ok(ws2) = admin_shop_buy(&mut atk, "weapon-none", 2, 1, timeout)
                            && let Some(sw) = ws2.iter().find(|i| i.item_id == 2)
                        {
                            let _ = atk.use_item(sw.object_id);
                        }
                        let _ = atk.attack(c11_id, s11.0, s11.1, s11.2, true);
                        let dmg_target = (max_hp11 * 55) / 100;
                        let start_dmg = Instant::now();
                        while start_dmg.elapsed() < Duration::from_secs(18) {
                            c11.pump(Duration::from_millis(200));
                            if let Some(hp) = latest_actor_hp(&c11, c11_id, seq_dmg) {
                                if hp <= dmg_target {
                                    break;
                                }
                            }
                        }
                        let _ = stop_auto_attack(&mut atk, s11);
                        let hp_before_341 = latest_actor_hp(&c11, c11_id, 0).unwrap_or(max_hp11);
                        if select_target(&mut c11, c11_id, s11.0, s11.1, s11.2, timeout).is_ok() {
                            let seq_341 = c11.next_seq();
                            let _ = c11.skill_use(341, false, false);
                            if wait_for_effect(&mut c11, seq_341, 341, timeout).is_err() {
                                gaps.push("live_touch_of_life_341_buff_did_not_activate".to_string());
                            } else {
                                c11.pump(Duration::from_millis(400));
                                let hp_after_cast = latest_actor_hp(&c11, c11_id, seq_341).unwrap_or(hp_before_341);
                                let heal_gain = hp_after_cast.saturating_sub(hp_before_341);
                                if heal_gain < (max_hp11 * 30) / 100 && hp_after_cast < (max_hp11 * 90) / 100 {
                                    gaps.push(format!("live_touch_of_life_341_heal_percent_too_low:{hp_before_341}->{hp_after_cast}/{max_hp11}"));
                                }
                                if hp_after_cast < max_hp11 {
                                    c11.pump(Duration::from_millis(3400));
                                    let hp_after_hot = latest_actor_hp(&c11, c11_id, seq_341).unwrap_or(hp_after_cast);
                                    if hp_after_hot <= hp_after_cast {
                                        gaps.push(format!("live_touch_of_life_341_hot_did_not_tick:{hp_after_cast}->{hp_after_hot}"));
                                    }
                                }
                            }
                        } else {
                            gaps.push("phoenix_knight_90_select_self_failed_for_341".to_string());
                        }
                        // Shield Slam (353) removeTarget against Lv1 target (retry with fresh Phoenix Knight if 40% land-rate resists).
                        let _ = admin_teleport_and_appear(&mut low_t, s11.0 + 25, s11.1, s11.2, timeout);
                        let _ = select_target(&mut low_t, c11_id, s11.0, s11.1, s11.2, timeout);
                        let _ = select_target(&mut c11, low_id, s11.0 + 25, s11.1, s11.2, timeout);
                        let seq_lt = low_t.next_seq();
                        let seq_353 = c11.next_seq();
                        let _ = c11.skill_use(353, true, false);
                        let mut cast_353 = c11.wait_packet(seq_353, timeout, |p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 353)).is_ok();
                        let mut got_desel = low_t.wait_packet(seq_lt, Duration::from_secs(4), |p| decode_target_unselected_id(&p.body) == Some(low_id)).is_ok();
                        for r in 0..8 {
                            if cast_353 && got_desel {
                                break;
                            }
                            let acc = format!("headless_p9{r}");
                            let cname = format!("HeadlessP9r{r}");
                            if let Ok((mut pk_r, _)) = login_or_create_char(game_port, &acc, &cname, 0, timeout) {
                                let pk_rid = pk_r.actor_id().unwrap_or(0);
                                let _ = admin_set_level(&mut pk_r, 20, timeout);
                                let _ = admin_change_class(&mut pk_r, KNIGHT_CLASS_ID, timeout);
                                let _ = admin_set_level(&mut pk_r, 46, timeout);
                                let _ = admin_change_class(&mut pk_r, 5, timeout);
                                let _ = admin_set_level(&mut pk_r, 78, timeout);
                                let _ = admin_change_class(&mut pk_r, 90, timeout);
                                let _ = admin_give_adena(&mut pk_r, &cname, 500_000, timeout);
                                if let Ok(shs) = admin_shop_buy(&mut pk_r, "armor-none", 18, 1, timeout)
                                    && let Some(sh) = shs.iter().find(|i| i.item_id == 18)
                                {
                                    let _ = pk_r.use_item(sh.object_id);
                                    pk_r.pump(Duration::from_millis(120));
                                    let _ = admin_teleport_and_appear(&mut pk_r, s11.0, s11.1, s11.2, timeout);
                                    let _ = select_target(&mut low_t, pk_rid, s11.0, s11.1, s11.2, timeout);
                                    let _ = select_target(&mut pk_r, low_id, s11.0 + 25, s11.1, s11.2, timeout);
                                    let sq_l = low_t.next_seq();
                                    let sq_p = pk_r.next_seq();
                                    let _ = pk_r.skill_use(353, true, false);
                                    cast_353 = pk_r.wait_packet(sq_p, timeout, |p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 353)).is_ok();
                                    got_desel = low_t.wait_packet(sq_l, Duration::from_secs(4), |p| decode_target_unselected_id(&p.body) == Some(low_id)).is_ok();
                                }
                                pk_r.logout_graceful(Duration::from_secs(1));
                            }
                        }
                        if !cast_353 || !got_desel {
                            gaps.push(format!("live_shield_slam_353_failed:cast={cast_353},deselect={got_desel}"));
                        }
                        atk.logout_graceful(Duration::from_secs(2));
                        low_t.logout_graceful(Duration::from_secs(2));
                    } else {
                        gaps.push("phoenix_knight_90_helper_login_failed".to_string());
                    }
                } else {
                    gaps.push("phoenix_knight_buy_shield_18_failed".to_string());
                }
            } else {
                gaps.push("phoenix_knight_90_setup_failed".to_string());
            }
            c11.logout_graceful(Duration::from_secs(2));
        }
        Err(e) => gaps.push(format!("login_headless_11_failed: {e}")),
    }

    // 7. LIVE TCP — Wind Rider (101): Focus Skill Mastery (334), Focus Death (355), Focus Chance (356), Bluff (358),
    //    plus Temple Knight (20) Aegis (316) and Warlock (14) Transfer Pain (1262).
    match login_or_create_char(game_port, "headless_12", "HeadlessChar12", 18, timeout) {
        Ok((mut c12, _)) => {
            if admin_set_level(&mut c12, 20, timeout).is_ok()
                && admin_change_class(&mut c12, 22, timeout).is_ok()
                && admin_set_level(&mut c12, 40, timeout).is_ok()
                && admin_change_class(&mut c12, 23, timeout).is_ok()
                && admin_set_level(&mut c12, 78, timeout).is_ok()
                && admin_change_class(&mut c12, 101, timeout).is_ok()
                && admin_give_adena(&mut c12, "HeadlessChar12", 500_000, timeout).is_ok()
            {
                assert_knows(&mut c12, "wind_rider_101", &[330, 334, 355, 356, 358], &mut gaps);
                if let Ok(wpns) = admin_shop_buy(&mut c12, "weapon-none", 10, 1, timeout)
                    && let Some(dagger) = wpns.into_iter().find(|i| i.item_id == 10)
                {
                    let _ = c12.use_item(dagger.object_id);
                    c12.pump(Duration::from_millis(200));
                    for sid in [334, 355, 356] {
                        let seq_s = c12.next_seq();
                        let _ = c12.skill_use(sid, false, false);
                        if wait_for_effect(&mut c12, seq_s, sid, timeout).is_err() {
                            gaps.push(format!("live_wind_rider_skill_{sid}_did_not_activate"));
                        }
                    }
                    let entries = latest_abnormal_entries(&c12, 0);
                    if entries.iter().any(|e| e.0 == 355) || !entries.iter().any(|e| e.0 == 356) {
                        gaps.push(format!("live_focus_chance_356_did_not_replace_355:{entries:?}"));
                    }
                    let s12 = (OPEN_SPOT.0 + 2400, OPEN_SPOT.1, OPEN_SPOT.2);
                    if let (Some(c12_id), Ok((mut bt, _))) = (
                        c12.actor_id(),
                        login_or_create_char(game_port, "headless_bl_t", "HeadlessBlT", 0, timeout),
                    ) {
                        let bt_id = bt.actor_id().unwrap_or(0);
                        // Bluff (358) against Lv1 target facing caster (+X head=0 toward c12 at s12.0+25):
                        // must emit TargetUnselected(0x2a) + BeginRotation(0x62) + StopRotation(0x63) turning back away (heading ~32768).
                        let _ = admin_teleport_and_appear(&mut bt, s12.0, s12.1, s12.2, timeout);
                        let _ = set_actor_heading(&mut bt, s12, 0, timeout);
                        let _ = admin_teleport_and_appear(&mut c12, s12.0 + 25, s12.1, s12.2, timeout);
                        let _ = select_target(&mut bt, c12_id, s12.0 + 25, s12.1, s12.2, timeout);
                        let _ = select_target(&mut c12, bt_id, s12.0, s12.1, s12.2, timeout);
                        let seq_bt = bt.next_seq();
                        let seq_358 = c12.next_seq();
                        let _ = c12.skill_use(358, true, false);
                        let mut cast_358 = c12.wait_packet(seq_358, timeout, |p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 358)).is_ok();
                        c12.pump(Duration::from_millis(1600));
                        bt.pump(Duration::from_millis(1600));
                        let mut resisted_358 = has_sysmsg_from(&c12, seq_358, l2_hot_combat_core::effects::SYSMSG_RESISTED_SKILL);
                        let mut desel_bt = bt.packets_from(seq_bt).any(|p| decode_target_unselected_id(&p.body) == Some(bt_id));
                        let mut beg_rot = bt.packets_from(seq_bt).find_map(|p| decode_rotation_heading(&p.body, 0x62).filter(|r| r.0 == bt_id));
                        let mut stop_rot = bt.packets_from(seq_bt).find_map(|p| decode_rotation_heading(&p.body, 0x63).filter(|r| r.0 == bt_id));
                        let mut turned_away = stop_rot.is_some_and(|(_, h, spd)| spd == 65535 && (h - 32_768).abs() <= 4_000);
                        let mut unresisted_broken = cast_358 && !resisted_358 && !(desel_bt && beg_rot.is_some() && turned_away);
                        // Bluff (358) is CON-saved shock at 40% base (27% vs Human Fighter CON=43);
                        // retry only on confirmed SysMsg 139 resist (0.73^25 < 0.04%), fail immediately if unresisted.
                        for r in 0..24 {
                            if (cast_358 && desel_bt && beg_rot.is_some() && turned_away) || unresisted_broken {
                                break;
                            }
                            let acc = format!("headless_b3{r}");
                            let cname = format!("HeadlessB3r{r}");
                            if let Ok((mut wr_r, _)) = login_or_create_char(game_port, &acc, &cname, 18, timeout) {
                                let wr_rid = wr_r.actor_id().unwrap_or(0);
                                let _ = admin_set_level(&mut wr_r, 20, timeout);
                                let _ = admin_change_class(&mut wr_r, 22, timeout);
                                let _ = admin_set_level(&mut wr_r, 40, timeout);
                                let _ = admin_change_class(&mut wr_r, 23, timeout);
                                let _ = admin_set_level(&mut wr_r, 78, timeout);
                                let _ = admin_change_class(&mut wr_r, 101, timeout);
                                let _ = admin_give_adena(&mut wr_r, &cname, 500_000, timeout);
                                if let Ok(ws) = admin_shop_buy(&mut wr_r, "weapon-none", 10, 1, timeout)
                                    && let Some(dg) = ws.iter().find(|i| i.item_id == 10)
                                {
                                    let _ = wr_r.use_item(dg.object_id);
                                    wr_r.pump(Duration::from_millis(120));
                                    let _ = set_actor_heading(&mut bt, s12, 0, timeout);
                                    let _ = admin_teleport_and_appear(&mut wr_r, s12.0 + 25, s12.1, s12.2, timeout);
                                    let _ = select_target(&mut bt, wr_rid, s12.0 + 25, s12.1, s12.2, timeout);
                                    let _ = select_target(&mut wr_r, bt_id, s12.0, s12.1, s12.2, timeout);
                                    let sq_b = bt.next_seq();
                                    let sq_w = wr_r.next_seq();
                                    let _ = wr_r.skill_use(358, true, false);
                                    cast_358 = wr_r.wait_packet(sq_w, timeout, |p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 358)).is_ok();
                                    wr_r.pump(Duration::from_millis(1600));
                                    bt.pump(Duration::from_millis(1600));
                                    resisted_358 = has_sysmsg_from(&wr_r, sq_w, l2_hot_combat_core::effects::SYSMSG_RESISTED_SKILL);
                                    desel_bt = bt.packets_from(sq_b).any(|p| decode_target_unselected_id(&p.body) == Some(bt_id));
                                    beg_rot = bt.packets_from(sq_b).find_map(|p| decode_rotation_heading(&p.body, 0x62).filter(|r| r.0 == bt_id));
                                    stop_rot = bt.packets_from(sq_b).find_map(|p| decode_rotation_heading(&p.body, 0x63).filter(|r| r.0 == bt_id));
                                    turned_away = stop_rot.is_some_and(|(_, h, spd)| spd == 65535 && (h - 32_768).abs() <= 4_000);
                                    unresisted_broken = cast_358 && !resisted_358 && !(desel_bt && beg_rot.is_some() && turned_away);
                                }
                                wr_r.logout_graceful(Duration::from_secs(1));
                            }
                        }
                        if !cast_358 || !desel_bt || beg_rot.is_none() || !turned_away {
                            gaps.push(format!("live_bluff_358_failed:cast={cast_358},resisted={resisted_358},desel={desel_bt},beg={beg_rot:?},stop={stop_rot:?}"));
                        }
                        // Focus Death (355) live positional crit damage: behind (1.9x) >> front (0.7x).
                        let _ = admin_set_level(&mut bt, 78, timeout);
                        let _ = admin_teleport_and_appear(&mut bt, s12.0, s12.1, s12.2, timeout);
                        let _ = set_actor_heading(&mut bt, s12, 0, timeout);
                        if let Ok((mut wr2, _)) = login_or_create_char(game_port, "headless_wr2", "HeadlessWr2", 18, timeout) {
                            let _ = admin_set_level(&mut wr2, 20, timeout);
                            let _ = admin_change_class(&mut wr2, 22, timeout);
                            let _ = admin_set_level(&mut wr2, 40, timeout);
                            let _ = admin_change_class(&mut wr2, 23, timeout);
                            let _ = admin_set_level(&mut wr2, 78, timeout);
                            let _ = admin_change_class(&mut wr2, 101, timeout);
                            let _ = admin_give_adena(&mut wr2, "HeadlessWr2", 500_000, timeout);
                            if let (Some(wr2_id), Ok(w2)) = (wr2.actor_id(), admin_shop_buy(&mut wr2, "weapon-none", 10, 1, timeout))
                                && let Some(dg) = w2.iter().find(|i| i.item_id == 10)
                            {
                                let _ = wr2.use_item(dg.object_id);
                                wr2.pump(Duration::from_millis(120));
                                let seq_fd = wr2.next_seq();
                                let _ = wr2.skill_use(355, false, false);
                                if wait_for_effect(&mut wr2, seq_fd, 355, timeout).is_err() {
                                    gaps.push("live_focus_death_355_wr2_activate_failed".to_string());
                                } else {
                                    let _ = admin_teleport_and_appear(&mut wr2, s12.0 - 25, s12.1, s12.2, timeout);
                                    let _ = set_actor_heading(&mut bt, s12, 0, timeout);
                                    let _ = select_target(&mut wr2, bt_id, s12.0, s12.1, s12.2, timeout);
                                    let b_hits = collect_melee_attacks(&mut wr2, wr2_id, bt_id, s12, true, 70, Some(l2_hot_combat_core::HITFLAG_CRIT), Duration::from_secs(50));
                                    let behind_crit = b_hits.iter().find(|h| (h.flags & l2_hot_combat_core::HITFLAG_CRIT) != 0).map(|h| h.damage);
                                    let _ = admin_set_level(&mut bt, 78, timeout);
                                    let _ = admin_teleport_and_appear(&mut wr2, s12.0 + 25, s12.1, s12.2, timeout);
                                    let _ = set_actor_heading(&mut bt, s12, 0, timeout);
                                    let _ = select_target(&mut wr2, bt_id, s12.0, s12.1, s12.2, timeout);
                                    let f_hits = collect_melee_attacks(&mut wr2, wr2_id, bt_id, s12, true, 100, Some(l2_hot_combat_core::HITFLAG_CRIT), Duration::from_secs(75));
                                    let front_crit = f_hits.iter().find(|h| (h.flags & l2_hot_combat_core::HITFLAG_CRIT) != 0).map(|h| h.damage);
                                    match (behind_crit, front_crit) {
                                        (Some(bc), Some(fc)) if f64::from(bc) > f64::from(fc) * 1.5 => {}
                                        _ => gaps.push(format!("live_focus_death_355_crit_ratio_failed:behind={behind_crit:?}({}),front={front_crit:?}({})", b_hits.len(), f_hits.len())),
                                    }
                                }
                            }
                            wr2.logout_graceful(Duration::from_secs(2));
                        }
                        bt.logout_graceful(Duration::from_secs(2));
                    } else {
                        gaps.push("wind_rider_101_bluff_helper_login_failed".to_string());
                    }
                } else {
                    gaps.push("wind_rider_buy_dagger_10_failed".to_string());
                }
            } else {
                gaps.push("wind_rider_101_setup_failed".to_string());
            }
            c12.logout_graceful(Duration::from_secs(2));
        }
        Err(e) => gaps.push(format!("login_headless_12_failed: {e}")),
    }

    // Temple Knight (20) Aegis (316) live 360-degree shield block from behind.
    match (
        login_or_create_char(game_port, "headless_14", "HeadlessChar14", 18, timeout),
        login_or_create_char(game_port, "headless_a14", "HeadlessA14", 0, timeout),
    ) {
        (Ok((mut c14, _)), Ok((mut a14, _))) => {
            let s14 = (OPEN_SPOT.0 + 3000, OPEN_SPOT.1, OPEN_SPOT.2);
            if admin_set_level(&mut c14, 20, timeout).is_ok()
                && admin_change_class(&mut c14, 19, timeout).is_ok()
                && admin_set_level(&mut c14, 60, timeout).is_ok()
                && admin_change_class(&mut c14, 20, timeout).is_ok()
                && admin_give_adena(&mut c14, "HeadlessChar14", 500_000, timeout).is_ok()
                && admin_set_level(&mut a14, 40, timeout).is_ok()
                && admin_give_adena(&mut a14, "HeadlessA14", 500_000, timeout).is_ok()
                && let (Some(c14_id), Some(a14_id), Ok(shs), Ok(dgs)) = (
                    c14.actor_id(),
                    a14.actor_id(),
                    admin_shop_buy(&mut c14, "armor-none", 18, 1, timeout),
                    admin_shop_buy(&mut a14, "weapon-none", 10, 1, timeout),
                )
                && let (Some(sh), Some(dg)) = (
                    shs.iter().find(|i| i.item_id == 18),
                    dgs.iter().find(|i| i.item_id == 10),
                )
            {
                assert_knows(&mut c14, "temple_knight_20", &[316], &mut gaps);
                let _ = c14.use_item(sh.object_id);
                let _ = a14.use_item(dg.object_id);
                c14.pump(Duration::from_millis(150));
                let _ = admin_teleport_and_appear(&mut c14, s14.0, s14.1, s14.2, timeout);
                let _ = set_actor_heading(&mut c14, s14, 0, timeout);
                let _ = admin_teleport_and_appear(&mut a14, s14.0 - 25, s14.1, s14.2, timeout);
                let _ = select_target(&mut a14, c14_id, s14.0, s14.1, s14.2, timeout);
                let aegis_hits = collect_melee_attacks(
                    &mut a14, a14_id, c14_id, s14, true, 40,
                    Some(l2_hot_combat_core::HITFLAG_SHLD), Duration::from_secs(28),
                );
                if !aegis_hits.iter().any(|h| (h.flags & l2_hot_combat_core::HITFLAG_SHLD) != 0) {
                    gaps.push(format!("live_aegis_316_passive_never_blocked_from_behind:swings={}", aegis_hits.len()));
                }
            } else {
                gaps.push("temple_knight_20_setup_failed".to_string());
            }
            c14.logout_graceful(Duration::from_secs(2));
            a14.logout_graceful(Duration::from_secs(2));
        }
        _ => gaps.push("login_headless_14_failed".to_string()),
    }
    // Warlock (14) Transfer Pain (1262): OFF -> servitor HP unchanged; ON -> servitor HP drops.
    match (
        login_or_create_char(game_port, "headless_15", "HeadlessChar15", HUMAN_MYSTIC_CLASS_ID, timeout),
        login_or_create_char(game_port, "headless_a15", "HeadlessA15", 0, timeout),
    ) {
        (Ok((mut c15, _)), Ok((mut a15, _))) => {
            let s15 = (OPEN_SPOT.0 + 3600, OPEN_SPOT.1, OPEN_SPOT.2);
            if admin_set_level(&mut c15, 20, timeout).is_ok()
                && admin_change_class(&mut c15, WIZARD_CLASS_ID, timeout).is_ok()
                && admin_set_level(&mut c15, 40, timeout).is_ok()
                && admin_change_class(&mut c15, 14, timeout).is_ok()
                && admin_give_adena(&mut c15, "HeadlessChar15", 500_000, timeout).is_ok()
                && admin_set_level(&mut a15, 65, timeout).is_ok()
                && admin_give_adena(&mut a15, "HeadlessA15", 20_000_000, timeout).is_ok()
                && let (Some(c15_id), Ok(_crys), Ok(wpns)) = (
                    c15.actor_id(),
                    admin_shop_buy(&mut c15, "supply-crystals", 1459, 10, timeout),
                    admin_shop_buy(&mut a15, "weapon-b", 79, 1, timeout),
                )
                && let Some(sw) = wpns.iter().find(|i| i.item_id == 79)
            {
                assert_knows(&mut c15, "warlock_14", &[1262, 1276], &mut gaps);
                let _ = a15.use_item(sw.object_id);
                let _ = admin_teleport_and_appear(&mut c15, s15.0, s15.1, s15.2, timeout);
                let _ = admin_teleport_and_appear(&mut a15, s15.0 + 30, s15.1, s15.2, timeout);
                let seq_sum = c15.next_seq();
                let _ = c15.skill_use(1276, false, false);
                let kai_spawn = c15
                    .wait_packet(seq_sum, Duration::from_secs(36), |p| {
                        p.opcode == Some(0x16)
                            && crate::wire_client::decode_npc_info_header(&p.body)
                                .is_ok_and(|n| (12477..=12536).contains(&n.template_id))
                    })
                    .ok()
                    .and_then(|p| crate::wire_client::decode_npc_info_header(&p.body).ok());
                if let Some(kai) = kai_spawn {
                    let serv_id = kai.object_id;
                    let owner_hp0 = latest_actor_hp(&c15, c15_id, 0).unwrap_or(0);
                    // Negative control: 1262 OFF -> hit Warlock until HP strictly drops; servitor receives NO damaged PetInfo (0xb1).
                    if let Err(e) = select_target(&mut a15, c15_id, s15.0, s15.1, s15.2, timeout) {
                        gaps.push(format!("live_transfer_pain_1262_off_select_failed:{e}"));
                    }
                    let seq_off = c15.next_seq();
                    let seq_a15_off = a15.next_seq();
                    if let Err(e) = a15.attack(c15_id, s15.0, s15.1, s15.2, true) {
                        gaps.push(format!("live_transfer_pain_1262_off_attack_send_failed:{e}"));
                    }
                    let t_off = Instant::now();
                    while t_off.elapsed() < Duration::from_secs(18) {
                        c15.pump(Duration::from_millis(150));
                        a15.pump(Duration::from_millis(50));
                        if latest_actor_hp(&c15, c15_id, seq_off).is_some_and(|h| h < owner_hp0) {
                            break;
                        }
                    }
                    let _ = stop_auto_attack(&mut a15, s15);
                    let owner_hp_after_off = latest_actor_hp(&c15, c15_id, seq_off).unwrap_or(owner_hp0);
                    if owner_hp_after_off >= owner_hp0 {
                        let a_atks = a15.packets_from(seq_a15_off).filter(|p| p.opcode == Some(0x05)).count();
                        let a_msgs: Vec<i32> = a15.packets_from(seq_a15_off).filter(|p| p.opcode == Some(0x64)).filter_map(|p| crate::wire_client::decode_system_message(&p.body).ok().map(|m| m.message_id)).collect();
                        let c_hp_cp = latest_actor_hp_plus_cp(&c15, c15_id, 0);
                        gaps.push(format!(
                            "live_transfer_pain_1262_off_did_not_damage_owner:{owner_hp0}->{owner_hp_after_off}(atks={a_atks},msgs={a_msgs:?},hp_cp={c_hp_cp:?})"
                        ));
                    }
                    let damaged_off = c15
                        .packets_from(seq_off)
                        .filter(|p| p.opcode == Some(0xb1))
                        .filter_map(|p| crate::wire_client::decode_pet_info_summary(&p.body).ok())
                        .find(|pi| pi.object_id == serv_id && pi.hp < pi.max_hp);
                    if let Some(pi) = damaged_off {
                        gaps.push(format!("live_transfer_pain_1262_off_damaged_servitor:{}/{}", pi.hp, pi.max_hp));
                    }
                    // Positive control: 1262 ON -> re-position & re-select after stop_auto_attack, hit Warlock until HP drops;
                    // send_summon_status_to_owner emits 0xb1 with hp < max_hp.
                    if let Err(e) = admin_teleport_and_appear(&mut a15, s15.0 + 30, s15.1, s15.2, timeout) {
                        gaps.push(format!("live_transfer_pain_1262_on_tp_failed:{e}"));
                    }
                    let seq_tp = c15.next_seq();
                    let _ = c15.skill_use(1262, false, false);
                    let tp_lvl = c15
                        .wait_packet(seq_tp, timeout, |p| {
                            p.opcode == Some(0x7f)
                                && decode_abnormal_status_entries(&p.body)
                                    .is_ok_and(|es| es.iter().any(|&(sid, lvl, _)| sid == 1262 && lvl >= 1))
                        })
                        .ok()
                        .and_then(|p| decode_abnormal_status_entries(&p.body).ok())
                        .and_then(|es| es.into_iter().find(|&(sid, _, _)| sid == 1262).map(|(_, lvl, _)| lvl));
                    if let Some(tp_lvl) = tp_lvl {
                        let owner_total_before = latest_actor_hp_plus_cp(&c15, c15_id, 0).unwrap_or(owner_hp_after_off);
                        if let Err(e) = select_target(&mut a15, c15_id, s15.0, s15.1, s15.2, timeout) {
                            gaps.push(format!("live_transfer_pain_1262_on_select_failed:{e}"));
                        }
                        let seq_on = c15.next_seq();
                        if let Err(e) = a15.attack(c15_id, s15.0, s15.1, s15.2, true) {
                            gaps.push(format!("live_transfer_pain_1262_on_attack_send_failed:{e}"));
                        }
                        let t_on = Instant::now();
                        let mut transferred_pi = None;
                        while t_on.elapsed() < Duration::from_secs(18) {
                            c15.pump(Duration::from_millis(150));
                            a15.pump(Duration::from_millis(50));
                            if let Some(pi) = c15
                                .packets_from(seq_on)
                                .filter(|p| p.opcode == Some(0xb1))
                                .filter_map(|p| crate::wire_client::decode_pet_info_summary(&p.body).ok())
                                .find(|pi| pi.object_id == serv_id && pi.hp < pi.max_hp)
                            {
                                transferred_pi = Some(pi);
                                if latest_actor_hp_plus_cp(&c15, c15_id, seq_on).is_some_and(|h| h < owner_total_before) {
                                    break;
                                }
                            }
                        }
                        let _ = stop_auto_attack(&mut a15, s15);
                        if let Some(pi) = transferred_pi {
                            let owner_total_after = latest_actor_hp_plus_cp(&c15, c15_id, seq_on).unwrap_or(owner_total_before);
                            let owner_lost = owner_total_before.saturating_sub(owner_total_after);
                            let srv_lost = u32::try_from(pi.max_hp.saturating_sub(pi.hp).max(0)).unwrap_or(0);
                            let total_lost = owner_lost.saturating_add(srv_lost);
                            let expected = (f64::from(tp_lvl) * 0.10).clamp(0.10, 0.50);
                            let ratio = if total_lost > 0 { f64::from(srv_lost) / f64::from(total_lost) } else { 0.0 };
                            if owner_lost == 0 || srv_lost == 0 || (ratio - expected).abs() > 0.06 {
                                gaps.push(format!(
                                    "live_transfer_pain_1262_split_mismatch:lv={tp_lvl},owner_lost={owner_lost},srv_lost={srv_lost},ratio={ratio:.3},expected={expected:.2}"
                                ));
                            }
                        } else {
                            gaps.push(format!("live_transfer_pain_1262_on_did_not_transfer_damage(owner_hp={owner_total_before}->{:?})", latest_actor_hp_plus_cp(&c15, c15_id, seq_on)));
                        }
                    } else {
                        gaps.push("live_transfer_pain_1262_toggle_did_not_activate".to_string());
                    }
                } else {
                    let ops: Vec<String> = c15.packets_from(seq_sum).filter_map(|p| p.opcode.map(|o| format!("0x{o:02x}"))).collect();
                    let msgs: Vec<i32> = c15.packets_from(seq_sum).filter(|p| p.opcode == Some(0x64)).filter_map(|p| crate::wire_client::decode_system_message(&p.body).ok().map(|m| m.message_id)).collect();
                    gaps.push(format!("warlock_14_summon_kai_1276_did_not_emit_0x16(ops={ops:?},msgs={msgs:?})"));
                }
            } else {
                gaps.push("warlock_14_setup_failed".to_string());
            }
            c15.logout_graceful(Duration::from_secs(2));
            a15.logout_graceful(Duration::from_secs(2));
        }
        _ => gaps.push("login_headless_15_failed".to_string()),
    }

    // Run Skill Mastery, Touch of Life, and Focus Chance sequentially so ~52 and 54
    // concurrent clients do not contend on a single debug server instance.
    let sm_ev = verify_live_skill_mastery_330_334(game_port, timeout, &mut gaps);
    let tol_ev = verify_live_touch_of_life_341_vulns(game_port, timeout, &mut gaps);
    let fc_ev = verify_live_focus_chance_356_rates(game_port, timeout, &mut gaps);

    if !gaps.is_empty() {
        return Err(fail_ev(
            "active/passive skill runtime stats or elemental seed gate broken",
            gaps.join("; "),
        ));
    }
    Ok(format!(
        "All 15 audited skills verified live over TCP (113/1262/316/318/317/358/353/347/355/1288/1289 + {sm_ev}; {tol_ev}; {fc_ev})"
    ))
}

fn query_skill_cool_time(
    client: &mut C4WireClient,
    timeout: Duration,
) -> Result<Vec<(i32, i32, i32, i32)>, String> {
    let seq = client.next_seq();
    client.request_skill_cool_time()?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0xc1))
        .map_err(|e| format!("SkillCoolTime wait 0xc1: {e}"))?;
    decode_skill_cool_time(&pkt.body).map_err(|e| format!("decode SkillCoolTime: {e}"))
}

fn setup_class_char(
    game_port: u16,
    acc: &str,
    cname: &str,
    init_class: i32,
    steps: &[(i32, i32)],
    give_adena: i64,
    spot: (i32, i32, i32),
    full_buff: bool,
    timeout: Duration,
) -> Result<(C4WireClient, i32), String> {
    let (mut c, _) = login_or_create_char(game_port, acc, cname, init_class, timeout)?;
    for &(lv, cid) in steps {
        admin_set_level(&mut c, lv, timeout)?;
        if cid >= 0 {
            admin_change_class(&mut c, cid, timeout)?;
        }
    }
    if give_adena > 0 {
        admin_give_adena(&mut c, cname, give_adena, timeout)?;
    }
    let cid = c.actor_id().ok_or_else(|| format!("{cname}: missing actor_id"))?;
    if full_buff {
        admin_full_buff(&mut c, timeout)?;
    }
    admin_teleport_and_appear(&mut c, spot.0, spot.1, spot.2, timeout)?;
    Ok((c, cid))
}

fn buy_and_equip_active_skill_item(
    c: &mut C4WireClient,
    shop: &str,
    item_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let items = admin_shop_buy(c, shop, item_id, 1, timeout)?;
    let obj_id = items
        .into_iter()
        .find(|i| i.item_id == item_id)
        .map(|i| i.object_id)
        .ok_or_else(|| format!("shop {shop} missing item {item_id}"))?;
    c.use_item(obj_id)?;
    c.pump(Duration::from_millis(120));
    Ok(())
}

/// Sends a magic skill cast, requires both `MagicSkillUse (0x48)` and
/// `MagicSkillLaunched (0x76)` for this actor (returning `None` on timeout or
/// interrupt), and waits until AFTER `land_at_ms` (400ms after `0x76` plus
/// tick/network margin, and `>= hit_time_ms + 250ms` since `0x48`) so any
/// landing effect, heal, or resisted `SystemMessage 139` is already drained
/// inside `[seq, return]`.
fn cast_and_wait_landed(
    c: &mut C4WireClient,
    skill_id: i32,
    ctrl: bool,
    hit_timeout: Duration,
) -> Option<(u64, crate::wire_client::MagicSkillUsePacket)> {
    let my_id = c.actor_id()?;
    let seq = c.next_seq();
    c.skill_use(skill_id, ctrl, false).ok()?;
    let msu = c
        .wait_packet(seq, Duration::from_millis(2000), |p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body)
                    .is_ok_and(|m| m.actor_id == my_id && m.skill_id == skill_id)
        })
        .ok()
        .and_then(|p| decode_magic_skill_use(&p.body).ok())?;
    let cast_started = Instant::now();
    let hit_ms = u64::try_from(msu.hit_time_ms.max(200)).unwrap_or(1500);
    let launch_wait = hit_timeout.min(Duration::from_millis(hit_ms.saturating_add(1500)));
    c.wait_packet(seq, launch_wait, |p| {
        p.opcode == Some(0x76)
            && decode_magic_skill_launched(&p.body)
                .is_ok_and(|l| l.actor_id == my_id && l.skill_id == skill_id)
    })
    .ok()?;
    let launched_at = Instant::now();
    let min_from_start = Duration::from_millis(hit_ms.saturating_add(250));
    let min_from_launch = Duration::from_millis(650);
    loop {
        let need_start = min_from_start.saturating_sub(cast_started.elapsed());
        let need_launch = min_from_launch.saturating_sub(launched_at.elapsed());
        let rem = need_start.max(need_launch);
        if rem.is_zero() {
            break;
        }
        c.pump(rem.min(Duration::from_millis(120)));
    }
    Some((seq, msu))
}

fn has_sysmsg_from(c: &C4WireClient, seq: u64, msg_id: i32) -> bool {
    c.packets_from(seq).any(|p| {
        p.opcode == Some(0x64)
            && decode_system_message(&p.body).is_ok_and(|m| m.message_id == msg_id)
    })
}

fn cast_prophet_buffs(
    prophet: &mut C4WireClient,
    target: &mut C4WireClient,
    target_id: i32,
    target_spot: (i32, i32, i32),
    buff_ids: &[i32],
    timeout: Duration,
) -> Result<(), String> {
    let prop_id = prophet.actor_id().ok_or_else(|| "prophet missing actor_id".to_string())?;
    select_target(prophet, target_id, target_spot.0, target_spot.1, target_spot.2, timeout)?;
    for &bid in buff_ids {
        let already = latest_abnormal_entries(target, 0).iter().any(|e| e.0 == bid);
        if already {
            continue;
        }
        let t_seq = target.next_seq();
        let seq = prophet.next_seq();
        prophet.skill_use(bid, false, false)?;
        let pkt = prophet
            .wait_packet(seq, timeout, |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|m| m.actor_id == prop_id && m.skill_id == bid)
            })
            .map_err(|e| format!("prophet buff {bid} 0x48: {e}"))?;
        let msu = decode_magic_skill_use(&pkt.body).map_err(|e| format!("decode 0x48 {bid}: {e}"))?;
        let wait_ms = u64::try_from(msu.hit_time_ms.max(200)).unwrap_or(2000).saturating_add(1500);
        let _ = wait_for_effect(target, t_seq, bid, Duration::from_millis(wait_ms))
            .map_err(|e| format!("prophet buff {bid} 0x7f: {e}"))?;
    }
    Ok(())
}

fn verify_zero_reuse_recast(
    c: &mut C4WireClient,
    skill_id: i32,
    ctrl: bool,
    hit_time_ms: i32,
    timeout: Duration,
) -> Result<(), String> {
    let wait_ms = u64::try_from(hit_time_ms.max(100)).unwrap_or(1000).saturating_add(350);
    c.pump(Duration::from_millis(wait_ms));
    let cool = query_skill_cool_time(c, timeout)?;
    if cool.iter().any(|&(id, _, _, rem)| id == skill_id && rem > 0) {
        return Err(format!("skill {skill_id} remained in SkillCoolTime after reuse_ms=0: {cool:?}"));
    }
    let my_id = c.actor_id().ok_or_else(|| format!("missing actor_id for recast {skill_id}"))?;
    let seq_re = c.next_seq();
    c.skill_use(skill_id, ctrl, false)?;
    c.wait_packet(seq_re, timeout.min(Duration::from_secs(3)), |p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body)
                .is_ok_and(|m| m.actor_id == my_id && m.skill_id == skill_id)
    })
    .map_err(|e| format!("immediate recast of {skill_id} after reuse_ms=0 failed: {e}"))?;
    Ok(())
}

fn verify_live_skill_mastery_330_334(
    game_port: u16,
    timeout: Duration,
    gaps: &mut Vec<String>,
) -> String {
    use std::sync::atomic::{AtomicBool, Ordering};

    // Place Skill Mastery well away from Touch of Life (y+0..+300) and Focus Chance (y+900).
    let s_neg = (OPEN_SPOT.0 + 4000, OPEN_SPOT.1 - 900, OPEN_SPOT.2);
    let s_pos_base = (OPEN_SPOT.0 + 4300, OPEN_SPOT.1 - 900, OPEN_SPOT.2);

    // Fixed cast-count comparison with Plated Leather set (398/418/2431 -> STR +4 => STR=44,
    // stat_factor=1.38): passive 330 alone yields p0=2.76%, 330+334 toggle yields p1=5.52%.
    // Over N=2800 casts/arm, asserting (r_334 - r_330) >= 0.013 tightens variance while
    // keeping strict statistical separation against a stubbed or nerfed 334 toggle.
    let run_fixed_mastery_arm = |prefix: &str, cname_prefix: &str, arm_y_off: i32, enable_334: bool| -> (usize, usize, Option<(i32, i32)>, Vec<String>) {
        let mut lg_all = Vec::new();
        let did_verify_recast = AtomicBool::new(false);
        let verified_slot = std::sync::Mutex::new(None);
        // 9 distinct non-static fighter skills that all validly target self or a player
        // (avoiding monster-only 11/12/106 which return SysMsg 109 + 0x25, and lethal 344).
        let one_shot: &[(i32, bool)] = &[
            (16, true), (4, false), (51, true), (111, false), (263, true),
            (358, true), (356, false), (357, false), (96, true),
        ];
        let repeating: &[(i32, bool)] = &[(51, true), (96, true), (16, true)];

        // 4 armored Phoenix Knight targets (with dedicated Bishops healing continuously) so
        // 40 Adventurers split into 4 groups of 10 never kill their target.
        let mut targets: Vec<(C4WireClient, i32, (i32, i32, i32))> = Vec::new();
        let mut bishops: Vec<C4WireClient> = Vec::new();
        let grp_res: Vec<Result<((C4WireClient, i32, (i32, i32, i32)), C4WireClient), String>> = std::thread::scope(|s| {
            let mut hs = Vec::new();
            for g in 0..4i32 {
                hs.push(s.spawn(move || {
                    let tspot = (s_pos_base.0 + g * 260, s_pos_base.1 + arm_y_off, s_pos_base.2);
                    let tag = if enable_334 { "f" } else { "p" };
                    let (mut tgt, tid) = setup_class_char(
                        game_port,
                        &format!("headless_s{tag}t{g}"),
                        &format!("HeadlessS{tag}t{g}"),
                        0,
                        &[(20, KNIGHT_CLASS_ID), (46, 5), (78, 90)],
                        500_000,
                        tspot,
                        true,
                        timeout,
                    )?;
                    for armor_id in [6373, 6374, 6375, 6376, 6378] {
                        buy_and_equip_active_skill_item(&mut tgt, "armor-s", armor_id, timeout)?;
                    }
                    let (bishop, _) = setup_class_char(
                        game_port,
                        &format!("headless_s{tag}b{g}"),
                        &format!("HeadlessS{tag}b{g}"),
                        HUMAN_MYSTIC_CLASS_ID,
                        &[(20, CLERIC_CLASS_ID), (40, 16), (78, -1)],
                        0,
                        (tspot.0, tspot.1 - 70, tspot.2),
                        true,
                        timeout,
                    )?;
                    Ok(((tgt, tid, tspot), bishop))
                }));
            }
            hs.into_iter().map(|h| h.join().map_err(|_| "sm grp panic".to_string())?).collect()
        });
        for item in grp_res {
            match item {
                Ok((t, b)) => {
                    targets.push(t);
                    bishops.push(b);
                }
                Err(e) => {
                    lg_all.push(format!("sm_{prefix}_target_setup:{e}"));
                    for (mut t, _, _) in targets {
                        t.logout_graceful(Duration::from_secs(1));
                    }
                    for mut b in bishops {
                        b.logout_graceful(Duration::from_secs(1));
                    }
                    return (0, 0, None, lg_all);
                }
            }
        }
        let target_info: Vec<(i32, (i32, i32, i32))> = targets.iter().map(|&(_, id, sp)| (id, sp)).collect();

        // 7 waves of 40 Adventurers x 10 casts = 2,800 casts per arm (zero MP exhaustion or reuse wait).
        let mut total_casts = 0usize;
        let mut total_resets = 0usize;
        for w in 0..7i32 {
            let stop_healers = AtomicBool::new(false);
            let wave_res: Vec<(usize, usize, Vec<String>)> = std::thread::scope(|s| {
                let mut healer_handles = Vec::new();
                for (tgt, bishop) in targets.iter_mut().zip(bishops.iter_mut()) {
                    let stop_ref = &stop_healers;
                    let tid = tgt.1;
                    let tspot = tgt.2;
                    let tgt_c = &mut tgt.0;
                    healer_handles.push(s.spawn(move || {
                        let max_hp = latest_user_info_for(tgt_c, tid, 0)
                            .and_then(|u| u32::try_from(u.max_hp).ok())
                            .unwrap_or(5000);
                        while !stop_ref.load(Ordering::Relaxed) {
                            tgt_c.pump(Duration::from_millis(80));
                            bishop.pump(Duration::from_millis(20));
                            match latest_actor_hp(tgt_c, tid, 0) {
                                Some(0) => {
                                    let _ = tgt_c.restart_point(0);
                                    tgt_c.pump(Duration::from_millis(300));
                                    let _ = admin_teleport_and_appear(tgt_c, tspot.0, tspot.1, tspot.2, timeout);
                                    let _ = admin_full_buff(tgt_c, timeout);
                                }
                                Some(hp) if hp < (max_hp * 90) / 100 => {
                                    let _ = select_target(bishop, tid, tspot.0, tspot.1, tspot.2, timeout);
                                    if cast_and_wait_landed(bishop, 1218, false, Duration::from_secs(4)).is_none() {
                                        let _ = cast_and_wait_landed(bishop, 1217, false, Duration::from_secs(4));
                                    }
                                }
                                _ => {}
                            }
                        }
                    }));
                }

                let mut handles = Vec::new();
                let tinfo_ref = &target_info;
                let verify_flag = &did_verify_recast;
                let verified_ref = &verified_slot;
                for i in 0..40usize {
                    handles.push(s.spawn(move || {
                        let mut lg = Vec::new();
                        let (tid, tspot) = tinfo_ref[i % tinfo_ref.len()];
                        let acc = format!("{prefix}{w}{i:02x}");
                        let cname = format!("{cname_prefix}{w}{i:02x}");
                        let spot = (tspot.0 + 25, tspot.1, tspot.2);
                        let (mut c, my_id) = match setup_class_char(
                            game_port,
                            &acc,
                            &cname,
                            0,
                            &[(20, ROGUE_CLASS_ID), (40, 8), (78, 93)],
                            500_000,
                            spot,
                            true,
                            timeout,
                        ) {
                            Ok(v) => v,
                            Err(e) => {
                                lg.push(format!("{acc}_setup:{e}"));
                                return (0, 0, lg);
                            }
                        };
                        if let Err(e) = buy_and_equip_active_skill_item(&mut c, "weapon-none", 10, timeout) {
                            lg.push(format!("{acc}_dagger:{e}"));
                            c.logout_graceful(Duration::from_secs(1));
                            return (0, 0, lg);
                        }
                        // Plated Leather set (398/418/2431): STR +4 (40 -> 44) lifts mastery rates to 2.76% vs 5.52%.
                        for arm_id in [398, 418, 2431] {
                            if let Err(e) = buy_and_equip_active_skill_item(&mut c, "armor-c", arm_id, timeout) {
                                lg.push(format!("{acc}_plated_{arm_id}:{e}"));
                                c.logout_graceful(Duration::from_secs(1));
                                return (0, 0, lg);
                            }
                        }
                        if enable_334 {
                            let sq = c.next_seq();
                            let _ = c.skill_use(334, false, false);
                            if let Err(e) = wait_for_effect(&mut c, sq, 334, timeout) {
                                lg.push(format!("{acc}_toggle_334:{e}"));
                                c.logout_graceful(Duration::from_secs(1));
                                return (0, 0, lg);
                            }
                        }
                        let _ = select_target(&mut c, tid, tspot.0, tspot.1, tspot.2, timeout);

                        let mut casts = 0usize;
                        let mut resets = 0usize;
                        let mut try_cast = |c: &mut C4WireClient, casts: &mut usize, sid: i32, needs_target: bool| -> bool {
                            // Skill 334 toggles off or starves casters if MP drains below skill cost
                            // (~78 MP/3s at Lv78 plus ~622 MP across 10 casts); top MP when low.
                            if enable_334 && latest_actor_mp(c, my_id, 0).unwrap_or(0) < 220 {
                                let _ = admin_restore_mp(c, my_id, timeout);
                            }
                            if needs_target {
                                let _ = select_target(c, tid, tspot.0, tspot.1, tspot.2, timeout);
                            }
                            let seq = c.next_seq();
                            if c.skill_use(sid, needs_target, false).is_err() {
                                return false;
                            }
                            // Wait for 0x48 or immediate ActionFailed (0x25) so rejected casts
                            // fail fast in ~1ms instead of burning a full `timeout` (6s) each.
                            let Ok(pkt) = c.wait_packet(seq, timeout, |p| {
                                p.opcode == Some(0x25)
                                    || (p.opcode == Some(0x48)
                                        && decode_magic_skill_use(&p.body)
                                            .is_ok_and(|m| m.actor_id == my_id && m.skill_id == sid))
                            }) else {
                                return false;
                            };
                            if pkt.opcode == Some(0x25) {
                                return false;
                            }
                            let Ok(msu) = decode_magic_skill_use(&pkt.body) else {
                                return false;
                            };
                            *casts += 1;
                            if msu.reuse_ms == 0 {
                                resets += 1;
                                if !verify_flag.swap(true, Ordering::Relaxed) {
                                    match verify_zero_reuse_recast(c, sid, needs_target, msu.hit_time_ms, timeout) {
                                        Ok(()) => {
                                            if let Ok(mut slot) = verified_ref.lock() {
                                                *slot = Some((sid, msu.hit_time_ms));
                                            }
                                        }
                                        Err(e) => {
                                            lg.push(format!("{acc}_zero_reuse_verify:{e}"));
                                        }
                                    }
                                    return true;
                                }
                            }
                            let wait_ms = u64::try_from(msu.hit_time_ms.max(200))
                                .unwrap_or(800)
                                .saturating_add(250);
                            c.pump(Duration::from_millis(wait_ms));
                            true
                        };

                        let target_casts = 10usize;
                        for &(sid, nt) in one_shot {
                            if casts >= target_casts {
                                break;
                            }
                            let _ = try_cast(&mut c, &mut casts, sid, nt);
                        }
                        let mut r_idx = 0usize;
                        let deadline = Instant::now() + Duration::from_secs(45);
                        while casts < target_casts && Instant::now() < deadline {
                            let (sid, nt) = repeating[r_idx % repeating.len()];
                            r_idx += 1;
                            if !try_cast(&mut c, &mut casts, sid, nt) {
                                c.pump(Duration::from_millis(250));
                            }
                        }
                        c.logout_graceful(Duration::from_secs(1));
                        (casts, resets, lg)
                    }));
                }
                let out: Vec<(usize, usize, Vec<String>)> = handles
                    .into_iter()
                    .enumerate()
                    .map(|(idx, h)| match h.join() {
                        Ok(v) => v,
                        Err(_) => (0, 0, vec![format!("sm_{prefix}_w{w}_worker_{idx}_panicked")]),
                    })
                    .collect();
                stop_healers.store(true, Ordering::Relaxed);
                for hh in healer_handles {
                    let _ = hh.join();
                }
                out
            });
            for (casts, resets, lg) in wave_res {
                total_casts += casts;
                total_resets += resets;
                lg_all.extend(lg);
            }
        }
        for (mut t, _, _) in targets {
            t.logout_graceful(Duration::from_secs(1));
        }
        for mut b in bishops {
            b.logout_graceful(Duration::from_secs(1));
        }
        let verified = verified_slot.lock().ok().and_then(|g| *g);
        (total_casts, total_resets, verified, lg_all)
    };

    // Negative control (4 Treasure Hunters Lv75 in parallel without 330/334) alongside 330-only, then 330+334.
    let (neg_res, res_330) = std::thread::scope(|s| {
        let h_neg = s.spawn(|| {
            let rows: Vec<(usize, usize, usize, usize, Vec<String>)> = std::thread::scope(|ns| {
                let mut hs = Vec::new();
                for i in 0..4i32 {
                    hs.push(ns.spawn(move || {
                        let mut lg = Vec::new();
                        let acc = format!("headless_smn{i}");
                        let cname = format!("HeadlessSmn{i}");
                        let mut nc = 0usize;
                        let mut nr = 0usize;
                        let mut ncool = 0usize;
                        let mut nblk = 0usize;
                        match setup_class_char(
                            game_port,
                            &acc,
                            &cname,
                            0,
                            &[(20, ROGUE_CLASS_ID), (75, 8)],
                            0,
                            (s_neg.0 + i * 25, s_neg.1, s_neg.2),
                            false,
                            timeout,
                        ) {
                            Ok((mut c, my_id)) => {
                                for sid in [4, 111] {
                                    let seq = c.next_seq();
                                    if c.skill_use(sid, false, false).is_err() {
                                        lg.push(format!("sm_neg_send_failed:{acc}:{sid}"));
                                        continue;
                                    }
                                    match c.wait_packet(seq, timeout, |p| {
                                        p.opcode == Some(0x48)
                                            && decode_magic_skill_use(&p.body)
                                                .is_ok_and(|m| m.actor_id == my_id && m.skill_id == sid)
                                    }) {
                                        Ok(pkt) => {
                                            if let Ok(msu) = decode_magic_skill_use(&pkt.body) {
                                                nc += 1;
                                                if msu.reuse_ms <= 0 {
                                                    nr += 1;
                                                }
                                                let wait_ms = u64::try_from(msu.hit_time_ms.max(200))
                                                    .unwrap_or(1000)
                                                    .saturating_add(350);
                                                c.pump(Duration::from_millis(wait_ms));
                                                if let Ok(cool) = query_skill_cool_time(&mut c, timeout)
                                                    && cool.iter().any(|&(id, _, _, rem)| id == sid && rem > 0)
                                                {
                                                    ncool += 1;
                                                }
                                                let seq_re = c.next_seq();
                                                let _ = c.skill_use(sid, false, false);
                                                let recast_started = c
                                                    .wait_packet(seq_re, Duration::from_millis(900), |p| {
                                                        p.opcode == Some(0x48)
                                                            && decode_magic_skill_use(&p.body)
                                                                .is_ok_and(|m| m.actor_id == my_id && m.skill_id == sid)
                                                    })
                                                    .is_ok();
                                                if !recast_started {
                                                    nblk += 1;
                                                }
                                            }
                                        }
                                        Err(e) => lg.push(format!("sm_neg_cast_wait:{acc}:{sid}:{e}")),
                                    }
                                }
                                c.logout_graceful(Duration::from_secs(1));
                            }
                            Err(e) => lg.push(format!("sm_neg_setup:{acc}:{e}")),
                        }
                        (nc, nr, ncool, nblk, lg)
                    }));
                }
                hs.into_iter()
                    .enumerate()
                    .map(|(idx, h)| match h.join() {
                        Ok(v) => v,
                        Err(_) => (0, 0, 0, 0, vec![format!("sm_neg_worker_{idx}_panicked")]),
                    })
                    .collect()
            });
            rows.into_iter().fold((0usize, 0usize, 0usize, 0usize, Vec::new()), |mut acc, r| {
                acc.0 += r.0;
                acc.1 += r.1;
                acc.2 += r.2;
                acc.3 += r.3;
                acc.4.extend(r.4);
                acc
            })
        });
        let h_330 = s.spawn(|| run_fixed_mastery_arm("headless_p", "HeadlessP", 0, false));
        (
            h_neg.join().unwrap_or_else(|_| (0, 0, 0, 0, vec!["sm_neg_panic".to_string()])),
            h_330.join().unwrap_or_else(|_| (0, 0, None, vec!["sm_330_panic".to_string()])),
        )
    });
    let (casts_334, resets_334, hit_334, err_334) =
        run_fixed_mastery_arm("headless_f", "HeadlessF", -300, true);

    let (neg_casts, neg_resets, neg_cool_ok, neg_block_ok, neg_err) = neg_res;
    let (casts_330, resets_330, hit_330, err_330) = res_330;
    gaps.extend(neg_err);
    gaps.extend(err_330);
    gaps.extend(err_334);

    let rate_330 = if casts_330 > 0 { resets_330 as f64 / casts_330 as f64 } else { 0.0 };
    let rate_334 = if casts_334 > 0 { resets_334 as f64 / casts_334 as f64 } else { 0.0 };
    if neg_casts < 8 || neg_resets != 0 || neg_cool_ok < 8 || neg_block_ok < 8 {
        gaps.push(format!(
            "live_skill_mastery_neg_failed:casts={neg_casts},resets={neg_resets},cool_ok={neg_cool_ok},blocked={neg_block_ok}"
        ));
    }
    if casts_330 < 2520 || resets_330 == 0 || hit_330.is_none() {
        gaps.push(format!(
            "live_skill_mastery_330_failed:resets={resets_330}/{casts_330},verified={hit_330:?}"
        ));
    }
    if casts_334 < 2520 || resets_334 == 0 || hit_334.is_none() {
        gaps.push(format!(
            "live_focus_skill_mastery_334_failed:resets={resets_334}/{casts_334},verified={hit_334:?}"
        ));
    }
    // Statistical separation between 330+334 (5.52% @ STR 44) and 330-only (2.76% @ STR 44).
    if casts_330 >= 2520 && casts_334 >= 2520 && rate_334 < rate_330 + 0.013 {
        gaps.push(format!(
            "live_focus_skill_mastery_334_not_separated_from_330:330={resets_330}/{casts_330}({rate_330:.4}),330+334={resets_334}/{casts_334}({rate_334:.4})"
        ));
    }
    format!(
        "330/334 mastery neg={neg_resets}/{neg_casts} (cool={neg_cool_ok},blocked={neg_block_ok}), 330={resets_330}/{casts_330}({rate_330:.3},recast={hit_330:?}), 330+334={resets_334}/{casts_334}({rate_334:.3},recast={hit_334:?})"
    )
}

fn verify_live_touch_of_life_341_vulns(
    game_port: u16,
    timeout: Duration,
    gaps: &mut Vec<String>,
) -> String {
    // 2a. debuffVuln (0.7): 15 Necromancers per arm casting 1164 + 1222 for 4 rounds = 120 casts/arm.
    let s_dn = (OPEN_SPOT.0 + 4800, OPEN_SPOT.1, OPEN_SPOT.2);
    let s_dp = (OPEN_SPOT.0 + 5050, OPEN_SPOT.1, OPEN_SPOT.2);
    let run_debuff_arm = |with_341: bool, spot: (i32, i32, i32), prefix: &str, cname_p: &str, t_acc: &str, t_name: &str| -> Result<(usize, usize, usize, bool, bool, bool), String> {
        let (mut tgt, tid) = setup_class_char(
            game_port,
            t_acc,
            t_name,
            0,
            &[(20, KNIGHT_CLASS_ID), (46, 5), (78, 90)],
            0,
            spot,
            false,
            timeout,
        )?;
        let t_seq0 = tgt.next_seq();
        if with_341 {
            select_target(&mut tgt, tid, spot.0, spot.1, spot.2, timeout)?;
            let sq = tgt.next_seq();
            tgt.skill_use(341, false, false)?;
            wait_for_effect(&mut tgt, sq, 341, timeout)
                .map_err(|e| format!("{t_name}: 341 activate failed: {e}"))?;
        }
        let mut debuff_panics = Vec::new();
        let debuff_stats: Vec<(usize, usize, usize)> = std::thread::scope(|s| {
            let mut hs = Vec::new();
            for i in 0..15i32 {
                hs.push(s.spawn(move || {
                    let acc = format!("{prefix}{i:x}");
                    let cname = format!("{cname_p}{i:x}");
                    let cspot = (spot.0 + 180, spot.1 + (i - 7) * 15, spot.2);
                    let (mut c, _) = match setup_class_char(
                        game_port,
                        &acc,
                        &cname,
                        HUMAN_MYSTIC_CLASS_ID,
                        &[(20, WIZARD_CLASS_ID), (40, 13), (78, -1)],
                        0,
                        cspot,
                        true,
                        timeout,
                    ) {
                        Ok(v) => v,
                        Err(e) => {
                            eprintln!("debuff setup {acc} failed: {e}");
                            return (0, 0, 8);
                        }
                    };
                    if select_target(&mut c, tid, spot.0, spot.1, spot.2, timeout).is_err() {
                        c.logout_graceful(Duration::from_secs(1));
                        return (0, 0, 8);
                    }
                    let mut landed = 0usize;
                    let mut resisted = 0usize;
                    let mut unlaunched = 0usize;
                    for round in 0..4 {
                        let r_start = Instant::now();
                        for sid in [1164, 1222] {
                            let mut got = None;
                            for _try in 0..2 {
                                if let Some((seq, _)) = cast_and_wait_landed(&mut c, sid, true, timeout) {
                                    got = Some(seq);
                                    break;
                                }
                                c.pump(Duration::from_millis(600));
                            }
                            if let Some(seq) = got {
                                if has_sysmsg_from(&c, seq, l2_hot_combat_core::effects::SYSMSG_RESISTED_SKILL) {
                                    resisted += 1;
                                } else {
                                    landed += 1;
                                }
                            } else {
                                unlaunched += 1;
                            }
                        }
                        let elapsed = r_start.elapsed();
                        if round < 3 && elapsed < Duration::from_millis(6200) {
                            c.pump(Duration::from_millis(6200) - elapsed);
                        }
                    }
                    c.logout_graceful(Duration::from_secs(1));
                    (landed, resisted, unlaunched)
                }));
            }
            hs.into_iter()
                .enumerate()
                .filter_map(|(idx, h)| match h.join() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        debuff_panics.push(format!("live_341_debuff_worker_{idx}_panicked"));
                        None
                    }
                })
                .collect()
        });
        tgt.pump(Duration::from_millis(400));
        let saw_1164 = tgt.packets_from(t_seq0).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| es.iter().any(|e| e.0 == 1164))
        });
        let saw_1222 = tgt.packets_from(t_seq0).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| es.iter().any(|e| e.0 == 1222))
        });
        let still_341 = !with_341 || latest_abnormal_entries(&tgt, 0).iter().any(|e| e.0 == 341);
        tgt.logout_graceful(Duration::from_secs(1));
        if !debuff_panics.is_empty() {
            return Err(debuff_panics.join(","));
        }
        let (land, res, unl) = debuff_stats
            .into_iter()
            .fold((0usize, 0usize, 0usize), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
        Ok((land, res, unl, saw_1164, saw_1222, still_341))
    };

    // 2b. cancelVuln (0.4): 8 parallel lanes/arm x 2 Cancel (1056) rounds x 5 Prophet buffs = 80 buff rolls/arm.
    let cancel_buffs: &[i32] = &[1040, 1068, 1077, 1085, 1086];
    let run_cancel_arm = |with_341: bool, arm_tag: char, base_x: i32| -> (usize, usize, Vec<String>) {
        let lane_res: Vec<(usize, usize, Vec<String>)> = std::thread::scope(|s| {
            let mut hs = Vec::new();
            for lane in 0..8i32 {
                hs.push(s.spawn(move || {
                    let mut lg = Vec::new();
                    let spot = (base_x + lane * 300, OPEN_SPOT.1 + 300, OPEN_SPOT.2);
                    let t_acc = format!("headless_c{arm_tag}t{lane}");
                    let t_name = format!("HeadlessC{arm_tag}t{lane}");
                    let p_acc = format!("headless_c{arm_tag}p{lane}");
                    let p_name = format!("HeadlessC{arm_tag}p{lane}");
                    let s0_acc = format!("headless_c{arm_tag}s{lane}0");
                    let s0_name = format!("HeadlessC{arm_tag}s{lane}0");
                    let s1_acc = format!("headless_c{arm_tag}s{lane}1");
                    let s1_name = format!("HeadlessC{arm_tag}s{lane}1");
                    let (t_res, p_res, s0_res, s1_res) = std::thread::scope(|ls| {
                        let ht = ls.spawn(|| setup_class_char(
                            game_port, &t_acc, &t_name, 0,
                            &[(20, KNIGHT_CLASS_ID), (46, 5), (78, 90)],
                            0, spot, false, timeout,
                        ));
                        let hp = ls.spawn(|| setup_class_char(
                            game_port, &p_acc, &p_name, HUMAN_MYSTIC_CLASS_ID,
                            &[(20, CLERIC_CLASS_ID), (40, 17), (78, -1)],
                            0, (spot.0 + 40, spot.1, spot.2), true, timeout,
                        ));
                        let hs0 = ls.spawn(|| setup_class_char(
                            game_port, &s0_acc, &s0_name, HUMAN_MYSTIC_CLASS_ID,
                            &[(20, WIZARD_CLASS_ID), (40, SORCERER_CLASS_ID), (78, -1)],
                            0, (spot.0 + 180, spot.1, spot.2), true, timeout,
                        ));
                        let hs1 = ls.spawn(|| setup_class_char(
                            game_port, &s1_acc, &s1_name, HUMAN_MYSTIC_CLASS_ID,
                            &[(20, WIZARD_CLASS_ID), (40, SORCERER_CLASS_ID), (78, -1)],
                            0, (spot.0 + 180, spot.1 + 15, spot.2), true, timeout,
                        ));
                        (
                            ht.join().unwrap_or_else(|_| Err("tgt panic".to_string())),
                            hp.join().unwrap_or_else(|_| Err("prop panic".to_string())),
                            hs0.join().unwrap_or_else(|_| Err("sorc0 panic".to_string())),
                            hs1.join().unwrap_or_else(|_| Err("sorc1 panic".to_string())),
                        )
                    });
                    let (mut tgt, tid) = match t_res {
                        Ok(v) => v,
                        Err(e) => { lg.push(format!("{t_acc}_setup:{e}")); return (0, 0, lg); }
                    };
                    let Ok((mut prop, _)) = p_res else {
                        lg.push(format!("{p_acc}_setup"));
                        tgt.logout_graceful(Duration::from_secs(1));
                        return (0, 0, lg);
                    };
                    let mut sorcs = [s0_res.ok(), s1_res.ok()];
                    let mut removed_tot = 0usize;
                    let mut rolled_tot = 0usize;
                    for (r, sorc_slot) in sorcs.iter_mut().enumerate() {
                        if let Err(e) = cast_prophet_buffs(&mut prop, &mut tgt, tid, spot, cancel_buffs, timeout) {
                            lg.push(format!("{t_acc}_r{r}_buffs:{e}"));
                            break;
                        }
                        if with_341 && !latest_abnormal_entries(&tgt, 0).iter().any(|e| e.0 == 341) {
                            let pk_acc = format!("headless_cpk{lane}{r}");
                            let pk_name = format!("HeadlessCpk{lane}{r}");
                            match setup_class_char(
                                game_port, &pk_acc, &pk_name, 0,
                                &[(20, KNIGHT_CLASS_ID), (46, 5), (78, 90)],
                                0, (spot.0 + 25, spot.1, spot.2), false, timeout,
                            ) {
                                Ok((mut pk, _)) => {
                                    let _ = select_target(&mut pk, tid, spot.0, spot.1, spot.2, timeout);
                                    let t_sq = tgt.next_seq();
                                    let _ = pk.skill_use(341, false, false);
                                    if let Err(e) = wait_for_effect(&mut tgt, t_sq, 341, timeout) {
                                        lg.push(format!("{pk_acc}_341:{e}"));
                                    }
                                    pk.logout_graceful(Duration::from_secs(1));
                                }
                                Err(e) => lg.push(format!("{pk_acc}_setup:{e}")),
                            }
                        }
                        let pre = latest_abnormal_entries(&tgt, 0);
                        let pre_count = cancel_buffs.iter().filter(|&&b| pre.iter().any(|e| e.0 == b)).count();
                        if pre_count != cancel_buffs.len() || (with_341 && !pre.iter().any(|e| e.0 == 341)) {
                            lg.push(format!("{t_acc}_r{r}_pre_invalid:count={pre_count},pre={pre:?}"));
                            break;
                        }
                        let Some((mut sorc, _)) = sorc_slot.take() else {
                            lg.push(format!("{t_acc}_r{r}_sorc_setup_missing"));
                            break;
                        };
                        if select_target(&mut sorc, tid, spot.0, spot.1, spot.2, timeout).is_ok() {
                            if cast_and_wait_landed(&mut sorc, 1056, true, Duration::from_secs(10)).is_some() {
                                tgt.pump(Duration::from_millis(350));
                                let post = latest_abnormal_entries(&tgt, 0);
                                let post_count = cancel_buffs.iter().filter(|&&b| post.iter().any(|e| e.0 == b)).count();
                                rolled_tot += pre_count;
                                removed_tot += pre_count.saturating_sub(post_count);
                            } else {
                                lg.push(format!("{t_acc}_r{r}_cancel_not_landed"));
                            }
                        } else {
                            lg.push(format!("{t_acc}_r{r}_cancel_select_failed"));
                        }
                        sorc.logout_graceful(Duration::from_secs(1));
                    }
                    for mut slot in sorcs.into_iter().flatten() {
                        slot.0.logout_graceful(Duration::from_secs(1));
                    }
                    prop.logout_graceful(Duration::from_secs(1));
                    tgt.logout_graceful(Duration::from_secs(1));
                    (removed_tot, rolled_tot, lg)
                }));
            }
            hs.into_iter()
                .enumerate()
                .map(|(idx, h)| match h.join() {
                    Ok(v) => v,
                    Err(_) => (0, 0, vec![format!("live_341_cancel_{arm_tag}_lane_{idx}_panicked")]),
                })
                .collect()
        });
        let mut rem = 0usize;
        let mut rol = 0usize;
        let mut errs = Vec::new();
        for (a, b, e) in lane_res {
            rem += a;
            rol += b;
            errs.extend(e);
        }
        (rem, rol, errs)
    };

    let (deb_n, deb_p) = std::thread::scope(|s| {
        let h_n = s.spawn(|| run_debuff_arm(false, s_dn, "headless_tnd", "HeadlessTnd", "headless_tln_t", "HeadlessTlnT"));
        let h_p = s.spawn(|| run_debuff_arm(true, s_dp, "headless_tpd", "HeadlessTpd", "headless_tlp_t", "HeadlessTlpT"));
        (h_n.join().ok(), h_p.join().ok())
    });
    let mut deb_summary = "debuff=err".to_string();
    match (deb_n, deb_p) {
        (Some(Ok((nl, nr, nu, ns1, ns2, _))), Some(Ok((pl, pr, pu, ps1, ps2, p341)))) => {
            let n_tot = nl + nr;
            let p_tot = pl + pr;
            let n_rate = if n_tot > 0 { nl as f64 / n_tot as f64 } else { 0.0 };
            let p_rate = if p_tot > 0 { pl as f64 / p_tot as f64 } else { 0.0 };
            deb_summary = format!("debuffVuln={nl}/{n_tot}({n_rate:.2})vs{pl}/{p_tot}({p_rate:.2})");
            if n_tot < 110 || p_tot < 110 || nu > 5 || pu > 5 || !ns1 || !ns2 || !ps1 || !ps2 || !p341 || p_rate + 0.12 >= n_rate || pl == 0 || pr == 0 {
                gaps.push(format!(
                    "live_341_debuff_vuln_failed:off={nl}/{n_tot}(unl={nu},{n_rate:.3},1164={ns1},1222={ns2}),on={pl}/{p_tot}(unl={pu},{p_rate:.3},1164={ps1},1222={ps2},still341={p341})"
                ));
            }
        }
        (a, b) => gaps.push(format!("live_341_debuff_vuln_setup_failed:off={a:?},on={b:?}")),
    }

    let (cn_rem, cn_rol, cn_err) = run_cancel_arm(false, 'n', OPEN_SPOT.0 + 5400);
    let (cp_rem, cp_rol, cp_err) = run_cancel_arm(true, 'p', OPEN_SPOT.0 + 5400);
    gaps.extend(cn_err);
    gaps.extend(cp_err);
    let cn_rate = if cn_rol > 0 { cn_rem as f64 / cn_rol as f64 } else { 0.0 };
    let cp_rate = if cp_rol > 0 { cp_rem as f64 / cp_rol as f64 } else { 0.0 };
    if cn_rol < 70 || cp_rol < 70 || cp_rate + 0.18 >= cn_rate || cp_rem == 0 || cp_rem >= cp_rol {
        gaps.push(format!(
            "live_341_cancel_vuln_failed:off={cn_rem}/{cn_rol}({cn_rate:.3}),on={cp_rem}/{cp_rol}({cp_rate:.3})"
        ));
    }
    format!(
        "341 {deb_summary}, cancelVuln={cn_rem}/{cn_rol}({cn_rate:.2})vs{cp_rem}/{cp_rol}({cp_rate:.2})"
    )
}

fn verify_live_focus_chance_356_rates(
    game_port: u16,
    timeout: Duration,
    gaps: &mut Vec<String>,
) -> String {
    // 4 cells: (with_356, behind).
    let cells: &[(bool, bool)] = &[(false, false), (false, true), (true, false), (true, true)];
    let run_cell = |cidx: i32, with_356: bool, behind: bool| -> Result<(usize, usize, usize, usize, usize), String> {
        let spot = (OPEN_SPOT.0 + 4200 + cidx * 500, OPEN_SPOT.1 + 900, OPEN_SPOT.2);
        let t_acc = format!("headless_fct{cidx}");
        let t_name = format!("HeadlessFct{cidx}");
        let atk_x = if behind { spot.0 - 25 } else { spot.0 + 25 };

        // 20 Wind Riders per cell -> 6 rounds x 2 skills (16, 263) = 240 blows/cell
        // (eliminates the N=120 3.2% front-penalty flake trap: >99.95% healthy pass rate!).
        let (tgt_res, bishop_res, props_res, wrs_res) = std::thread::scope(|s| {
            let ht = s.spawn(|| -> Result<(C4WireClient, i32), String> {
                let (mut tgt, tid) = setup_class_char(
                    game_port, &t_acc, &t_name, 0,
                    &[(20, KNIGHT_CLASS_ID), (46, 5), (78, 90)],
                    500_000, spot, true, timeout,
                )?;
                for armor_id in [6373, 6374, 6375, 6376, 6378] {
                    buy_and_equip_active_skill_item(&mut tgt, "armor-s", armor_id, timeout)?;
                }
                set_actor_heading(&mut tgt, spot, 0, timeout)?;
                Ok((tgt, tid))
            });
            let hb = s.spawn(|| setup_class_char(
                game_port, &format!("headless_fcb{cidx}"), &format!("HeadlessFcb{cidx}"),
                HUMAN_MYSTIC_CLASS_ID,
                &[(20, CLERIC_CLASS_ID), (40, 16), (78, -1)],
                0, (spot.0, spot.1 - 80, spot.2), true, timeout,
            ));
            let hp = s.spawn(|| -> Result<Vec<C4WireClient>, String> {
                let ps: Vec<Result<C4WireClient, String>> = std::thread::scope(|ps| {
                    let mut hs = Vec::new();
                    for pi in 0..5i32 {
                        hs.push(ps.spawn(move || {
                            let (c, _) = setup_class_char(
                                game_port,
                                &format!("headless_fcp{cidx}{pi}"),
                                &format!("HeadlessFcp{cidx}{pi}"),
                                HUMAN_MYSTIC_CLASS_ID,
                                &[(20, CLERIC_CLASS_ID), (40, 17), (78, -1)],
                                0, (spot.0 + (pi - 2) * 15, spot.1 + 80, spot.2), true, timeout,
                            )?;
                            Ok(c)
                        }));
                    }
                    hs.into_iter().map(|h| h.join().map_err(|_| "prop panic".to_string())?).collect()
                });
                ps.into_iter().collect()
            });
            let hw = s.spawn(|| -> Result<Vec<(C4WireClient, i32)>, String> {
                let rs: Vec<Result<(C4WireClient, i32), String>> = std::thread::scope(|ws| {
                    let mut hs = Vec::new();
                    for i in 0..20i32 {
                        hs.push(ws.spawn(move || {
                            let acc = format!("headless_fw{cidx}{i:02x}");
                            let cname = format!("HeadlessFw{cidx}{i:02x}");
                            let (mut wr, wid) = setup_class_char(
                                game_port, &acc, &cname, 18,
                                &[(20, 22), (40, 23), (78, 101)],
                                500_000, (atk_x, spot.1, spot.2), false, timeout,
                            )?;
                            buy_and_equip_active_skill_item(&mut wr, "weapon-none", 10, timeout)?;
                            if with_356 {
                                let sq = wr.next_seq();
                                wr.skill_use(356, false, false)?;
                                wait_for_effect(&mut wr, sq, 356, timeout)?;
                            }
                            Ok((wr, wid))
                        }));
                    }
                    hs.into_iter().map(|h| h.join().map_err(|_| "wr panic".to_string())?).collect()
                });
                rs.into_iter().collect()
            });
            (
                ht.join().unwrap_or_else(|_| Err("tgt panic".to_string())),
                hb.join().unwrap_or_else(|_| Err("bishop panic".to_string())),
                hp.join().unwrap_or_else(|_| Err("props panic".to_string())),
                hw.join().unwrap_or_else(|_| Err("wrs panic".to_string())),
            )
        });
        let (mut tgt, tid) = tgt_res?;
        let (mut bishop, _) = bishop_res?;
        let mut props = props_res?;
        let mut attackers = wrs_res?;
        let max_hp = latest_user_info_for(&tgt, tid, 0)
            .and_then(|u| u32::try_from(u.max_hp).ok())
            .unwrap_or(5000);

        // 5 Prophets each buff 4 attackers in parallel with Focus (1077) + Haste (1086) only
        // (avoid Song of Hunter 269 which caps crit rate at 500!).
        let buff_res: Vec<Result<(), String>> = std::thread::scope(|s| {
            let mut hs = Vec::new();
            for (prop, chunk) in props.iter_mut().zip(attackers.chunks_mut(4)) {
                hs.push(s.spawn(move || -> Result<(), String> {
                    for (wr, wid) in chunk.iter_mut() {
                        cast_prophet_buffs(prop, wr, *wid, (atk_x, spot.1, spot.2), &[1077, 1086], timeout)?;
                        select_target(wr, tid, spot.0, spot.1, spot.2, timeout)?;
                    }
                    Ok(())
                }));
            }
            hs.into_iter().map(|h| h.join().map_err(|_| "buff panic".to_string())?).collect()
        });
        for mut prop in props {
            prop.logout_graceful(Duration::from_secs(1));
        }
        for r in buff_res {
            r?;
        }

        // 3a. Melee crit rate across ALL 20 attackers (~9s for 240+ landed hits, zero idle sockets).
        let mut landed_hits = 0usize;
        let mut crits = 0usize;
        let mut seen_seqs: Vec<u64> = attackers.iter().map(|(w, _)| w.next_seq()).collect();
        for (w, _) in &mut attackers {
            let _ = w.attack(tid, spot.0, spot.1, spot.2, true);
        }
        let m_start = Instant::now();
        while landed_hits < 240 && m_start.elapsed() < Duration::from_secs(50) {
            tgt.pump(Duration::from_millis(10));
            for (idx, (w, wid)) in attackers.iter_mut().enumerate() {
                w.pump(Duration::from_millis(4));
                for pkt in w.packets_from(seen_seqs[idx]) {
                    if let Some(a) = decode_attack_packet_local(&pkt.body)
                        && a.src_id == *wid
                        && a.dest_id == tid
                        && (a.flags & 0x80) == 0
                    {
                        landed_hits += 1;
                        if (a.flags & l2_hot_combat_core::HITFLAG_CRIT) != 0 {
                            crits += 1;
                        }
                    }
                }
                seen_seqs[idx] = w.next_seq();
            }
            if let Some(hp) = latest_actor_hp(&tgt, tid, 0)
                && hp < (max_hp * 60) / 100
            {
                let _ = select_target(&mut bishop, tid, spot.0, spot.1, spot.2, timeout);
                if cast_and_wait_landed(&mut bishop, 1218, false, Duration::from_secs(4)).is_none() {
                    let _ = cast_and_wait_landed(&mut bishop, 1217, false, Duration::from_secs(4));
                }
            }
        }
        for (w, _) in &mut attackers {
            let _ = stop_auto_attack(w, spot);
        }
        // Re-teleport EVERY attacker explicitly back to (atk_x, spot.1, spot.2) and restore target
        // heading 0 so clean checkouts without geodata cannot leave front attackers behind the target
        // after stop_auto_attack's walk(spot.0 - 60, ...).
        let repos_res: Vec<Result<(), String>> = std::thread::scope(|s| {
            let mut hs = Vec::new();
            for (w, _) in &mut attackers {
                hs.push(s.spawn(move || -> Result<(), String> {
                    admin_teleport_and_appear(w, atk_x, spot.1, spot.2, timeout)?;
                    w.pump(Duration::from_millis(40));
                    Ok(())
                }));
            }
            hs.into_iter().map(|h| h.join().map_err(|_| "repos panic".to_string())?).collect()
        });
        for r in repos_res {
            r?;
        }
        set_actor_heading(&mut tgt, spot, 0, timeout)?;
        tgt.pump(Duration::from_millis(120));

        // 3b. Blow land rate across all 20 attackers casting Mortal Blow (16) + Deadly Blow (263) x 6 rounds = 240 blows.
        let mut blow_landed = 0usize;
        let mut blow_total = 0usize;
        let mut blow_unresolved = 0usize;
        let heal_tgt = |bishop: &mut C4WireClient, tgt: &mut C4WireClient| {
            tgt.pump(Duration::from_millis(40));
            if latest_actor_hp(tgt, tid, 0).is_some_and(|hp| hp > 0 && hp < (max_hp * 80) / 100) {
                let _ = select_target(bishop, tid, spot.0, spot.1, spot.2, timeout);
                if cast_and_wait_landed(bishop, 1218, false, Duration::from_secs(4)).is_none() {
                    let _ = cast_and_wait_landed(bishop, 1217, false, Duration::from_secs(4));
                }
                tgt.pump(Duration::from_millis(100));
            }
        };
        for round in 0..6usize {
            let r_start = Instant::now();
            heal_tgt(&mut bishop, &mut tgt);
            if latest_actor_hp(&tgt, tid, 0) == Some(0) {
                return Err(format!("focus_chance cell {cidx} target died before round {round}"));
            }
            if with_356 {
                for (w, _) in &mut attackers {
                    if !latest_abnormal_entries(w, 0).iter().any(|e| e.0 == 356) {
                        let sq = w.next_seq();
                        let _ = w.skill_use(356, false, false);
                        let _ = wait_for_effect(w, sq, 356, timeout);
                    }
                }
            }
            for sid in [16, 263] {
                for chunk in attackers.chunks_mut(6) {
                    heal_tgt(&mut bishop, &mut tgt);
                    let mut seqs: Vec<u64> = Vec::with_capacity(chunk.len());
                    for (w, _) in chunk.iter_mut() {
                        let _ = select_target(w, tid, spot.0, spot.1, spot.2, timeout);
                        seqs.push(w.next_seq());
                        let _ = w.skill_use(sid, true, false);
                    }
                    let settle = Instant::now();
                    let min_grace = Duration::from_millis(1500);
                    let settle_deadline = Duration::from_secs(5);
                    loop {
                        tgt.pump(Duration::from_millis(12));
                        let mut all_started_and_resolved = true;
                        let mut any_started_unresolved = false;
                        for ((w, wid), seq) in chunk.iter_mut().zip(seqs.iter().copied()) {
                            w.pump(Duration::from_millis(6));
                            let started = w.packets_from(seq).any(|p| {
                                p.opcode == Some(0x48)
                                    && decode_magic_skill_use(&p.body)
                                        .is_ok_and(|m| m.skill_id == sid && m.actor_id == *wid)
                            });
                            let resolved = started
                                && (has_sysmsg_from(w, seq, 35) || has_sysmsg_from(w, seq, 43));
                            if !resolved {
                                all_started_and_resolved = false;
                            }
                            if started && !resolved {
                                any_started_unresolved = true;
                            }
                        }
                        let elapsed = settle.elapsed();
                        if all_started_and_resolved
                            || (elapsed >= min_grace && !any_started_unresolved)
                            || elapsed >= settle_deadline
                        {
                            break;
                        }
                    }
                    for ((w, wid), seq) in chunk.iter().zip(seqs.into_iter()) {
                        let started = w.packets_from(seq).any(|p| {
                            p.opcode == Some(0x48)
                                && decode_magic_skill_use(&p.body)
                                    .is_ok_and(|m| m.skill_id == sid && m.actor_id == *wid)
                        });
                        if started {
                            blow_total += 1;
                            if has_sysmsg_from(w, seq, 35) {
                                blow_landed += 1;
                            } else if !has_sysmsg_from(w, seq, 43) {
                                blow_unresolved += 1;
                            }
                        }
                    }
                    if latest_actor_hp(&tgt, tid, 0) == Some(0) {
                        return Err(format!("focus_chance cell {cidx} target died during sid={sid} round={round}"));
                    }
                }
            }
            let elapsed = r_start.elapsed();
            if round < 5 && elapsed < Duration::from_millis(9000) {
                let rem = Duration::from_millis(9000) - elapsed;
                let wait_t = Instant::now();
                while wait_t.elapsed() < rem {
                    tgt.pump(Duration::from_millis(60));
                    for (w, _) in &mut attackers {
                        w.pump(Duration::from_millis(6));
                    }
                }
            }
        }
        for (mut w, _) in attackers {
            w.logout_graceful(Duration::from_secs(1));
        }
        bishop.logout_graceful(Duration::from_secs(1));
        tgt.logout_graceful(Duration::from_secs(1));
        Ok((crits, landed_hits, blow_landed, blow_total, blow_unresolved))
    };

    // Run OFF pair then ON pair to keep concurrent connections modest.
    let (r0, r1) = std::thread::scope(|s| {
        let h0 = s.spawn(|| run_cell(0, cells[0].0, cells[0].1));
        let h1 = s.spawn(|| run_cell(1, cells[1].0, cells[1].1));
        (h0.join().ok(), h1.join().ok())
    });
    let (r2, r3) = std::thread::scope(|s| {
        let h2 = s.spawn(|| run_cell(2, cells[2].0, cells[2].1));
        let h3 = s.spawn(|| run_cell(3, cells[3].0, cells[3].1));
        (h2.join().ok(), h3.join().ok())
    });
    match (r0, r1, r2, r3) {
        (
            Some(Ok((ofc, ofn, ofbl, ofbn, ofbu))),
            Some(Ok((obc, obn, obbl, obbn, obbu))),
            Some(Ok((nfc, nfn, nfbl, nfbn, nfbu))),
            Some(Ok((nbc, nbn, nbbl, nbbn, nbbu))),
        ) => {
            let blow_unresolved = ofbu + obbu + nfbu + nbbu;
            let rate = |num: usize, den: usize| if den > 0 { num as f64 / den as f64 } else { 0.0 };
            let (off_f_c, off_b_c, on_f_c, on_b_c) = (rate(ofc, ofn), rate(obc, obn), rate(nfc, nfn), rate(nbc, nbn));
            let (off_f_b, off_b_b, on_f_b, on_b_b) = (rate(ofbl, ofbn), rate(obbl, obbn), rate(nfbl, nfbn), rate(nbbl, nbbn));
            if blow_unresolved > 5 {
                gaps.push(format!(
                    "live_356_blow_unresolved:total={blow_unresolved}(off_f={ofbu},off_b={obbu},on_f={nfbu},on_b={nbbu})"
                ));
            }
            if ofn < 200 || obn < 200 || nfn < 200 || nbn < 200
                || on_b_c <= on_f_c + 0.08
                || (on_b_c - on_f_c) <= (off_b_c - off_f_c) + 0.05
                || on_b_c <= off_b_c + 0.05
                || off_f_c <= on_f_c
            {
                gaps.push(format!(
                    "live_356_crit_rate_failed:off_f={ofc}/{ofn}({off_f_c:.3}),off_b={obc}/{obn}({off_b_c:.3}),on_f={nfc}/{nfn}({on_f_c:.3}),on_b={nbc}/{nbn}({on_b_c:.3})"
                ));
            }
            // Calibrated at N=240 blows/cell to reject completely or half-stubbed 356.
            if ofbn < 220 || obbn < 220 || nfbn < 220 || nbbn < 220
                || on_b_b <= on_f_b + 0.25
                || off_f_b <= on_f_b + 0.07
                || (on_b_b - on_f_b) <= (off_b_b - off_f_b) + 0.08
            {
                gaps.push(format!(
                    "live_356_blow_rate_failed:off_f={ofbl}/{ofbn}({off_f_b:.3}),off_b={obbl}/{obbn}({off_b_b:.3}),on_f={nfbl}/{nfbn}({on_f_b:.3}),on_b={nbbl}/{nbbn}({on_b_b:.3}),unres={blow_unresolved}"
                ));
            }
            format!(
                "356 crit(off f={off_f_c:.2}/b={off_b_c:.2}, on f={on_f_c:.2}/b={on_b_c:.2}) blow(off f={off_f_b:.2}/b={off_b_b:.2}, on f={on_f_b:.2}/b={on_b_b:.2}, unres={blow_unresolved})"
            )
        }
        res => {
            gaps.push(format!("live_356_setup_failed:{res:?}"));
            "356=err".to_string()
        }
    }
}

fn check_new_1_7_curse_of_disease(
    game_port: u16,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let map = load_active_skills_map(data_dir).map_err(fail_msg)?;
    let _cod = map.get(&1269).ok_or_else(|| fail_ev("Curse of Disease (1269) missing", "active.json"))?;
    let rule = resolve_rule(1269, 1, "Curse of Disease", 80.0, 120_000.0, true, 600.0);
    let has_gain_hp_mul = rule
        .stats
        .iter()
        .any(|(k, v)| k == "gainHpMul" && matches!(v, StatValue::Num(n) if (*n - 0.5).abs() < 1e-6));
    let has_wrong_reg_hp = rule.stats.iter().any(|(k, _)| k == "regHp");
    if !has_gain_hp_mul || has_wrong_reg_hp {
        gaps.push(format!("resolve_rule_1269_wrong_stats={:?}", rule.stats));
    }

    // Live TCP: Bishop (16, Lv60) heals damaged target -> baseline gain;
    // Necromancer (13, Lv74) applies Curse of Disease (1269) -> active heal halved (~50%), passive regen NOT halved!
    let (mut tgt, _) = login_or_create_char(game_port, "headless_cod_t", "HeadlessCodT", 0, timeout)
        .map_err(fail_msg)?;
    let (mut healer, _) = login_or_create_char(game_port, "headless_cod_h", "HeadlessCodH", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut necro, _) = login_or_create_char(game_port, "headless_cod_n", "HeadlessCodN", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let live_res: Result<(), String> = (|| {
        let tgt_id = tgt.actor_id().ok_or("missing tgt actor_id")?;
        admin_set_level(&mut tgt, 60, timeout)?;
        admin_set_level(&mut healer, 20, timeout)?;
        admin_change_class(&mut healer, CLERIC_CLASS_ID, timeout)?;
        admin_set_level(&mut healer, 60, timeout)?;
        admin_change_class(&mut healer, 16, timeout)?;
        admin_set_level(&mut necro, 20, timeout)?;
        admin_change_class(&mut necro, WIZARD_CLASS_ID, timeout)?;
        admin_set_level(&mut necro, 74, timeout)?;
        admin_change_class(&mut necro, 13, timeout)?;
        admin_teleport_and_appear(&mut tgt, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut healer, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut necro, OPEN_SPOT.0 - 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        // Damage tgt with gentle Wind Strike (1177) casts using D-grade Sword of Revolution (129,
        // moderate mAtk ~47 -> strips CP and drops ~400-700 HP safely without one-shotting on a crit)
        // before equipping A-grade Sword of Miracles (151) + BSSP for Curse of Disease (1269).
        admin_give_adena(&mut necro, "HeadlessCodN", 50_000_000, timeout)?;
        let d_wpn_obj = admin_shop_buy(&mut necro, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)?
            .into_iter()
            .find(|i| i.item_id == SWORD_OF_REVOLUTION_ID)
            .map(|i| i.object_id)
            .ok_or("Sword of Revolution (129) missing from inventory after buy")?;
        necro.use_item(d_wpn_obj)?;
        necro.pump(Duration::from_millis(120));
        let ui_t0 = latest_user_info_for(&tgt, tgt_id, 0).ok_or("missing initial tgt UserInfo")?;
        let max_hp = ui_t0.max_hp;
        select_target(&mut necro, tgt_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        for attempt in 0..5 {
            let cur_hp = latest_actor_hp(&tgt, tgt_id, 0).unwrap_or(max_hp as u32);
            if cur_hp == 0 {
                return Err(format!(
                    "tgt_died_during_cod_damage_setup(attempt={attempt}, max_hp={max_hp}, ui_hp={})",
                    ui_t0.hp
                ));
            }
            if i64::from(max_hp) - i64::from(cur_hp) >= 450 {
                break;
            }
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(6200));
            }
            let seq_n = necro.next_seq();
            let _ = necro.skill_use(1177, true, false);
            let _ = necro.wait_packet(seq_n, Duration::from_secs(7), |p| p.opcode == Some(0x76));
            tgt.pump(Duration::from_millis(900));
        }
        let _ = stop_auto_attack(&mut necro, OPEN_SPOT);
        if latest_actor_hp(&tgt, tgt_id, 0).unwrap_or(0) == 0 {
            return Err("tgt_died_before_cod_baseline_heal".to_string());
        }
        let necro_bssp = equip_mage_weapon_and_bssp(&mut necro, "HeadlessCodN", 20, timeout)?;
        // Measure exact single-tick passive regen (phase-locked to two consecutive 0x0e HP increases
        // so 1-tick vs 2-tick window aliasing can never skew base vs cursed comparison).
        let measure_regen_tick = |cli: &mut C4WireClient| -> i64 {
            let wait_next_inc = |c: &mut C4WireClient, start_hp: u32| -> Option<u32> {
                let seq = c.next_seq();
                let _ = c.wait_packet(seq, Duration::from_secs(5), |p| {
                    p.opcode == Some(0x0e)
                        && decode_status_update(&p.body).is_ok_and(|su| {
                            su.object_id == tgt_id
                                && su.attrs.iter().any(|&(a, v)| a == 0x09 && v > start_hp)
                        })
                });
                latest_actor_hp(c, tgt_id, seq).filter(|&h| h > start_hp)
            };
            let h_init = latest_actor_hp(cli, tgt_id, 0).unwrap_or(0);
            let Some(h_sync) = wait_next_inc(cli, h_init) else {
                return 0;
            };
            let Some(h_next) = wait_next_inc(cli, h_sync) else {
                return 0;
            };
            i64::from(h_next) - i64::from(h_sync)
        };
        let regen_base = measure_regen_tick(&mut tgt);

        // Measure baseline active Battle Heal (1015) HP gain (0x76 fires 400ms before land_at_ms -> pump 900ms + wait 0x0e).
        select_target(&mut healer, tgt_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let hp_h0 = latest_actor_hp(&tgt, tgt_id, 0).ok_or("missing hp before base heal")?;
        let seq_h0 = tgt.next_seq();
        let seq_h0_c = healer.next_seq();
        healer.skill_use(1015, false, false)?;
        let _ = healer.wait_packet(seq_h0_c, Duration::from_secs(6), |p| p.opcode == Some(0x76));
        let _ = tgt.wait_packet(seq_h0, Duration::from_secs(2), |p| p.opcode == Some(0x0e));
        tgt.pump(Duration::from_millis(900));
        let hp_h1 = latest_actor_hp(&tgt, tgt_id, seq_h0)
            .or_else(|| latest_actor_hp(&tgt, tgt_id, 0))
            .ok_or("missing hp after base heal")?;
        let heal_base = i64::from(hp_h1) - i64::from(hp_h0);
        if heal_base < 40 {
            gaps.push(format!("baseline_heal_1015_too_small({heal_base}, {hp_h0}->{hp_h1})"));
            return Ok(());
        }

        // Apply Curse of Disease (1269, hitTime=4s, reuse=15s) with Sword of Miracles + BSSP until active in 0x7f.
        // Re-select target because stop_auto_attack cleared necro's target above.
        select_target(&mut necro, tgt_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut cursed = false;
        for attempt in 0..6 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(11_500));
            }
            if let Some(obj) = necro_bssp {
                let _ = necro.use_item(obj);
            }
            let seq_c = tgt.next_seq();
            let seq_c_n = necro.next_seq();
            necro.skill_use(1269, true, false)?;
            let _ = necro.wait_packet(seq_c_n, Duration::from_secs(7), |p| p.opcode == Some(0x76));
            tgt.pump(Duration::from_millis(900));
            if latest_abnormal_entries(&tgt, seq_c).iter().any(|(sid, _, _)| *sid == 1269) {
                cursed = true;
                break;
            }
        }
        if !cursed {
            gaps.push("curse_of_disease_1269_never_landed_live".to_string());
            return Ok(());
        }
        // Re-damage slightly using D-grade Sword of Revolution (129) so a magic crit cannot
        // one-shot tgt while ensuring tgt stays well below maxHp for both regen and cursed heal.
        necro.use_item(d_wpn_obj)?;
        necro.pump(Duration::from_millis(120));
        for redmg_try in 0..2 {
            let hp_now = latest_actor_hp(&tgt, tgt_id, 0).unwrap_or(max_hp as u32);
            if hp_now == 0 {
                return Err("tgt_died_during_cod_redamage".to_string());
            }
            if i64::from(max_hp) - i64::from(hp_now) >= 250 {
                break;
            }
            if redmg_try > 0 {
                std::thread::sleep(Duration::from_millis(6200));
            }
            let seq_redmg = necro.next_seq();
            necro.skill_use(1177, true, false)?;
            let _ = necro.wait_packet(seq_redmg, Duration::from_secs(7), |p| p.opcode == Some(0x76));
            tgt.pump(Duration::from_millis(900));
        }
        let hp_post_redmg = latest_actor_hp(&tgt, tgt_id, 0).unwrap_or(0);
        if hp_post_redmg == 0 {
            return Err("tgt_died_before_cod_cursed_regen".to_string());
        }
        if i64::from(max_hp) - i64::from(hp_post_redmg) < 100 {
            gaps.push(format!(
                "tgt_not_damaged_enough_before_cursed_regen(hp={hp_post_redmg}, max_hp={max_hp})"
            ));
        }
        // Passive regen under Curse of Disease must NOT be halved (phase-locked single regen tick).
        let regen_cursed = measure_regen_tick(&mut tgt);
        if regen_base <= 3 {
            gaps.push(format!(
                "baseline_passive_regen_not_observed(base={regen_base},cursed={regen_cursed})"
            ));
        } else if (regen_cursed as f64) < (regen_base as f64) * 0.7 {
            gaps.push(format!(
                "curse_of_disease_halved_passive_regen(base={regen_base},cursed={regen_cursed})"
            ));
        }

        // Active heal under Curse of Disease MUST be halved (~0.5x).
        let hp_ch0 = latest_actor_hp(&tgt, tgt_id, 0).ok_or("missing hp before cursed heal")?;
        let seq_ch = tgt.next_seq();
        let seq_ch_c = healer.next_seq();
        healer.skill_use(1015, false, false)?;
        let _ = healer.wait_packet(seq_ch_c, Duration::from_secs(6), |p| p.opcode == Some(0x76));
        let _ = tgt.wait_packet(seq_ch, Duration::from_secs(2), |p| p.opcode == Some(0x0e));
        tgt.pump(Duration::from_millis(900));
        let hp_ch1 = latest_actor_hp(&tgt, tgt_id, seq_ch)
            .or_else(|| latest_actor_hp(&tgt, tgt_id, 0))
            .ok_or("missing hp after cursed heal")?;
        let heal_cursed = i64::from(hp_ch1) - i64::from(hp_ch0);
        let ratio = (heal_cursed as f64) / (heal_base as f64);
        if !(0.35..=0.65).contains(&ratio) {
            gaps.push(format!(
                "curse_of_disease_heal_ratio={ratio:.2} out of [0.35,0.65] (base={heal_base},cursed={heal_cursed})"
            ));
        }
        Ok(())
    })();
    tgt.logout_graceful(Duration::from_secs(2));
    healer.logout_graceful(Duration::from_secs(2));
    necro.logout_graceful(Duration::from_secs(2));
    if let Err(e) = live_res {
        gaps.push(format!("live_curse_of_disease_err: {e}"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "Curse of Disease (1269) heal halving vs passive regen gap",
            gaps.join("; "),
        ));
    }
    Ok("Curse of Disease (1269) halves active heal without halving passive regen (core + live TCP)".to_string())
}

fn check_new_1_8_operators_and_territory(
    game_port: u16,
    _data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const BLADE_DANCER_CLASS_ID: i32 = 34;
    const TYRANT_CLASS_ID: i32 = 48;
    const SABER_DUAL_ID: i32 = 2516;
    const NIGHTMARE_SHIELD_ID: i32 = 2498;
    const ABNORMAL_PETRIFICATION: u32 = 0x800;

    let mut gaps = Vec::new();
    // Iron Body (295) areaDamageMul=0.6 (p_area_damage; avoids double-applying with fallMul) & 4139 fire aura rule check.
    let iron = resolve_rule(295, 1, "Iron Body", 0.0, 0.0, false, -1.0);
    if !iron.stats.iter().any(|(k, v)| k == "areaDamageMul" && matches!(v, StatValue::Num(n) if (*n - 0.6).abs() < 1e-6)) {
        gaps.push("iron_body_295_missing_area_damage_mul_0_6".to_string());
    }
    let s4139 = resolve_rule(4139, 1, "Area Fire", 0.0, 0.0, true, 150.0);
    if s4139.skill_type != "damage" || s4139.source_target.as_deref() != Some("aura") {
        gaps.push(format!("skill_4139_rule_mismatch(type={}, src={:?})", s4139.skill_type, s4139.source_target));
    }

    // 1. Medusa (367) live: requires dual swords, applies 0x800 petrification, blocks damage!
    let (mut bd, _) = login_or_create_char(game_port, "headless_op1", "HeadlessOp1", 31, timeout)
        .map_err(fail_msg)?;
    let medusa_res: Result<String, String> = (|| {
        admin_set_level(&mut bd, 77, timeout)?;
        admin_change_class(&mut bd, 32, timeout)?;
        admin_change_class(&mut bd, BLADE_DANCER_CLASS_ID, timeout)?;
        admin_change_class(&mut bd, 107, timeout)?;
        admin_give_adena(&mut bd, "HeadlessOp1", 5_000_000, timeout)?;
        admin_teleport_and_appear(&mut bd, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let mob = wait_for_mob(&mut bd, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        admin_teleport_and_appear(&mut bd, mob.x + 25, mob.y, mob.z, timeout)?;
        select_target(&mut bd, mob.object_id, mob.x, mob.y, mob.z, timeout).map_err(|e| format!("medusa_pre_select: {e}"))?;

        // Negative control: Medusa without dual swords rejected.
        let seq_neg = bd.next_seq();
        bd.skill_use(367, false, false)?;
        let neg_ok = bd.wait_packet(seq_neg, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_ok();
        if !neg_ok {
            gaps.push("medusa_367_without_dual_swords_not_rejected".to_string());
        }

        // Positive control: equip dual swords + D soulshots, refresh a live mob
        // immediately before casting (avoiding stale coords/patrol drift), and
        // allow fresh BD fallback attempts to rule out Medusa 367's base 40%
        // (76.5% raw / 84.4% SS-boosted) resist roll at Lv77 vs Lv16.
        let equip_medusa_kit = |client: &mut C4WireClient| -> Result<(), String> {
            let _ = buy_and_equip_item(client, "weapon-d", SABER_DUAL_ID, timeout)?;
            let _ = admin_shop_buy(client, "supply-soulshots", 1463, 20, timeout)?;
            client.auto_soulshot(1463, true)?;
            Ok(())
        };
        let cast_medusa_and_wait = |client: &mut C4WireClient, target_oid: i32| -> Result<(bool, String), String> {
            let seq_m = client.next_seq();
            client.skill_use(367, false, false)?;
            let msu_ok = client
                .wait_packet(seq_m, timeout.max(Duration::from_secs(6)), |p| {
                    p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 367)
                })
                .is_ok();
            if !msu_ok {
                return Ok((false, "no_msu_0x48".to_string()));
            }
            let deadline = Instant::now() + Duration::from_secs(7);
            let mut last_mask: Option<u32> = None;
            let mut saw_resist = false;
            while Instant::now() < deadline {
                let _ = client.poll_packet(Duration::from_millis(100));
                for p in client.packets_from(seq_m) {
                    if p.opcode == Some(0x16) {
                        if let Ok((oid, mask)) = decode_npc_abnormal_mask(&p.body) {
                            if oid == target_oid {
                                last_mask = Some(mask);
                                if (mask & ABNORMAL_PETRIFICATION) != 0 {
                                    return Ok((true, format!("mask=0x{mask:x}")));
                                }
                            }
                        }
                    } else if p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|sm| sm.message_id == 158)
                    {
                        saw_resist = true;
                    }
                }
            }
            Ok((false, format!("saw_resist={saw_resist} last_mask={last_mask:?}")))
        };
        let verify_petrified_immunity = |client: &mut C4WireClient, target_oid: i32, tx: i32, ty: i32, tz: i32| -> Result<bool, String> {
            let actor_id = client.actor_id().ok_or("missing bd actor_id for petrify immunity")?;
            let seq_hit = client.next_seq();
            let _ = client.attack(target_oid, tx, ty, tz, false);
            client.pump(Duration::from_millis(1800));
            let _ = stop_auto_attack(client, (tx + 25, ty, tz));
            let swung = client.packets_from(seq_hit).any(|p| {
                p.opcode == Some(0x05)
                    && decode_attack_packet(&p.body).is_ok_and(|atk| {
                        atk.attacker_id == actor_id && atk.hits.iter().any(|&(tid, _, _)| tid == target_oid)
                    })
            });
            if !swung {
                return Err("medusa_petrified_immunity_swing_not_observed".to_string());
            }
            Ok(client.packets_from(seq_hit).any(|p| {
                p.opcode == Some(0x0e)
                    && decode_status_update(&p.body)
                        .is_ok_and(|su| su.object_id == target_oid && su.attrs.iter().any(|&(a, _)| a == 0x09))
            }))
        };
        equip_medusa_kit(&mut bd)?;
        let mob1 = wait_for_mob(&mut bd, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        admin_teleport_and_appear(&mut bd, mob1.x + 25, mob1.y, mob1.z, timeout)?;
        let (mut petrified, diag1) = cast_medusa_and_wait(&mut bd, mob1.object_id)?;
        let mut attempt_diags = vec![format!("try1({}):{diag1}", mob1.object_id)];
        if petrified {
            if verify_petrified_immunity(&mut bd, mob1.object_id, mob1.x, mob1.y, mob1.z)? {
                gaps.push("petrified_mob_took_hp_damage_instead_of_immunity".to_string());
            }
        } else {
            for idx in 2..=6 {
                let acct = format!("headless_op1_{idx}");
                let ch = format!("HeadlessOp1{idx}");
                let (mut bd2, _) = login_or_create_char(game_port, &acct, &ch, 31, timeout)?;
                let try_res: Result<(bool, String), String> = (|| {
                    admin_set_level(&mut bd2, 77, timeout)?;
                    admin_change_class(&mut bd2, 32, timeout)?;
                    admin_change_class(&mut bd2, BLADE_DANCER_CLASS_ID, timeout)?;
                    admin_change_class(&mut bd2, 107, timeout)?;
                    admin_give_adena(&mut bd2, &ch, 5_000_000, timeout)?;
                    equip_medusa_kit(&mut bd2)?;
                    admin_teleport_and_appear(&mut bd2, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
                    let mob_n = wait_for_mob(&mut bd2, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
                    admin_teleport_and_appear(&mut bd2, mob_n.x + 25, mob_n.y, mob_n.z, timeout)?;
                    let (ok, diag) = cast_medusa_and_wait(&mut bd2, mob_n.object_id)?;
                    if ok && verify_petrified_immunity(&mut bd2, mob_n.object_id, mob_n.x, mob_n.y, mob_n.z)? {
                        gaps.push("petrified_mob_took_hp_damage_instead_of_immunity".to_string());
                    }
                    Ok((ok, format!("try{idx}({}):{diag}", mob_n.object_id)))
                })();
                bd2.logout_graceful(Duration::from_secs(1));
                let (ok, diag) = try_res?;
                attempt_diags.push(diag);
                if ok {
                    petrified = true;
                    break;
                }
            }
        }
        if !petrified {
            gaps.push(format!("medusa_367_did_not_set_petrification_mask_0x800({})", attempt_diags.join(", ")));
        }
        Ok("medusa_ok".to_string())
    })();
    bd.logout_graceful(Duration::from_secs(2));
    medusa_res.map_err(fail_msg)?;

    // 2. Fear (1092), Madness (1105), Curse Discord (1163), and Escape/Return (1050)
    let (mut wz, _) = login_or_create_char(game_port, "headless_op2", "HeadlessOp2", 49, timeout)
        .map_err(fail_msg)?;
    let (mut nec, _) = login_or_create_char(game_port, "headless_op2n", "HeadlessOp2n", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut dummy, _) = login_or_create_char(game_port, "headless_op2d", "HeadlessOp2d", 0, timeout)
        .map_err(fail_msg)?;
    let wz_res: Result<i32, String> = (|| {
        admin_set_level(&mut wz, 40, timeout)?;
        admin_change_class(&mut wz, 50, timeout)?;
        admin_change_class(&mut wz, 51, timeout)?; // Overlord: Fear 1092 + Madness 1105
        admin_full_buff(&mut wz, timeout)?;
        admin_set_level(&mut nec, 40, timeout)?;
        admin_change_class(&mut nec, WIZARD_CLASS_ID, timeout)?;
        admin_change_class(&mut nec, 13, timeout)?; // Necromancer: Curse Discord 1163
        admin_full_buff(&mut nec, timeout)?;
        admin_teleport_and_appear(&mut wz, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut nec, YOUNG_KELTIR_SPOT.0 + 20, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut dummy, YOUNG_KELTIR_SPOT.0 + 40, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
        let dummy_id = dummy.actor_id().ok_or("missing dummy actor_id")?;
        wz.pump(Duration::from_millis(450));
        nec.pump(Duration::from_millis(450));

        // 2a. Negative control: Madness (1105) & Discord (1163) reject player target!
        select_target(&mut wz, dummy_id, YOUNG_KELTIR_SPOT.0 + 40, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).map_err(|e| format!("madness_player_select: {e}"))?;
        let seq_p1105 = wz.next_seq();
        wz.skill_use(1105, true, false)?;
        if wz.wait_packet(seq_p1105, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("confusion_skill_1105_not_rejected_on_player".to_string());
        }
        select_target(&mut nec, dummy_id, YOUNG_KELTIR_SPOT.0 + 40, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout).map_err(|e| format!("discord_player_select: {e}"))?;
        let seq_p1163 = nec.next_seq();
        nec.skill_use(1163, true, false)?;
        if nec.wait_packet(seq_p1163, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("confusion_skill_1163_not_rejected_on_player".to_string());
        }
        // 2a-pos. Madness (1105) & Curse Discord (1163) positive controls:
        // verify each debuff lands on a live Young Keltir and makes it chase (0x60 MoveToPawn)
        // or Attack (0x05) a DIFFERENT mob (never the caster).
        let cast_confusion_retarget = |caster: &mut C4WireClient, skill_id: i32, spot: (i32, i32, i32), excl: &mut std::collections::HashSet<i32>, label: &str| -> Result<(bool, String), String> {
            let caster_id = caster.actor_id().ok_or("missing caster actor_id for confusion")?;
            admin_teleport_and_appear(caster, spot.0, spot.1, spot.2, timeout)?;
            let cmob = wait_for_mob(caster, YOUNG_KELTIR_ID, true, excl, 1200.0, timeout)?;
            excl.insert(cmob.object_id);
            admin_teleport_and_appear(caster, cmob.x + 70, cmob.y, cmob.z, timeout)?;
            select_target(caster, cmob.object_id, cmob.x, cmob.y, cmob.z, timeout)
                .map_err(|e| format!("{label}_mob_select: {e}"))?;
            let mut diags = Vec::new();
            let seq_c = caster.next_seq();
            caster.skill_use(skill_id, false, false)?;
            let msu_ok = caster
                .wait_packet(seq_c, Duration::from_secs(5), |p| {
                    p.opcode == Some(0x48)
                        && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == skill_id)
                })
                .is_ok();
            if !msu_ok {
                return Ok((false, format!("no_0x48:mob={}", cmob.object_id)));
            }
            let deadline = Instant::now() + Duration::from_secs(14);
            let mut resisted = false;
            let mut saw_76 = false;
            let mut seen_60 = Vec::new();
            let mut seen_05 = Vec::new();
            while Instant::now() < deadline {
                let _ = caster.poll_packet(Duration::from_millis(120));
                for p in caster.packets_from(seq_c) {
                    if p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, caster_id, skill_id) {
                        saw_76 = true;
                    } else if p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|sm| sm.message_id == 158)
                    {
                        resisted = true;
                    } else if p.opcode == Some(0x60) && p.body.len() >= 9 {
                        let src = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                        let dst = i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                        if src == cmob.object_id {
                            if !seen_60.contains(&dst) {
                                seen_60.push(dst);
                            }
                            if dst != caster_id && dst != cmob.object_id {
                                return Ok((true, format!("0x60:{src}->{dst}")));
                            }
                        }
                    } else if p.opcode == Some(0x05) {
                        if let Ok(atk) = decode_attack_packet(&p.body) {
                            if atk.attacker_id == cmob.object_id {
                                for &(tid, _, _) in &atk.hits {
                                    if !seen_05.contains(&tid) {
                                        seen_05.push(tid);
                                    }
                                    if tid != caster_id && tid != cmob.object_id {
                                        return Ok((true, format!("0x05:{}->{tid}", atk.attacker_id)));
                                    }
                                }
                            }
                        }
                    }
                }
                if resisted {
                    break;
                }
            }
            diags.push(format!("mob={},caster={caster_id},saw_76={saw_76},resist={resisted},60={seen_60:?},05={seen_05:?}", cmob.object_id));
            Ok((false, diags.join(",")))
        };
        // Use dense Young Keltir spawn pairs (285u and 335u apart, well within the 600u confusion radius).
        const KELTIR_PAIR_MAD: (i32, i32, i32) = (-74_250, 256_558, -3_120);
        const KELTIR_PAIR_DISC: (i32, i32, i32) = (-73_186, 254_866, -3_280);
        let mut conf_excl = std::collections::HashSet::new();
        let (mut mad_ok, mut mad_diag) = cast_confusion_retarget(&mut wz, 1105, KELTIR_PAIR_MAD, &mut conf_excl, "madness")?;
        if !mad_ok {
            let mut mad_diags = vec![format!("try1:{mad_diag}")];
            for idx in 2..=3 {
                let acct = format!("headless_om{idx}");
                let ch = format!("HeadlessOm{idx}");
                let (mut wz2, _) = login_or_create_char(game_port, &acct, &ch, 49, timeout)?;
                let tr: Result<(bool, String), String> = (|| {
                    admin_set_level(&mut wz2, 40, timeout)?;
                    admin_change_class(&mut wz2, 50, timeout)?;
                    admin_change_class(&mut wz2, 51, timeout)?;
                    admin_full_buff(&mut wz2, timeout)?;
                    let mut empty = std::collections::HashSet::new();
                    cast_confusion_retarget(&mut wz2, 1105, KELTIR_PAIR_MAD, &mut empty, "madness")
                })();
                wz2.logout_graceful(Duration::from_secs(1));
                let (ok, d) = tr?;
                mad_diags.push(format!("try{idx}:{d}"));
                if ok {
                    mad_ok = true;
                    break;
                }
            }
            mad_diag = mad_diags.join("; ");
        }
        if !mad_ok {
            gaps.push(format!("madness_1105_did_not_retarget_mob_to_other_npc({mad_diag})"));
        }
        let mut disc_excl = std::collections::HashSet::new();
        let (mut disc_ok, mut disc_diag) = cast_confusion_retarget(&mut nec, 1163, KELTIR_PAIR_DISC, &mut disc_excl, "discord")?;
        if !disc_ok {
            let mut disc_diags = vec![format!("try1:{disc_diag}")];
            for idx in 2..=3 {
                let acct = format!("headless_od{idx}");
                let ch = format!("HeadlessOd{idx}");
                let (mut nec2, _) = login_or_create_char(game_port, &acct, &ch, HUMAN_MYSTIC_CLASS_ID, timeout)?;
                let tr: Result<(bool, String), String> = (|| {
                    admin_set_level(&mut nec2, 40, timeout)?;
                    admin_change_class(&mut nec2, WIZARD_CLASS_ID, timeout)?;
                    admin_change_class(&mut nec2, 13, timeout)?;
                    admin_full_buff(&mut nec2, timeout)?;
                    let mut empty = std::collections::HashSet::new();
                    cast_confusion_retarget(&mut nec2, 1163, KELTIR_PAIR_DISC, &mut empty, "discord")
                })();
                nec2.logout_graceful(Duration::from_secs(1));
                let (ok, d) = tr?;
                disc_diags.push(format!("try{idx}:{d}"));
                if ok {
                    disc_ok = true;
                    break;
                }
            }
            disc_diag = disc_diags.join("; ");
        }
        if !disc_ok {
            gaps.push(format!("discord_1163_did_not_retarget_mob_to_other_npc({disc_diag})"));
        }
        // Return wz to YOUNG_KELTIR_SPOT for Fear (1092).
        admin_teleport_and_appear(&mut wz, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
        nec.logout_graceful(Duration::from_secs(1));

        // 2b. Fear (1092) positive control: mob flees away (MoveToLocation 0x01 filtered by exact mob.object_id)!
        let mob = wait_for_mob(&mut wz, YOUNG_KELTIR_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        let fear_mob_id = mob.object_id;
        admin_teleport_and_appear(&mut wz, mob.x + 80, mob.y, mob.z, timeout)?;
        let start_dist = dist_2d(mob.x, mob.y, mob.x + 80, mob.y);
        select_target(&mut wz, mob.object_id, mob.x, mob.y, mob.z, timeout).map_err(|e| format!("fear_mob_select: {e}"))?;
        let mut fled = false;
        for _attempt in 0..4 {
            let seq_f = wz.next_seq();
            wz.skill_use(1092, false, false)?;
            let _ = wz.wait_packet(seq_f, Duration::from_secs(5), |p| {
                p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1092)
            });
            let deadline = Instant::now() + Duration::from_secs(6);
            while Instant::now() < deadline {
                let _ = wz.poll_packet(Duration::from_millis(120));
                for p in wz.packets_from(seq_f) {
                    if p.opcode == Some(0x01) && p.body.len() >= 29 {
                        let oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                        if oid == mob.object_id {
                            let to_x = i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                            let to_y = i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]);
                            let end_dist = dist_2d(to_x, to_y, mob.x + 80, mob.y);
                            if end_dist > start_dist + 40.0 {
                                fled = true;
                                break;
                            }
                        }
                    }
                }
                if fled { break; }
            }
            if fled { break; }
        }
        if !fled {
            gaps.push("fear_1092_did_not_emit_away_move_to_location".to_string());
        }

        // 2c. Escape/Return (1050): Lv56 Prophet (17) knows Return Lv2 (hitTime 1500ms).
        let (mut pp, _) = login_or_create_char(game_port, "headless_op2p", "HeadlessOp2p", HUMAN_MYSTIC_CLASS_ID, timeout)?;
        let ret_res: Result<(), String> = (|| {
            admin_set_level(&mut pp, 56, timeout)?;
            admin_change_class(&mut pp, CLERIC_CLASS_ID, timeout)?;
            admin_change_class(&mut pp, 17, timeout)?; // Prophet: Return 1050 Lv2
            admin_teleport_and_appear(&mut pp, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            let seq_ret = pp.next_seq();
            pp.skill_use(1050, false, false)?;
            let _ = pp.wait_packet(seq_ret, Duration::from_secs(4), |p| {
                p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1050)
            });
            let pp_id = pp.actor_id().ok_or("missing pp actor_id")?;
            let tp_pkt = pp.wait_packet(seq_ret, Duration::from_secs(8), |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|tp| {
                        tp.target_id == pp_id
                            && dist_2d(tp.x, tp.y, OPEN_SPOT.0, OPEN_SPOT.1) > 2000.0
                    })
            });
            if tp_pkt.is_err() {
                gaps.push("return_1050_did_not_teleport_to_town".to_string());
            }
            admin_give_adena(&mut pp, "HeadlessOp2p", 10_000, timeout)?;
            pp.private_store_manage_buy()?;
            pp.pump(Duration::from_millis(150));
            pp.set_private_store_list_buy(&[(17, 0, 1, 10)])?;
            pp.set_private_store_msg_buy("test")?;
            pp.pump(Duration::from_millis(150));
            let seq_ps = pp.next_seq();
            pp.skill_use(1050, false, false)?;
            let ps_blocked = pp
                .wait_packet(seq_ps, Duration::from_secs(2), |p| {
                    p.opcode == Some(0x25)
                        || (p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("cannot")))
                })
                .is_ok();
            let _ = pp.private_store_quit_buy();
            if !ps_blocked {
                gaps.push("return_1050_in_private_store_not_refused".to_string());
            }
            Ok(())
        })();
        pp.logout_graceful(Duration::from_secs(1));
        ret_res?;
        Ok(fear_mob_id)
    })();
    dummy.logout_graceful(Duration::from_secs(2));
    wz.logout_graceful(Duration::from_secs(2));
    let fear_mob_id = wz_res.map_err(fail_msg)?;

    // 3. Vengeance (368): requires shield, adds +5400 P.Def & +4050 M.Def, blocks movement.
    let (mut da, _) = login_or_create_char(game_port, "headless_op3", "HeadlessOp3", 0, timeout)
        .map_err(fail_msg)?;
    let v_res: Result<String, String> = (|| {
        admin_set_level(&mut da, 77, timeout)?;
        admin_change_class(&mut da, KNIGHT_CLASS_ID, timeout)?;
        admin_change_class(&mut da, DARK_AVENGER_CLASS_ID, timeout)?;
        admin_change_class(&mut da, 91, timeout)?; // Hell Knight: Vengeance 368
        admin_give_adena(&mut da, "HeadlessOp3", 5_000_000, timeout)?;
        let da_id = da.actor_id().ok_or("missing da actor_id")?;

        let seq_ns = da.next_seq();
        da.skill_use(368, false, false)?;
        if da.wait_packet(seq_ns, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("vengeance_368_without_shield_not_rejected".to_string());
        }
        let _ = buy_and_equip_item(&mut da, "armor-a", NIGHTMARE_SHIELD_ID, timeout)?;
        admin_teleport_and_appear(&mut da, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
        let mut v_excl = std::collections::HashSet::new();
        v_excl.insert(fear_mob_id);
        let mob_v = wait_for_mob(&mut da, YOUNG_KELTIR_ID, true, &v_excl, 3500.0, timeout)?;
        admin_teleport_and_appear(&mut da, mob_v.x + 5, mob_v.y, mob_v.z, timeout)?;
        let ui_before = latest_user_info_for(&da, da_id, 0).ok_or("missing da UserInfo before 368")?;
        let seq_v = da.next_seq();
        da.skill_use(368, false, false)?;
        let _ = da.wait_packet(seq_v, Duration::from_secs(3), |p| {
            p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 368)
        }).map_err(|e| format!("Vengeance 368 cast not accepted: {e}"))?;
        let ui_after_pkt = da
            .wait_packet(seq_v, Duration::from_secs(5), |p| {
                p.opcode == Some(0x04)
                    && decode_user_info(&p.body)
                        .is_ok_and(|ui| ui.actor_id == da_id && ui.p_def >= ui_before.p_def + 5000)
            })
            .map_err(|e| format!("missing da UserInfo with Vengeance 368 P.Def bonus: {e}"))?;
        let ui_after = decode_user_info(&ui_after_pkt.body).map_err(|e| format!("decode da UserInfo: {e}"))?;
        if ui_after.p_def - ui_before.p_def < 5000 || ui_after.m_def - ui_before.m_def < 3500 {
            gaps.push(format!(
                "vengeance_368_def_bonus_missing(pdef {}->{}, mdef {}->{})",
                ui_before.p_def, ui_after.p_def, ui_before.m_def, ui_after.m_def
            ));
        }
        let seq_mv = da.next_seq();
        let _ = da.move_to(ui_after.x + 200, ui_after.y, ui_after.z, ui_after.x, ui_after.y, ui_after.z);
        da.pump(Duration::from_millis(400));
        let moved = da.packets_from(seq_mv).any(|p| {
            p.opcode == Some(0x01) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == da_id
        });
        if moved {
            gaps.push("vengeance_368_did_not_immobilize_caster".to_string());
        }
        let aggro_deadline = Instant::now() + Duration::from_secs(10);
        let mut aggro_ok = false;
        while Instant::now() < aggro_deadline && !aggro_ok {
            let _ = da.poll_packet(Duration::from_millis(100));
            for p in da.packets_from(seq_v) {
                if p.opcode == Some(0x60) && p.body.len() >= 9 {
                    let src = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                    let dst = i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                    if src == mob_v.object_id && dst == da_id {
                        aggro_ok = true;
                        break;
                    }
                } else if p.opcode == Some(0x05)
                    && decode_attack_packet(&p.body).is_ok_and(|atk| {
                        atk.attacker_id == mob_v.object_id && atk.hits.iter().any(|&(tid, _, _)| tid == da_id)
                    })
                {
                    aggro_ok = true;
                    break;
                }
            }
        }
        if !aggro_ok {
            let detail: Vec<String> = da.packets_from(seq_v).filter_map(|p| {
                let op = p.opcode?;
                let oid = if p.body.len() >= 5 { i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) } else { -1 };
                if matches!(op, 0x05 | 0x2b | 0x2c | 0x2e | 0x60 | 0x01) {
                    let dst = if op == 0x60 && p.body.len() >= 9 { i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) } else { -1 };
                    Some(format!("0x{op:02x}(oid={oid},dst={dst})"))
                } else {
                    Some(format!("0x{op:02x}"))
                }
            }).collect();
            gaps.push(format!("vengeance_368_did_not_aggro_nearby_mob(mob={}, da={da_id}, detail={detail:?})", mob_v.object_id));
        }
        Ok("vengeance_ok".to_string())
    })();
    da.logout_graceful(Duration::from_secs(2));
    v_res.map_err(fail_msg)?;

    // 4. Seeds (1285 + 1286) -> Aura Symphony (1288)
    let (mut sorc, _) = login_or_create_char(game_port, "headless_op4", "HeadlessOp4", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut sps, _) = login_or_create_char(game_port, "headless_op4s", "HeadlessOp4s", 25, timeout)
        .map_err(fail_msg)?;
    let seed_res: Result<String, String> = (|| {
        admin_set_level(&mut sorc, 68, timeout)?;
        admin_change_class(&mut sorc, WIZARD_CLASS_ID, timeout)?;
        admin_change_class(&mut sorc, SORCERER_CLASS_ID, timeout)?;
        admin_full_buff(&mut sorc, timeout)?;
        equip_mage_weapon_and_bssp(&mut sorc, "HeadlessOp4", 20, timeout)?;
        admin_set_level(&mut sps, 68, timeout)?;
        admin_change_class(&mut sps, 26, timeout)?;
        admin_change_class(&mut sps, 27, timeout)?; // Spellsinger: Seed of Water 1286
        admin_full_buff(&mut sps, timeout)?;
        equip_mage_weapon_and_bssp(&mut sps, "HeadlessOp4s", 20, timeout)?;
        let sorc_id = sorc.actor_id().ok_or("missing sorc actor_id")?;
        admin_teleport_and_appear(&mut sorc, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let mob = wait_for_mob(&mut sorc, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        admin_teleport_and_appear(&mut sorc, mob.x + 150, mob.y, mob.z, timeout)?;
        admin_teleport_and_appear(&mut sps, mob.x + 190, mob.y, mob.z, timeout)?;
        sps.pump(Duration::from_millis(450));
        select_target(&mut sorc, mob.object_id, mob.x, mob.y, mob.z, timeout)?;

        // Negative control: 1288 with 0 seeds MUST be rejected.
        let seq_n1288 = sorc.next_seq();
        sorc.skill_use(1288, false, false)?;
        let refused_1288 = sorc.wait_packet(seq_n1288, Duration::from_secs(2), |p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("seed"))
        }).is_ok();
        if !refused_1288 {
            gaps.push("aura_symphony_1288_without_seeds_not_refused".to_string());
        }

        // Positive control: Sorcerer casts 1285 on self & Spellsinger casts 1286 on Sorcerer in parallel -> 1288 accepted!
        select_target(&mut sorc, sorc_id, mob.x + 150, mob.y, mob.z, timeout).map_err(|e| format!("seed_sorc_self_select: {e}"))?;
        select_target(&mut sps, sorc_id, mob.x + 150, mob.y, mob.z, timeout).map_err(|e| format!("seed_sps_sorc_select: {e}"))?;
        let seq_s1 = sorc.next_seq();
        let seq_s2 = sps.next_seq();
        sorc.skill_use(1285, false, false)?;
        sps.skill_use(1286, false, false)?;
        let _ = sps.wait_packet(seq_s2, Duration::from_secs(6), |p| {
            p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1286)
        });
        wait_for_effect(&mut sorc, seq_s1, 1285, Duration::from_secs(6))
            .map_err(|e| format!("Seed of Fire 1285 effect missing: {e}"))?;
        wait_for_effect(&mut sorc, seq_s1, 1286, Duration::from_secs(6))
            .map_err(|e| format!("Seed of Water 1286 effect missing: {e}"))?;
        select_target(&mut sorc, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
        let seq_p1288 = sorc.next_seq();
        sorc.skill_use(1288, false, false)?;
        if sorc.wait_packet(seq_p1288, Duration::from_secs(4), |p| {
            p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1288)
        }).is_err() {
            gaps.push("aura_symphony_1288_with_two_seeds_not_accepted".to_string());
        } else if sorc.wait_packet(seq_p1288, Duration::from_secs(6), |p| {
            p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, sorc_id, 1288)
        }).is_err() {
            gaps.push("aura_symphony_1288_did_not_launch".to_string());
        }
        Ok("seeds_ok".to_string())
    })();
    sps.logout_graceful(Duration::from_secs(1));
    sorc.logout_graceful(Duration::from_secs(2));
    seed_res.map_err(fail_msg)?;

    // 5. Energy Max: Sonic Focus (8, Gladiator) & Focus Force (50, Tyrant) — NO OOM early stop!
    let mut test_energy_max = |acct: &str, ch: &str, base_cls: i32, cls1: i32, cls2: i32, skill_id: i32, label: &str| -> Result<(), String> {
        let (mut c, _) = login_or_create_char(game_port, acct, ch, base_cls, timeout)?;
        let res = (|| {
            admin_set_level(&mut c, 20, timeout)?;
            admin_change_class(&mut c, cls1, timeout)?;
            admin_set_level(&mut c, 55, timeout)?;
            admin_change_class(&mut c, cls2, timeout)?;
            let aid = c.actor_id().ok_or("missing energy actor_id")?;
            let mut max_seen = 0i32;
            let mut rejected_at_max = false;
            for attempt in 0..8 {
                let mp = latest_actor_mp(&c, aid, 0).unwrap_or(999);
                if mp < 30 {
                    refill_mp_fixture(&mut c, aid, timeout)?;
                }
                let seq = c.next_seq();
                c.skill_use(skill_id, false, false)?;
                let accepted = c
                    .wait_packet(seq, Duration::from_millis(1500), |p| {
                        p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == skill_id)
                    })
                    .is_ok();
                if accepted {
                    c.pump(Duration::from_millis(1300));
                    for p in c.packets_from(seq) {
                        if p.opcode == Some(0xf3) {
                            if let Ok(arr) = decode_etc_status_update(&p.body) {
                                max_seen = max_seen.max(arr[0]);
                            }
                        }
                    }
                } else {
                    let oom = c.packets_from(seq).any(|p| {
                        p.opcode == Some(0x64)
                            && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 140)
                    });
                    if oom {
                        return Err(format!("{label} ({skill_id}) stopped early due to OOM at attempt {attempt}"));
                    }
                    rejected_at_max = true;
                    break;
                }
            }
            if max_seen < 4 {
                gaps.push(format!("{label}_{skill_id}_charges_did_not_climb(max={max_seen})"));
            }
            if !rejected_at_max {
                gaps.push(format!("{label}_{skill_id}_not_rejected_at_energy_max"));
            }
            Ok(())
        })();
        c.logout_graceful(Duration::from_secs(2));
        res
    };
    test_energy_max("headless_op5", "HeadlessOp5", 0, WARRIOR_CLASS_ID, GLADIATOR_CLASS_ID, 8, "sonic_focus").map_err(fail_msg)?;
    test_energy_max("headless_op6", "HeadlessOp6", 44, 47, TYRANT_CLASS_ID, 50, "focus_force").map_err(fail_msg)?;

    if !gaps.is_empty() {
        return Err(fail_ev(
            "operator skill live E2E parity gap",
            gaps.join("; "),
        ));
    }
    Ok("live Medusa 367, Fear 1092, Confusion 1105/1163, Vengeance 368, Seeds 1285/1286->1288, Energy Max 8/50, Return 1050, Iron Body 295 & 4139 verified".to_string())
}

fn check_new_1_9_resurrect_low_wit(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Positive control: WIT >= 20 increases 50% restore up to cap min(100, base+20)=70%.
    let high_wit = calc_resurrect_restore_pct(50.0, 25);
    // Negative control: WIT < 20 (e.g., fighter WIT=11) MUST restore strictly in (15%, 50%).
    let low_wit = calc_resurrect_restore_pct(50.0, 11);
    let mut gaps = Vec::new();
    if high_wit <= 50.0 || high_wit > 70.0 {
        gaps.push(format!("high_wit_restore={high_wit:.2}% out of (50, 70]"));
    }
    if !(15.0..50.0).contains(&low_wit) {
        gaps.push(format!(
            "low_wit_11_out_of_range: restore={low_wit:.2}% (expected strictly in (15.0, 50.0))"
        ));
    }
    // Canonical C4: caster WIT modifier applies to all `i_resurrection` scrolls
    // (2049/2062 scale below 100% at low WIT=11; 2179 uses effect power 200 so
    // WIT>=6 yields 100.0% while WIT=4 yields 92.0%; 2014 stays 0.0%; WIT=20 returns 100.0%).
    let scroll_wit11 = calc_resurrect_restore_pct(100.0, 11);
    let pet_wit11 = l2_cold_world_core::resurrect::pet_resurrect_recovery_percent(100.0, 11);
    for (sid, label, expected) in [
        (2049u32, "blessed_scroll_2049", scroll_wit11),
        (2062u32, "l2day_scroll_2062", scroll_wit11),
        (2179u32, "pet_scroll_2179", 100.0),
        (2014u32, "scroll_2014", 0.0),
    ] {
        match c4_resurrect_recovery_percent(sid, 1, 11) {
            Some(pct) if (pct - expected).abs() < 1e-6 => {}
            Some(pct) => gaps.push(format!("{label}_at_wit_11_returned_{pct:.2}%_expected_{expected:.2}%")),
            None => gaps.push(format!("{label}_returned_None")),
        }
    }
    if c4_resurrect_recovery_percent(2049, 1, 20) != Some(100.0) {
        gaps.push("blessed_scroll_2049_at_wit_20_must_be_100%".to_string());
    }
    let pet_2179_wit4 = c4_resurrect_recovery_percent(2179, 1, 4).unwrap_or(-1.0);
    let pet_2179_wit19 = c4_resurrect_recovery_percent(2179, 1, 19).unwrap_or(-1.0);
    let pet_200_wit4 = l2_cold_world_core::resurrect::pet_resurrect_recovery_percent(200.0, 4);
    let pet_200_wit19 = l2_cold_world_core::resurrect::pet_resurrect_recovery_percent(200.0, 19);
    if !(30.0..100.0).contains(&pet_wit11)
        || (pet_200_wit4 - 92.0).abs() > 1e-6
        || (pet_200_wit19 - 100.0).abs() > 1e-6
        || (pet_2179_wit4 - 92.0).abs() > 1e-6
        || (pet_2179_wit19 - 100.0).abs() > 1e-6
    {
        gaps.push(format!(
            "pet_resurrect_formula_mismatch(p100_wit11={pet_wit11:.2}%, p200_wit4={pet_200_wit4:.2}%, p200_wit19={pet_200_wit19:.2}%, s2179_wit4={pet_2179_wit4:.2}%, s2179_wit19={pet_2179_wit19:.2}%)"
        ));
    }

    // Live TCP: fresh Lv10 victim dies to Gora Werewolf -> Lv40 Shillien Oracle (38->42, base WIT=19 < 20)
    // casts Resurrection (1016 lv2, base_power=20%) -> accept ConfirmDlg (0xed) via 0xc5 ->
    // assert Revive (0x07) AND restored EXP matches calc_resurrect_restore_pct(20%, 19) = 19%!
    let (mut victim, _) = login_or_create_char(game_port, "headless_lw_v", "HeadlessLwV", 0, timeout)
        .map_err(fail_msg)?;
    let (mut so, _) = login_or_create_char(game_port, "headless_lw_c", "HeadlessLwC", 38, timeout)
        .map_err(fail_msg)?;
    let live_res: Result<(), String> = (|| {
        admin_set_level(&mut so, 40, timeout)?;
        admin_change_class(&mut so, 42, timeout)?;
        admin_set_level(&mut victim, 10, timeout)?;
        admin_teleport_and_appear(&mut victim, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let victim_id = victim.actor_id().ok_or("missing lw victim actor_id")?;
        let mob = wait_for_mob(&mut victim, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 2500.0, timeout)?;
        admin_teleport_and_appear(&mut victim, mob.x + 30, mob.y, mob.z, timeout)?;
        admin_teleport_and_appear(&mut so, mob.x + 70, mob.y, mob.z, timeout)?;
        let seq_die = victim.next_seq();
        select_target(&mut victim, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
        victim.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
        let _ = stop_auto_attack(&mut victim, (mob.x + 30, mob.y, mob.z));
        victim.wait_packet(seq_die, Duration::from_secs(25), |p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == victim_id
        })
        .map_err(|_| "lw_gora_werewolf_did_not_kill_victim_within_25s".to_string())?;
        victim.pump(Duration::from_millis(250));
        let (exp_dead, pending_dead, lost_exp, _) = read_char_exp_and_pending_res_ro(db_path, "HeadlessLwV")?;
        if pending_dead == 0 || lost_exp <= 0 {
            return Err(format!("lw_death_missing_pending_exp(pending={pending_dead}, lost={lost_exp})"));
        }
        select_target(&mut so, victim_id, mob.x + 30, mob.y, mob.z, timeout)?;
        let seq_r = victim.next_seq();
        so.skill_use(1016, false, false)?;
        let dlg_pkt = victim
            .wait_packet(seq_r, Duration::from_secs(9), |p| p.opcode == Some(0xed))
            .map_err(|e| format!("Shillien Oracle 1016 missing ConfirmDlg 0xed: {e}"))?;
        let dlg = decode_confirm_dlg(&dlg_pkt.body).map_err(|e| format!("decode lw 0xed: {e}"))?;
        let seq_acc = victim.next_seq();
        victim.confirm_dlg_answer(dlg.message_id, 1, dlg.requester_id.unwrap_or(0))?;
        victim
            .wait_packet(seq_acc, timeout, |p| p.opcode == Some(0x07))
            .map_err(|e| format!("lw accept ConfirmDlg did not emit Revive (0x07): {e}"))?;
        victim.pump(Duration::from_millis(300));
        let (exp_after, pending_after, _, _) = read_char_exp_and_pending_res_ro(db_path, "HeadlessLwV")?;
        let restored = exp_after - exp_dead;
        let base_pct = l2_cold_world_core::resurrect::resurrect_base_power(1016, 2)
            .ok_or("missing resurrect_base_power(1016, 2)")?;
        let base_restore = (lost_exp as f64 * base_pct / 100.0).round() as i64;
        let expected_pct = calc_resurrect_restore_pct(base_pct, 19);
        let expected_restore = (lost_exp as f64 * expected_pct / 100.0).round() as i64;
        if pending_after != 0 || restored <= 0 {
            gaps.push(format!("lw_resurrect_failed_restore(pending={pending_after}, restored={restored}, lost={lost_exp})"));
        } else if restored >= base_restore {
            gaps.push(format!(
                "lw_wit19_resurrect_did_not_scale_below_{base_pct:.0}pct(restored={restored}, base={base_restore}, lost={lost_exp})"
            ));
        } else if (restored - expected_restore).abs() > 2 {
            gaps.push(format!(
                "lw_wit19_resurrect_exp_mismatch(restored={restored}, expected={expected_restore}, pct={expected_pct:.2}%, lost={lost_exp})"
            ));
        }

        // Move victim and Shillien Oracle out of Gora Werewolf aggro immediately so round 2
        // has zero premature deaths or stale mob aggro while fighter shops in Giran.
        admin_teleport_and_appear(&mut victim, GIRAN_PEACE_SPOT.0, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut so, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;

        // Live TCP RequestUseItem dispatch for Scroll of Resurrection (737 -> skill 2014, 0% restore):
        // buy 2x 737 from Merchant Helvetia (7081), verify negative control on living victim leaves
        // count=2, then kill victim and use 737 over TCP with low-WIT fighter (WIT=11) -> single consume
        // (2->1), ConfirmDlg (0xed), accept (0xc5) -> Revive (0x07), restored EXP == 0.
        const HELVETIA_ID: i32 = 7081;
        const HELVETIA_SPOT: (i32, i32, i32) = (80_518, 147_922, -3_506);
        const SCROLL_RES_ID: i32 = 737;
        let (mut fighter, _) = login_or_create_char(game_port, "headless_lw_f", "HeadlessLwF", 0, timeout)?;
        admin_give_adena(&mut fighter, "HeadlessLwF", 50_000, timeout)?;
        let _ = talk_to_npc_at(&mut fighter, HELVETIA_ID, HELVETIA_SPOT, timeout)?;
        let seq_pl = fighter.next_seq();
        fighter.bypass("buy-shop npc")?;
        let pl_pkt = fighter
            .wait_packet(seq_pl, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| format!("helvetia 7081 buy list: {e}"))?;
        let pl = decode_purchase_list(&pl_pkt.body).map_err(|e| format!("decode 0x11: {e}"))?;
        if !pl.entries.iter().any(|(id, _)| *id == SCROLL_RES_ID) {
            return Err("helvetia_7081_missing_scroll_737".to_string());
        }
        let seq_buy = fighter.next_seq();
        send_purchase_raw(&mut fighter, pl.list_id, SCROLL_RES_ID, 2)?;
        let inv_pkt = fighter
            .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("buy 737 wait 0x1b: {e}"))?;
        let inv = decode_items_list(&inv_pkt.body).map_err(|e| format!("decode 0x1b: {e}"))?;
        let scroll_obj = inv
            .items
            .iter()
            .find(|i| i.item_id == SCROLL_RES_ID)
            .map(|i| i.object_id)
            .ok_or("bought scroll 737 missing from inventory")?;

        // Negative control: scroll 737 on LIVING victim emits ActionFailed and does not consume.
        admin_teleport_and_appear(&mut fighter, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;
        select_target(&mut fighter, victim_id, GIRAN_PEACE_SPOT.0, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;
        let seq_neg = fighter.next_seq();
        fighter.use_item(scroll_obj)?;
        fighter
            .wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("scroll 737 on living victim missing ActionFailed: {e}"))?;
        fighter.pump(Duration::from_millis(150));
        let count_neg = read_item_amount_ro(db_path, "HeadlessLwF", SCROLL_RES_ID)?;
        if count_neg != 2 {
            gaps.push(format!("scroll_737_living_neg_consumed(count={count_neg})"));
        }

        // Helper: kill Lv10 victim next to a Gora Werewolf with caster parked 380u away
        // (within scroll cast_range=400, outside mob aggro so 15s static scroll casts finish cleanly).
        let mut last_mob_id = mob.object_id;
        let mut kill_and_cast_player_scroll = |victim_c: &mut C4WireClient,
                                                fighter_c: &mut C4WireClient,
                                                so_c: &mut C4WireClient,
                                                item_id: i32,
                                                scroll_obj_id: i32,
                                                expected_skill_id: i32,
                                                expected_restore_pct: f64,
                                                label: &str|
         -> Result<(), String> {
            let mut excl = std::collections::HashSet::new();
            excl.insert(last_mob_id);
            admin_teleport_and_appear(victim_c, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
            let mob_n = wait_for_mob(victim_c, GORA_WEREWOLF_ID, true, &excl, 2500.0, timeout)
                .or_else(|_| wait_for_mob(victim_c, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 2500.0, timeout))?;
            last_mob_id = mob_n.object_id;
            let seq_die = victim_c.next_seq();
            admin_teleport_and_appear(victim_c, mob_n.x + 30, mob_n.y, mob_n.z, timeout)?;
            admin_teleport_and_appear(fighter_c, mob_n.x + 380, mob_n.y, mob_n.z, timeout)?;
            let is_victim_die = |p: &crate::wire_client::LoggedPacket| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == victim_id
            };
            if !victim_c.packets_from(seq_die).any(is_victim_die) {
                select_target(victim_c, mob_n.object_id, mob_n.x, mob_n.y, mob_n.z, timeout)?;
                victim_c.attack(mob_n.object_id, mob_n.x, mob_n.y, mob_n.z, false)?;
                let _ = victim_c.wait_packet(seq_die, Duration::from_secs(5), |p| {
                    is_victim_die(p)
                        || (p.opcode == Some(0x05)
                            && p.body.len() >= 9
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_n.object_id)
                });
                if !victim_c.packets_from(seq_die).any(is_victim_die) {
                    let _ = victim_c.target_cancel();
                }
            }
            let die_deadline = Instant::now() + Duration::from_secs(40);
            let mut saw_die = victim_c.packets_from(seq_die).any(is_victim_die);
            while !saw_die && Instant::now() < die_deadline {
                let _ = victim_c.poll_packet(Duration::from_millis(120));
                let _ = fighter_c.poll_packet(Duration::from_millis(40));
                let _ = so_c.poll_packet(Duration::from_millis(10));
                saw_die = victim_c.packets_from(seq_die).any(is_victim_die);
            }
            if !saw_die {
                let saw_atk = victim_c.packets_from(seq_die).filter(|p| p.opcode == Some(0x05)).count();
                return Err(format!("{label}_gora_werewolf_did_not_kill_victim(mob_id={}, atk_pkts={saw_atk})", mob_n.object_id));
            }
            victim_c.pump(Duration::from_millis(250));
            let (exp_dead, pending_dead, lost_exp, _) = read_char_exp_and_pending_res_ro(db_path, "HeadlessLwV")?;
            if pending_dead == 0 || lost_exp <= 0 {
                return Err(format!("{label}_death_missing_pending_exp(pending={pending_dead}, lost={lost_exp})"));
            }
            select_target(fighter_c, victim_id, mob_n.x + 30, mob_n.y, mob_n.z, timeout)?;
            let seq_sc = fighter_c.next_seq();
            let seq_sc_v = victim_c.next_seq();
            fighter_c.use_item(scroll_obj_id)?;
            let msu_pkt = fighter_c
                .wait_packet(seq_sc, timeout, |p| p.opcode == Some(0x48))
                .map_err(|e| format!("{label} RequestUseItem missing MagicSkillUse (0x48): {e}"))?;
            let msu = decode_magic_skill_use(&msu_pkt.body).map_err(|e| format!("decode 0x48: {e}"))?;
            if msu.skill_id != expected_skill_id {
                gaps.push(format!("{label}_wrong_skill_id(got={}, want={expected_skill_id})", msu.skill_id));
            }
            let dlg_deadline = Instant::now() + Duration::from_secs(22);
            let mut dlg_pkt = None;
            while Instant::now() < dlg_deadline {
                let _ = victim_c.poll_packet(Duration::from_millis(120));
                let _ = fighter_c.poll_packet(Duration::from_millis(40));
                if let Some(p) = victim_c.packets_from(seq_sc_v).find(|p| p.opcode == Some(0xed)) {
                    dlg_pkt = Some(p.clone());
                    break;
                }
                if fighter_c.packets_from(seq_sc).any(|p| p.opcode == Some(0x49)) {
                    return Err(format!("{label}_cast_interrupted_0x49"));
                }
            }
            let dlg_pkt = dlg_pkt.ok_or_else(|| {
                format!(
                    "{label} missing ConfirmDlg (0xed) within 22s (fighter_hp={:?})",
                    latest_actor_hp(fighter_c, fighter_c.actor_id().unwrap_or(0), seq_sc)
                )
            })?;
            let dlg = decode_confirm_dlg(&dlg_pkt.body).map_err(|e| format!("decode {label} 0xed: {e}"))?;
            let seq_acc = victim_c.next_seq();
            victim_c.confirm_dlg_answer(dlg.message_id, 1, dlg.requester_id.unwrap_or(0))?;
            victim_c
                .wait_packet(seq_acc, timeout, |p| p.opcode == Some(0x07))
                .map_err(|e| format!("{label} accept ConfirmDlg missing Revive (0x07): {e}"))?;
            victim_c.pump(Duration::from_millis(300));
            let count_after = read_item_amount_ro(db_path, "HeadlessLwF", item_id)?;
            let (exp_after, pending_after, _, _) = read_char_exp_and_pending_res_ro(db_path, "HeadlessLwV")?;
            let expected_restore = (lost_exp as f64 * expected_restore_pct / 100.0).round() as i64;
            let restored = exp_after - exp_dead;
            if count_after != 1 {
                gaps.push(format!("{label}_consume_count_mismatch(got={count_after}, want=1)"));
            }
            if pending_after != 0 || (restored - expected_restore).abs() > 2 {
                gaps.push(format!(
                    "{label}_restore_mismatch(pending={pending_after}, restored={restored}, expected={expected_restore}, lost={lost_exp})"
                ));
            }
            // Pull victim back to Giran peace zone between rounds so mob aggro cannot linger.
            admin_teleport_and_appear(victim_c, GIRAN_PEACE_SPOT.0, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)
                .map_err(|e| format!("{label}_tp_giran: {e}"))?;
            Ok(())
        };

        // Round 2: Scroll of Resurrection (737 -> skill 2014, 0% restore) at WIT=11.
        admin_set_level(&mut fighter, 40, timeout).map_err(|e| format!("fighter_lvl40: {e}"))?;
        kill_and_cast_player_scroll(&mut victim, &mut fighter, &mut so, SCROLL_RES_ID, scroll_obj, 2014, 0.0, "scroll_737")?;

        // Round 3 & 4: Blessed Scroll of Resurrection (3936 -> skill 2049) and L2Day Blessed Scroll
        // (3959 -> skill 2062, ItemConsumeId=3959 single-consume) at low WIT=11 scale by calc_resurrect_restore_pct(100, 11).
        const BLESSED_RES_ID: i32 = 3936;
        const L2DAY_RES_ID: i32 = 3959;
        const PET_RES_ID: i32 = 6387;
        const WOLF_COLLAR_ID: i32 = 2375;
        let inv_3936 = admin_shop_buy(&mut fighter, "supply-resurrect", BLESSED_RES_ID, 2, timeout)
            .map_err(|e| format!("buy_3936: {e}"))?;
        let blessed_obj = inv_3936
            .iter()
            .find(|i| i.item_id == BLESSED_RES_ID)
            .map(|i| i.object_id)
            .ok_or("bought blessed scroll 3936 missing from inventory")?;
        let inv_3959 = admin_shop_buy(&mut fighter, "supply-resurrect", L2DAY_RES_ID, 2, timeout)
            .map_err(|e| format!("buy_3959: {e}"))?;
        let l2day_obj = inv_3959
            .iter()
            .find(|i| i.item_id == L2DAY_RES_ID)
            .map(|i| i.object_id)
            .ok_or("bought L2Day blessed scroll 3959 missing from inventory")?;
        kill_and_cast_player_scroll(&mut victim, &mut fighter, &mut so, BLESSED_RES_ID, blessed_obj, 2049, scroll_wit11, "blessed_3936")?;
        kill_and_cast_player_scroll(&mut victim, &mut fighter, &mut so, L2DAY_RES_ID, l2day_obj, 2062, scroll_wit11, "l2day_3959")?;

        // Round 5: Pet Blessed Scroll (6387 -> skill 2179) LIVE on a dead Wolf (collar 2375):
        // negative control on alive wolf rejects without consuming (count stays 2), then fighter kills
        // wolf outside peace zone, `so` casts 6387 via RequestUseItem -> MagicSkillUse(2179),
        // wolf revives with dead=0, hp>0, lost_exp=0, and single consume (count 2->1).
        admin_give_adena(&mut so, "HeadlessLwC", 500_000, timeout).map_err(|e| format!("so_adena: {e}"))?;
        let inv_collar = admin_shop_buy(&mut so, "pet-summons", WOLF_COLLAR_ID, 1, timeout)
            .map_err(|e| format!("buy_2375: {e}"))?;
        let collar_obj = inv_collar
            .iter()
            .find(|i| i.item_id == WOLF_COLLAR_ID)
            .map(|i| i.object_id)
            .ok_or("bought Wolf Collar 2375 missing from inventory")?;
        let inv_pet_sc = admin_shop_buy(&mut so, "supply-resurrect", PET_RES_ID, 2, timeout)
            .map_err(|e| format!("buy_6387: {e}"))?;
        let pet_scroll_obj = inv_pet_sc
            .iter()
            .find(|i| i.item_id == PET_RES_ID)
            .map(|i| i.object_id)
            .ok_or("bought pet scroll 6387 missing from inventory")?;
        admin_teleport_and_appear(&mut so, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
            .map_err(|e| format!("so_tp_open: {e}"))?;
        let seq_pet = so.next_seq();
        so.use_item(collar_obj)?;
        let pet_pkt = so
            .wait_packet(seq_pet, Duration::from_secs(10), |p| p.opcode == Some(0xb1))
            .map_err(|e| format!("summon Wolf 2375 missing PetInfo (0xb1): {e}"))?;
        let pi = crate::wire_client::decode_pet_info_summary(&pet_pkt.body)
            .map_err(|e| format!("decode PetInfo 0xb1: {e}"))?;
        let pet_obj_id = pi.object_id;

        // Negative control: scroll 6387 on ALIVE wolf rejects with ActionFailed and keeps count=2.
        select_target(&mut so, pet_obj_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
            .map_err(|e| format!("so_select_alive_pet: {e}"))?;
        let seq_pneg = so.next_seq();
        so.use_item(pet_scroll_obj)?;
        so.wait_packet(seq_pneg, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("pet scroll 6387 on alive wolf missing ActionFailed: {e}"))?;
        so.pump(Duration::from_millis(150));
        let pet_cnt_neg = read_item_amount_ro(db_path, "HeadlessLwC", PET_RES_ID)?;
        if pet_cnt_neg != 2 {
            gaps.push(format!("pet_6387_alive_neg_consumed(count={pet_cnt_neg})"));
        }

        // Equip Sword of Revolution (129) + full buffs on fighter (player scroll rounds 2-4 are done)
        // so the Lv15 wolf dies reliably in a few swings outside peace zone.
        admin_give_adena(&mut fighter, "HeadlessLwF", 500_000, timeout).map_err(|e| format!("fighter_adena: {e}"))?;
        let inv_sw = admin_shop_buy(&mut fighter, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)
            .map_err(|e| format!("buy_129: {e}"))?;
        if let Some(sw) = inv_sw.iter().find(|i| i.item_id == SWORD_OF_REVOLUTION_ID) {
            fighter.use_item(sw.object_id)?;
            fighter.pump(Duration::from_millis(150));
        }
        admin_full_buff(&mut fighter, timeout).map_err(|e| format!("fighter_full_buff: {e}"))?;
        admin_teleport_and_appear(&mut fighter, OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
            .map_err(|e| format!("fighter_tp_open: {e}"))?;
        let seq_pdie = so.next_seq();
        let seq_pf = fighter.next_seq();
        select_target(&mut fighter, pet_obj_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
            .map_err(|e| format!("fighter_select_pet: {e}"))?;
        let pkill_deadline = Instant::now() + Duration::from_secs(35);
        let mut last_swing = Instant::now() - Duration::from_secs(2);
        let is_pet_die = |p: &crate::wire_client::LoggedPacket| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == pet_obj_id
        };
        while Instant::now() < pkill_deadline && !so.packets_from(seq_pdie).any(is_pet_die) {
            if last_swing.elapsed() >= Duration::from_millis(600) {
                let _ = fighter.attack(pet_obj_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true);
                last_swing = Instant::now();
            }
            let _ = so.poll_packet(Duration::from_millis(120));
            let _ = fighter.poll_packet(Duration::from_millis(40));
        }
        let _ = stop_auto_attack(&mut fighter, (OPEN_SPOT.0 + 40, OPEN_SPOT.1, OPEN_SPOT.2));
        if !so.packets_from(seq_pdie).any(is_pet_die) {
            let db_diag = read_pet_state_ro(db_path, collar_obj);
            let f_atk = fighter.packets_from(seq_pf).filter(|p| p.opcode == Some(0x05)).count();
            let f_fail = fighter.packets_from(seq_pf).filter(|p| p.opcode == Some(0x25)).count();
            return Err(format!(
                "fighter_did_not_kill_wolf_pet({pet_obj_id}, atk={f_atk}, fail={f_fail}, db={db_diag:?})"
            ));
        }
        so.pump(Duration::from_millis(250));
        let (pdead_before, _, pexp_dead, plost_before) = read_pet_state_ro(db_path, collar_obj)?;
        if pdead_before != 1 {
            gaps.push(format!("pet_6387_not_dead_in_db(dead={pdead_before})"));
        }
        if plost_before <= 0 {
            gaps.push(format!("pet_6387_missing_death_exp_loss(exp={pexp_dead}, lost_exp={plost_before})"));
        }

        // Cast 6387 via RequestUseItem on dead wolf corpse -> MagicSkillUse(2179) -> revived with 100% EXP!
        // `so` (WIT=19) already had `pet_obj_id` selected from the alive negative control; cancel first
        // so selecting the dead corpse re-emits MyTargetSelected (0xa6).
        let _ = so.target_cancel();
        so.pump(Duration::from_millis(100));
        select_target(&mut so, pet_obj_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)
            .map_err(|e| format!("so_select_dead_pet: {e}"))?;
        let seq_pr = so.next_seq();
        so.use_item(pet_scroll_obj)?;
        let pmsu_pkt = so
            .wait_packet(seq_pr, timeout, |p| p.opcode == Some(0x48))
            .map_err(|e| format!("pet scroll 6387 missing MagicSkillUse (0x48): {e}"))?;
        let pmsu = decode_magic_skill_use(&pmsu_pkt.body).map_err(|e| format!("decode pet 0x48: {e}"))?;
        if pmsu.skill_id != 2179 {
            gaps.push(format!("pet_6387_wrong_skill_id(got={}, want=2179)", pmsu.skill_id));
        }
        let prev_deadline = Instant::now() + Duration::from_secs(22);
        let mut pet_dlg_pkt = None;
        while Instant::now() < prev_deadline {
            let _ = so.poll_packet(Duration::from_millis(150));
            if so.packets_from(seq_pr).any(|p| p.opcode == Some(0x49)) {
                return Err("pet_6387_cast_interrupted_0x49".to_string());
            }
            if let Some(p) = so.packets_from(seq_pr).find(|p| p.opcode == Some(0xed)) {
                pet_dlg_pkt = Some(p.clone());
                break;
            }
        }
        let pet_dlg_pkt = pet_dlg_pkt.ok_or_else(|| "pet_6387 missing ConfirmDlg (0xed) within 22s".to_string())?;
        let pet_dlg = decode_confirm_dlg(&pet_dlg_pkt.body).map_err(|e| format!("decode pet 0xed: {e}"))?;
        so.confirm_dlg_answer(pet_dlg.message_id, 1, pet_dlg.requester_id.unwrap_or(0))?;
        let revive_deadline = Instant::now() + Duration::from_secs(5);
        let mut pet_revived = false;
        while Instant::now() < revive_deadline {
            let _ = so.poll_packet(Duration::from_millis(120));
            if let Ok((dead, hp, _, _)) = read_pet_state_ro(db_path, collar_obj)
                && dead == 0
                && hp > 0.0
            {
                pet_revived = true;
                break;
            }
        }
        let (pdead_after, php_after, pexp_after, plost_after) = read_pet_state_ro(db_path, collar_obj)?;
        let pet_cnt_after = read_item_amount_ro(db_path, "HeadlessLwC", PET_RES_ID)?;
        let expected_pexp_after = pexp_dead.saturating_add(plost_before);
        if !pet_revived || pdead_after != 0 || php_after <= 0.0 || plost_after != 0 {
            gaps.push(format!(
                "pet_6387_did_not_revive(revived={pet_revived}, dead={pdead_after}, hp={php_after}, lost_exp={plost_after})"
            ));
        }
        if plost_before > 0 && pexp_after != expected_pexp_after {
            gaps.push(format!(
                "pet_6387_exp_not_100pct_restored(exp_dead={pexp_dead}, lost_exp={plost_before}, exp_after={pexp_after}, expected={expected_pexp_after})"
            ));
        }
        if pet_cnt_after != 1 {
            gaps.push(format!("pet_6387_consume_count_mismatch(got={pet_cnt_after}, want=1)"));
        }

        fighter.logout_graceful(Duration::from_secs(2));
        Ok(())
    })();
    victim.logout_graceful(Duration::from_secs(2));
    so.logout_graceful(Duration::from_secs(2));
    if let Err(e) = live_res {
        gaps.push(format!("live_lw_resurrect_err: {e}"));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "resurrection WIT scaling floors WIT<20 or skips scrolls",
            gaps.join("; "),
        ));
    }
    Ok(format!("resurrect WIT scaling + live RequestUseItem scrolls 737/3936/3959/6387 verified: low={low_wit:.2}%, high={high_wit:.2}%"))
}

fn check_new_1_10_positional_90_deg_sectors(
    repo_root: &Path,
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // 1. Pure-core 90-degree front/side/behind checks on `is_behind_target`, `position_context`,
    //    melee `hit_chance`, and `c4_blow_land_chance_with_mode` across both ±45° boundaries.
    //    Target faces +X (head = 0).
    let rad40 = 40.0_f64.to_radians();
    let rad50 = 50.0_f64.to_radians();
    let behind_40 = is_behind_target(-100.0 * rad40.cos(), 100.0 * rad40.sin(), 0.0, 0.0, 0);
    let behind_50 = is_behind_target(-100.0 * rad50.cos(), 100.0 * rad50.sin(), 0.0, 0.0, 0);
    let p_back_40 = position_context(-100.0 * rad40.cos(), 100.0 * rad40.sin(), 0.0, 0.0, 0, false);
    let p_back_50 = position_context(-100.0 * rad50.cos(), 100.0 * rad50.sin(), 0.0, 0.0, 0, false);
    let p_front_40 = position_context(100.0 * rad40.cos(), 100.0 * rad40.sin(), 0.0, 0.0, 0, false);
    let p_front_50 = position_context(100.0 * rad50.cos(), 100.0 * rad50.sin(), 0.0, 0.0, 0, false);
    let mut gaps = Vec::new();
    if !behind_40 || behind_50 || !p_back_40.behind || p_back_40.front || p_back_50.behind || p_back_50.front {
        gaps.push(format!(
            "rear_sector_mismatch(is_behind40={behind_40}, is_behind50={behind_50}, ctx40={p_back_40:?}, ctx50={p_back_50:?})"
        ));
    }
    if !p_front_40.front || p_front_40.behind || p_front_50.front || p_front_50.behind {
        gaps.push(format!(
            "front_sector_mismatch(ctx40={p_front_40:?}, ctx50={p_front_50:?})"
        ));
    }
    // Diverging combat formulas across ±45° front/side and ±45° rear/side boundaries:
    let h_f40 = hit_chance(80.0, 100.0, p_front_40, 0.0);
    let h_f50 = hit_chance(80.0, 100.0, p_front_50, 0.0);
    let h_b50 = hit_chance(80.0, 100.0, p_back_50, 0.0);
    let h_b40 = hit_chance(80.0, 100.0, p_back_40, 0.0);
    if !(h_f40 < h_f50 && (h_f50 - h_b50).abs() < 1e-9 && h_b50 < h_b40) {
        gaps.push(format!(
            "melee_hit_chance_sector_divergence_failed(f40={h_f40:.4}, f50={h_f50:.4}, b50={h_b50:.4}, b40={h_b40:.4})"
        ));
    }
    let mb_f40 = c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 1.0, 0.0, p_front_40.behind, p_front_40.front, false);
    let mb_f50 = c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 1.0, 0.0, p_front_50.behind, p_front_50.front, false);
    let mb_b50 = c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 1.0, 0.0, p_back_50.behind, p_back_50.front, false);
    let mb_b40 = c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 1.0, 0.0, p_back_40.behind, p_back_40.front, false);
    if !(mb_f40 < mb_f50 && (mb_f50 - mb_b50).abs() < 1e-9 && mb_b50 < mb_b40) {
        gaps.push(format!(
            "blow_land_sector_divergence_failed(f40={mb_f40:.4}, f50={mb_f50:.4}, b50={mb_b50:.4}, b40={mb_b40:.4})"
        ));
    }

    // 1b. Strict non-comment/non-test Layer-1 source wiring audit of `blow_skills.rs` and `combat.rs`:
    //     both MUST classify front/behind via `position_context(` with NO hardcoded `120.0` front-sector
    //     override or `front = false` stub (reverting `blow_skills.rs:269` to 120° or `front = false` fails immediately).
    let blow_rs = repo_root
        .join("crates")
        .join("l2-server")
        .join("src")
        .join("game_server")
        .join("blow_skills.rs");
    match fs::read_to_string(&blow_rs) {
        Ok(raw) => {
            let cleaned = strip_rust_comments_strings_tests_and_bots(&raw);
            let compact: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(start) = compact.find("fn apply_blow_damage(") {
                let end = compact[start..]
                    .find("fn apply_charge_spender_damage(")
                    .map(|off| start + off)
                    .unwrap_or(compact.len());
                let body = &compact[start..end];
                if !body.contains("position_context(")
                    || !body.contains(".behind")
                    || !body.contains(".front")
                    || body.contains("120.0")
                    || body.contains("front = false")
                    || body.contains("front: false")
                    || body.contains("let front = is_facing")
                {
                    gaps.push("blow_skills_apply_blow_damage_positional_wiring_violation".to_string());
                }
            } else {
                gaps.push("blow_skills_apply_blow_damage_not_found".to_string());
            }
        }
        Err(e) => gaps.push(format!("read_blow_skills_rs_failed: {e}")),
    }
    let combat_rs = repo_root
        .join("crates")
        .join("l2-server")
        .join("src")
        .join("game_server")
        .join("combat.rs");
    match fs::read_to_string(&combat_rs) {
        Ok(raw) => {
            let cleaned = strip_rust_comments_strings_tests_and_bots(&raw);
            let compact: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
            let pos_offsets: Vec<usize> = compact.match_indices("position_context(").map(|(i, _)| i).collect();
            let pos_calls = pos_offsets.len();
            // Scope the 120.0 check to positional/facing call-site windows so unrelated distances
            // (e.g. raid minion follow threshold `dist <= 120.0`) do not false-positive.
            let bad_pos_window = pos_offsets.iter().any(|&start| {
                let mut end = (start + 600).min(compact.len());
                while end < compact.len() && !compact.is_char_boundary(end) {
                    end += 1;
                }
                let win = &compact[start..end];
                win.contains("120.0") || win.contains("front = false") || win.contains("front: false")
            });
            if pos_calls < 3
                || bad_pos_window
                || compact.contains("front = false")
                || compact.contains("front: false")
                || compact.contains("is_facing(") && compact.contains(", 120.0)")
            {
                gaps.push(format!(
                    "combat_rs_positional_wiring_violation(position_context_calls={pos_calls}, bad_pos_window={bad_pos_window})"
                ));
            }
        }
        Err(e) => gaps.push(format!("read_combat_rs_failed: {e}")),
    }

    // 2. Live GameServer TCP E2E: stationary Paladin Lv74 facing +X (head = 0); HP/CP reset every round.
    //    - Rear ±45° boundary via Backstab (30): 4 THs at (-30, +23) (37.5° off back -> BEHIND ~80%)
    //      vs 4 THs at (-23, -30) (52.5° off back -> SIDE 3%; old 120° rear sector called this BEHIND!).
    //    - Front ±45° boundary via Mortal Blow (16, non-backstab so front/side do NOT collapse to 3%):
    //      4 THs at (+30, +23) (37.5° off front -> FRONT ~55%) and 4 THs at (+23, +30) (52.5° off front -> SIDE ~60.5%).
    const PALADIN_CLASS_ID: i32 = 5;
    const TREASURE_HUNTER_CLASS_ID: i32 = 8;
    const DAGGER_ID: i32 = 10;
    struct SectorLiveStats {
        bh: usize,
        bm: usize,
        srh: usize,
        srm: usize,
        fh: usize,
        fm: usize,
        fsh: usize,
        fsm: usize,
    }
    let live_res: Result<SectorLiveStats, String> = (|| {
        let (mut target, _) = login_or_create_char(game_port, "headless_pa_t", "HeadlessPaT", 0, timeout)?;
        admin_set_level(&mut target, 20, timeout)?;
        admin_change_class(&mut target, KNIGHT_CLASS_ID, timeout)?;
        admin_set_level(&mut target, 40, timeout)?;
        admin_change_class(&mut target, PALADIN_CLASS_ID, timeout)?;
        admin_set_level(&mut target, 74, timeout)?;
        admin_give_adena(&mut target, "HeadlessPaT", 100_000_000, timeout)?;
        // Equip S-grade heavy armor (no shield) + full buffs (zero evasion buffs) so 4 rear Backstabs
        // + 8 Mortal Blows never kill `target` mid-sample (`admin_set_level` does not revive).
        for armor_id in [6373, 6374, 6375, 6376, 6378] {
            buy_and_equip_active_skill_item(&mut target, "armor-s", armor_id, timeout)?;
        }
        admin_full_buff(&mut target, timeout)?;
        let target_id = target.actor_id().ok_or("missing positional target actor_id")?;
        let (tx, ty, tz) = {
            admin_teleport_and_appear(&mut target, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
            let keltir = wait_for_mob(&mut target, YOUNG_KELTIR_ID, true, &std::collections::HashSet::new(), 2500.0, timeout)?;
            admin_teleport_and_appear(&mut target, keltir.x, keltir.y, keltir.z, timeout)?;
            let seq_w = target.next_seq();
            target.walk(keltir.x + 40, keltir.y, keltir.z, keltir.x, keltir.y, keltir.z)?;
            let mv_pkt = target
                .wait_packet(seq_w, timeout, |p| {
                    p.opcode == Some(0x25)
                        || (p.opcode == Some(0x01)
                            && p.body.len() >= 17
                            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == target_id)
                })
                .map_err(|e| format!("target walk +X wait 0x01: {e}"))?;
            if mv_pkt.opcode != Some(0x01) || mv_pkt.body.len() < 17 {
                return Err(format!("target walk +X rejected or malformed (op={:?}, len={})", mv_pkt.opcode, mv_pkt.body.len()));
            }
            let dx = i32::from_le_bytes([mv_pkt.body[5], mv_pkt.body[6], mv_pkt.body[7], mv_pkt.body[8]]);
            let dy = i32::from_le_bytes([mv_pkt.body[9], mv_pkt.body[10], mv_pkt.body[11], mv_pkt.body[12]]);
            let dz = i32::from_le_bytes([mv_pkt.body[13], mv_pkt.body[14], mv_pkt.body[15], mv_pkt.body[16]]);
            target.pump(Duration::from_millis(900));
            (dx, dy, dz)
        };

        let spawn_th = |idx: usize, tag: &str, dx: i32, dy: i32| -> Result<C4WireClient, String> {
            let acc = format!("headless_p{tag}{idx}");
            let name = format!("HeadlessP{tag}{idx}");
            let (mut c, _) = login_or_create_char(game_port, &acc, &name, 0, timeout)?;
            admin_set_level(&mut c, 20, timeout)?;
            admin_change_class(&mut c, ROGUE_CLASS_ID, timeout)?;
            admin_set_level(&mut c, 40, timeout)?;
            admin_change_class(&mut c, TREASURE_HUNTER_CLASS_ID, timeout)?;
            admin_give_adena(&mut c, &name, 50_000, timeout)?;
            let inv_w = admin_shop_buy(&mut c, "weapon-none", DAGGER_ID, 1, timeout)?;
            let w_obj = inv_w
                .iter()
                .find(|it| it.item_id == DAGGER_ID)
                .map(|it| it.object_id)
                .ok_or("Dagger 10 missing")?;
            c.use_item(w_obj)?;
            c.pump(Duration::from_millis(160));
            admin_teleport_and_appear(&mut c, tx + dx, ty + dy, tz, timeout)?;
            select_target(&mut c, target_id, tx, ty, tz, timeout)?;
            Ok(c)
        };

        let mut behind_atks = Vec::new();
        let mut side_rear_atks = Vec::new();
        let mut front_atks = Vec::new();
        let mut front_side_atks = Vec::new();
        for i in 0..4 {
            // 37.5° off back axis (|offset|=142.5°, dist=37.8 <= 40) -> BEHIND
            behind_atks.push(spawn_th(i, "b", -30, 23)?);
            // 52.5° off back axis (|offset|=127.5°, dist=37.8 <= 40) -> SIDE (old 120° sector called this BEHIND!)
            side_rear_atks.push(spawn_th(i, "s", -23, -30)?);
            // 37.5° off front axis (|offset|=37.5°, dist=37.8 <= 40) -> FRONT
            front_atks.push(spawn_th(i, "f", 30, 23)?);
            // 52.5° off front axis (|offset|=52.5°, dist=37.8 <= 40) -> SIDE (old 120° sector called this FRONT!)
            front_side_atks.push(spawn_th(i, "q", 23, 30)?);
        }

        let mut stats = SectorLiveStats {
            bh: 0,
            bm: 0,
            srh: 0,
            srm: 0,
            fh: 0,
            fm: 0,
            fsh: 0,
            fsm: 0,
        };
        let target_start_seq = target.next_seq();
        for round in 0..3 {
            // Restore target HP/CP before every round so the Paladin never dies mid-sample.
            admin_set_level(&mut target, 74, timeout)?;
            if target.packets_from(target_start_seq).any(|p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == target_id
            }) {
                return Err(format!("positional_target_died_before_round_{round}"));
            }
            let b_seqs: Vec<u64> = behind_atks.iter().map(|c| c.next_seq()).collect();
            let sr_seqs: Vec<u64> = side_rear_atks.iter().map(|c| c.next_seq()).collect();
            let f_seqs: Vec<u64> = front_atks.iter().map(|c| c.next_seq()).collect();
            let fs_seqs: Vec<u64> = front_side_atks.iter().map(|c| c.next_seq()).collect();
            let cast_at = Instant::now();
            for c in behind_atks.iter_mut().chain(side_rear_atks.iter_mut()) {
                c.skill_use(30, true, false)?;
            }
            for c in front_atks.iter_mut().chain(front_side_atks.iter_mut()) {
                c.skill_use(16, true, false)?;
            }
            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline {
                for c in behind_atks
                    .iter_mut()
                    .chain(side_rear_atks.iter_mut())
                    .chain(front_atks.iter_mut())
                    .chain(front_side_atks.iter_mut())
                {
                    let _ = c.poll_packet(Duration::from_millis(25));
                }
                let _ = target.poll_packet(Duration::from_millis(20));
            }
            let tally = |atks: &[C4WireClient], seqs: &[u64], hits: &mut usize, misses: &mut usize| {
                for (c, &sq) in atks.iter().zip(seqs.iter()) {
                    for pkt in c.packets_from(sq) {
                        if pkt.opcode == Some(0x64)
                            && let Ok(sm) = decode_system_message(&pkt.body)
                        {
                            if sm.message_id == 35 {
                                *hits += 1;
                                break;
                            } else if sm.message_id == 43 {
                                *misses += 1;
                                break;
                            }
                        }
                    }
                }
            };
            tally(&behind_atks, &b_seqs, &mut stats.bh, &mut stats.bm);
            tally(&side_rear_atks, &sr_seqs, &mut stats.srh, &mut stats.srm);
            tally(&front_atks, &f_seqs, &mut stats.fh, &mut stats.fm);
            tally(&front_side_atks, &fs_seqs, &mut stats.fsh, &mut stats.fsm);
            if round < 2 {
                let elapsed = cast_at.elapsed();
                if elapsed < Duration::from_secs(12) {
                    std::thread::sleep(Duration::from_secs(12) - elapsed);
                }
            }
        }
        target.logout_graceful(Duration::from_secs(1));
        for mut c in behind_atks
            .into_iter()
            .chain(side_rear_atks.into_iter())
            .chain(front_atks.into_iter())
            .chain(front_side_atks.into_iter())
        {
            c.logout_graceful(Duration::from_secs(1));
        }
        Ok(stats)
    })();
    let mut live_summary = String::new();
    match live_res {
        Ok(st) => {
            live_summary = format!(
                "bs_behind={}/{}, bs_side52={}/{}, mb_front37={}/{}, mb_side52={}/{}",
                st.bh,
                st.bh + st.bm,
                st.srh,
                st.srh + st.srm,
                st.fh,
                st.fh + st.fm,
                st.fsh,
                st.fsh + st.fsm
            );
            if st.bh + st.bm < 10 || st.srh + st.srm < 10 || st.fh + st.fm < 10 || st.fsh + st.fsm < 10 {
                gaps.push(format!("incomplete_sector_samples({live_summary})"));
            } else if st.bh < 5 || st.srh > 3 || st.bh <= st.srh {
                gaps.push(format!("live_90deg_rear_sector_failed({live_summary})"));
            } else if st.fh < 2 || st.fsh < 2 || (st.fm + st.fsm) < 1 {
                gaps.push(format!("live_front_side_mortal_blow_band_failed({live_summary})"));
            }
        }
        Err(e) => gaps.push(format!("live_90deg_sector_err: {e}")),
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "positional 90-degree sectors (behind/side/front) parity gap",
            gaps.join("; "),
        ));
    }
    Ok(format!("90-degree positional sectors verified ({live_summary})"))
}

fn check_new_1_11_overhit_shield_order_negate(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (perfect, succeed) = c4_shield_chances(20.0, 1.0, true, false);
    let fail_roll = c4_roll_shield(20.0, 1.0, true, false, 0.50, 0.0);
    let perf_roll = c4_roll_shield(20.0, 1.0, true, false, 0.05, 0.01);
    let norm_roll = c4_roll_shield(20.0, 1.0, true, false, 0.05, 0.10);
    if (perfect - 0.004).abs() > 1e-6 || (succeed - 0.196).abs() > 1e-6 {
        return Err(fail_ev(
            "shield block-first probabilities mismatch",
            format!("perfect={perfect:.5}, succeed={succeed:.5}"),
        ));
    }
    if fail_roll != 0 || perf_roll != SHIELD_DEFENSE_PERFECT_BLOCK || norm_roll != SHIELD_DEFENSE_SUCCEED {
        return Err(fail_ev(
            "c4_roll_shield outcome mismatch",
            format!("fail={fail_roll}, perf={perf_roll}, norm={norm_roll}"),
        ));
    }
    let leg_miss_high = l2_hot_combat_core::roll_shield_use(20.0, 30, true, false, 0.99, 0.99);
    let leg_miss_zero = l2_hot_combat_core::roll_shield_use(20.0, 30, true, false, 0.0, 0.50);
    let leg_perf = l2_hot_combat_core::roll_shield_use(20.0, 30, true, false, 0.01, 0.05);
    let leg_succ = l2_hot_combat_core::roll_shield_use(20.0, 30, true, false, 0.10, 0.05);
    if leg_miss_high != SHIELD_DEFENSE_FAILED
        || leg_miss_zero != SHIELD_DEFENSE_FAILED
        || leg_perf != SHIELD_DEFENSE_PERFECT_BLOCK
        || leg_succ != SHIELD_DEFENSE_SUCCEED
    {
        return Err(fail_ev(
            "roll_shield_use violated C4 block-first shield order",
            format!(
                "miss_high={leg_miss_high}, miss_zero={leg_miss_zero}, perf={leg_perf}, succ={leg_succ}"
            ),
        ));
    }
    let slot_lv4 = CleanEffectEntry {
        key: "poison_lv4",
        category: "poison",
        stack_family: None,
        kind_type: "debuff",
        level: 4,
        magic_level: 20,
        dispellable: true,
        debuff: true,
    };
    let slot_lv3 = CleanEffectEntry {
        key: "poison_lv3",
        category: "poison",
        stack_family: None,
        kind_type: "debuff",
        level: 3,
        magic_level: 90,
        dispellable: true,
        debuff: true,
    };
    let neg_entries = [slot_lv4, slot_lv3];
    let neg_sel = select_negate_effects(&neg_entries, &["POISON"], 3, true);
    if neg_sel.removed != vec!["poison_lv3"] || neg_sel.kept != vec!["poison_lv4"] {
        return Err(fail_ev(
            "select_negate_effects must filter by slot_level <= negate_power (not magic_level / 10)",
            format!("removed={:?} kept={:?}", neg_sel.removed, neg_sel.kept),
        ));
    }
    let neg_all = select_negate_effects(&neg_entries, &["POISON"], 0, true);
    if neg_all.removed.len() != 2 {
        return Err(fail_ev(
            "select_negate_effects power=0 must remove all matching dispellable effects",
            format!("removed={:?}", neg_all.removed),
        ));
    }
    for blow_id in [16, 30, 263, 321, 344, 4732, 4733] {
        let sem = resolve_rule(blow_id, 1, "Blow", 1000.0, 0.0, false, 40.0);
        if !sem.over_hit {
            return Err(fail_ev(
                "blow skill missing over_hit flag in skill_rules_data",
                format!("skill_id={blow_id} over_hit=false"),
            ));
        }
    }
    for charge_id in [5, 6, 7, 9, 17, 35, 54, 261, 284] {
        let sem = resolve_rule(charge_id, 1, "Charge", 1000.0, 0.0, false, 40.0);
        if !sem.over_hit {
            return Err(fail_ev(
                "charge spender missing over_hit flag in skill_rules_data",
                format!("skill_id={charge_id} over_hit=false"),
            ));
        }
    }

    // LIVE TCP E2E on isolated default-config 0-bot server.
    let (harness, game_port) = spawn_parity_harness(config, "l2-oracle-d2-bsn-", false)
        .map_err(|e| fail_ev("spawn blow/shield/negate server failed", e))?;

    let live_res: Result<String, String> = (|| {
        // A. Blow overhit (LIVE TCP): Treasure Hunter (8, Lv52, Crystal Dagger 228) kills Karul Bugbear (600, Lv40, base maxHp=967, effective CON-scaled maxHp=1527)
        //    with Deadly Blow (263, power=2388) -> emits SystemMessage 361 (Over-hit!) AND strictly higher EXP than auto-attack kill.
        let (mut th, _) = login_or_create_char(game_port, "headless_bo1", "HeadlessBo1", 0, timeout)?;
        admin_set_level(&mut th, 20, timeout)?;
        admin_change_class(&mut th, ROGUE_CLASS_ID, timeout)?;
        admin_set_level(&mut th, 52, timeout)?;
        admin_change_class(&mut th, 8, timeout)?;
        admin_give_adena(&mut th, "HeadlessBo1", 10_000_000, timeout)?;
        let wpns = admin_shop_buy(&mut th, "weapon-c", 228, 1, timeout)?;
        let dagger = wpns.iter().find(|i| i.item_id == 228).ok_or("Crystal Dagger (228) missing")?;
        th.use_item(dagger.object_id)?;
        let _ = admin_shop_buy(&mut th, "supply-soulshots", 1464, 200, timeout)?;
        th.auto_soulshot(1464, true)?;
        th.pump(Duration::from_millis(150));

        let extract_exp_95 = |c: &C4WireClient, seq: u64| -> Option<i32> {
            c.packets_from(seq).find_map(|p| {
                if p.opcode != Some(0x64) {
                    return None;
                }
                let sm = crate::wire_client::decode_system_message(&p.body).ok()?;
                if sm.message_id != 95 {
                    return None;
                }
                match sm.params.first() {
                    Some(crate::wire_client::SysMsgParam::Int { value, .. }) => Some(*value),
                    _ => None,
                }
            })
        };

        let target_mob_id = 600;
        let target_mob_spot = (104_228, 81_860, -2_608);
        admin_teleport_and_appear(&mut th, target_mob_spot.0, target_mob_spot.1, target_mob_spot.2, timeout).map_err(|e| format!("th_tp_spot: {e}"))?;
        let mut killed = std::collections::HashSet::new();
        let mut overhit_361 = false;
        let mut overhit_exp_val: Option<i32> = None;
        let mut diag = String::new();
        let mut known_mobs: Vec<(i32, i32, i32, i32)> = Vec::new();
        let sync_gone = |c: &C4WireClient, dead: &mut std::collections::HashSet<i32>| {
            for p in c.packet_log() {
                if p.opcode == Some(0x06) && p.body.len() >= 5 {
                    dead.insert(i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]));
                }
            }
        };
        let collect_mobs = |c: &C4WireClient, exclude: &std::collections::HashSet<i32>| -> Vec<(i32, i32, i32, i32)> {
            let mut live: Vec<(i32, i32, i32, i32)> = Vec::new();
            for p in c.packet_log() {
                if p.opcode == Some(0x16)
                    && let Ok(n) = crate::wire_client::decode_npc_info_header(&p.body)
                    && n.template_id == target_mob_id
                    && !exclude.contains(&n.object_id)
                {
                    live.retain(|(id, _, _, _)| *id != n.object_id);
                    live.push((n.object_id, n.x, n.y, n.z));
                } else if matches!(p.opcode, Some(0x06 | 0x12)) && p.body.len() >= 5 {
                    let oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                    live.retain(|(id, _, _, _)| *id != oid);
                }
            }
            live
        };
        let th_id = th.actor_id().ok_or("missing th actor_id")?;
        let stop_and_wait_deselect = |c: &mut C4WireClient, origin: (i32, i32, i32)| {
            let seq_cancel = c.next_seq();
            let _ = stop_auto_attack(c, origin);
            let _ = c.wait_packet(seq_cancel, Duration::from_secs(2), |p| p.opcode == Some(0x2a));
        };
        for attempt in 0..8 {
            sync_gone(&th, &mut killed);
            known_mobs.retain(|(id, _, _, _)| !killed.contains(id));
            if known_mobs.is_empty() {
                let _ = admin_teleport_and_appear(&mut th, target_mob_spot.0, target_mob_spot.1, target_mob_spot.2, timeout);
                th.pump(Duration::from_millis(300));
                sync_gone(&th, &mut killed);
                known_mobs = collect_mobs(&th, &killed);
                if known_mobs.is_empty() {
                    let m = wait_for_mob(&mut th, target_mob_id, false, &killed, 2500.0, timeout)
                        .map_err(|e| format!("{e} (prev={diag})"))?;
                    known_mobs.push((m.object_id, m.x, m.y, m.z));
                }
            }
            let (mob_id, mx, my, mz) = known_mobs.remove(0);
            admin_teleport_and_appear(&mut th, mx + 20, my, mz, timeout)
                .map_err(|e| format!("th_tp_mob_{attempt}: {e} (prev={diag})"))?;
            let seq_sel = th.next_seq();
            if let Err(e) = select_target(&mut th, mob_id, mx, my, mz, timeout) {
                let hp_now = latest_actor_hp(&th, th_id, 0);
                diag = format!("{diag} | attempt={attempt},sel_err={e},hp={hp_now:?}");
                known_mobs.clear();
                continue;
            }
            // Effective CON-scaled Karul Bugbear maxHp is 1527 while non-crit Deadly Blow (263) hits ~1355..1401.
            // Melee auto-attacks report StatusUpdate (0x0e) rather than SystemMessage 35, so poll mob HP directly
            // and stop chipping once remaining HP <= 1100 so a landed blow guarantees a killing overhit.
            let mut mob_hp = latest_actor_hp(&th, mob_id, seq_sel);
            if mob_hp.is_none_or(|hp| hp > 1100) {
                let seq_chip = th.next_seq();
                th.attack(mob_id, mx, my, mz, false)?;
                let chip_deadline = Instant::now() + Duration::from_secs(6);
                let mut chip_died = false;
                let mut mob_gone = false;
                let mut th_dead = false;
                while Instant::now() < chip_deadline {
                    th.pump(Duration::from_millis(80));
                    for p in th.packets_from(seq_chip) {
                        if p.body.len() >= 5 {
                            let oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                            if p.opcode == Some(0x06) && oid == mob_id {
                                chip_died = true;
                            } else if p.opcode == Some(0x06) && oid == th_id {
                                th_dead = true;
                            } else if p.opcode == Some(0x12) && oid == mob_id {
                                mob_gone = true;
                            }
                        }
                    }
                    mob_hp = latest_actor_hp(&th, mob_id, seq_sel);
                    if chip_died || mob_gone || th_dead || mob_hp.is_some_and(|hp| hp <= 1100) {
                        break;
                    }
                }
                if th_dead {
                    return Err(format!("th died during chip attempt={attempt},mob_hp={mob_hp:?},prev={diag}"));
                }
                stop_and_wait_deselect(&mut th, (mx, my, mz));
                if chip_died {
                    killed.insert(mob_id);
                    diag = format!("{diag} | attempt={attempt},chip_died,mob_hp={mob_hp:?}");
                    continue;
                }
                if mob_gone || mob_hp.is_none_or(|hp| hp > 1100) {
                    let hp_now = latest_actor_hp(&th, th_id, 0);
                    diag = format!("{diag} | attempt={attempt},chip_short,mob_hp={mob_hp:?},gone={mob_gone},hp={hp_now:?}");
                    known_mobs.clear();
                    continue;
                }
                // Wait past the previous melee swing end so skill_use(263) is never rejected as mid-swing.
                th.pump(Duration::from_millis(900));
                let seq_resel = th.next_seq();
                if let Err(e) = select_target(&mut th, mob_id, mx, my, mz, timeout) {
                    let ops: Vec<Option<u8>> = th.packets_from(seq_resel).map(|p| p.opcode).collect();
                    let hp_now = latest_actor_hp(&th, th_id, 0);
                    diag = format!("{diag} | attempt={attempt},resel_err={e},mob_hp={mob_hp:?},hp={hp_now:?},ops={ops:?}");
                    known_mobs.clear();
                    continue;
                }
            }
            let seq_blow = th.next_seq();
            th.skill_use(263, false, false)?;
            let got_die = wait_for_die_on(&mut th, seq_blow, mob_id, Duration::from_secs(4)).is_ok();
            th.pump(Duration::from_millis(250));
            if got_die {
                killed.insert(mob_id);
                overhit_361 = th.packets_from(seq_blow).any(|p| {
                    p.opcode == Some(0x64)
                        && crate::wire_client::decode_system_message(&p.body)
                            .is_ok_and(|sm| sm.message_id == 361)
                });
                overhit_exp_val = extract_exp_95(&th, seq_blow);
                diag = format!("{diag} | attempt={attempt},sid=263,die=true,mob_hp={mob_hp:?},361={overhit_361},exp={overhit_exp_val:?}");
                if overhit_361 && overhit_exp_val.is_some_and(|v| v > 0) {
                    break;
                }
                let _ = admin_teleport_and_appear(&mut th, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                known_mobs.clear();
                th.pump(Duration::from_millis(11_200));
            } else {
                let msgs: Vec<(i32, Vec<i32>)> = th.packets_from(seq_blow).filter(|p| p.opcode == Some(0x64)).filter_map(|p| crate::wire_client::decode_system_message(&p.body).ok().map(|m| (m.message_id, m.params.iter().filter_map(|x| match x { crate::wire_client::SysMsgParam::Int { value, .. } => Some(*value), _ => None }).collect()))).collect();
                let hp_now = latest_actor_hp(&th, th_id, 0);
                diag = format!("{diag} | attempt={attempt},sid=263,die=false,mob_hp={mob_hp:?},hp={hp_now:?},msgs={msgs:?}");
                stop_and_wait_deselect(&mut th, (mx, my, mz));
                let _ = admin_teleport_and_appear(&mut th, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                known_mobs.clear();
                th.pump(Duration::from_millis(11_200));
            }
        }
        let exp_overhit = overhit_exp_val.unwrap_or(0);
        if !overhit_361 || exp_overhit <= 0 {
            return Err(format!("live blow overhit failed: {diag}"));
        }
        let _ = th.auto_soulshot(1464, false);
        let _ = admin_teleport_and_appear(&mut th, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
        // Negative control: fresh full-HP Lv52 TH with identical Crystal Dagger (228) + Soulshot C (1464)
        // kills same template (600, 1527 HP) with plain auto-attack -> NO 361 and strictly less EXP.
        let (mut th_neg, _) = login_or_create_char(game_port, "headless_bo2", "HeadlessBo2", 0, timeout)?;
        let th_neg_id = th_neg.actor_id().ok_or("missing th_neg actor_id")?;
        admin_set_level(&mut th_neg, 20, timeout)?;
        admin_change_class(&mut th_neg, ROGUE_CLASS_ID, timeout)?;
        admin_set_level(&mut th_neg, 52, timeout)?;
        admin_change_class(&mut th_neg, 8, timeout)?;
        admin_give_adena(&mut th_neg, "HeadlessBo2", 10_000_000, timeout)?;
        let neg_wpns = admin_shop_buy(&mut th_neg, "weapon-c", 228, 1, timeout)?;
        let neg_dagger = neg_wpns.iter().find(|i| i.item_id == 228).ok_or("neg Crystal Dagger (228) missing")?;
        th_neg.use_item(neg_dagger.object_id)?;
        let _ = admin_shop_buy(&mut th_neg, "supply-soulshots", 1464, 200, timeout)?;
        th_neg.auto_soulshot(1464, true)?;
        th_neg.pump(Duration::from_millis(150));
        sync_gone(&th, &mut killed);
        admin_teleport_and_appear(&mut th_neg, target_mob_spot.0, target_mob_spot.1, target_mob_spot.2, timeout).map_err(|e| format!("auto_tp_spot: {e}"))?;
        let mob_neg = wait_for_mob(&mut th_neg, target_mob_id, false, &killed, 2500.0, timeout).map_err(|e| format!("auto_wait_mob: {e}"))?;
        admin_teleport_and_appear(&mut th_neg, mob_neg.x + 20, mob_neg.y, mob_neg.z, timeout).map_err(|e| format!("auto_tp_mob: {e}"))?;
        let seq_neg_sel = th_neg.next_seq();
        select_target(&mut th_neg, mob_neg.object_id, mob_neg.x, mob_neg.y, mob_neg.z, timeout).map_err(|e| format!("auto_sel_mob: {e}"))?;
        let seq_auto = th_neg.next_seq();
        th_neg.attack(mob_neg.object_id, mob_neg.x, mob_neg.y, mob_neg.z, false)?;
        if let Err(e) = wait_for_die_on(&mut th_neg, seq_auto, mob_neg.object_id, Duration::from_secs(40)) {
            let neg_hp = latest_actor_hp(&th_neg, th_neg_id, 0);
            let mob_hp = latest_actor_hp(&th_neg, mob_neg.object_id, seq_neg_sel);
            let neg_dead = th_neg.packets_from(seq_auto).any(|p| p.opcode == Some(0x06) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == th_neg_id);
            let atks: Vec<(i32, i32, u8)> = th_neg.packets_from(seq_auto).filter(|p| p.opcode == Some(0x05) && p.body.len() >= 21).filter_map(|p| {
                let att = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                if att != th_neg_id { return None; }
                let tgt = i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                let dmg = i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]);
                let flags = p.body[13];
                Some((tgt, dmg, flags))
            }).collect();
            let msgs: Vec<i32> = th_neg.packets_from(seq_auto).filter(|p| p.opcode == Some(0x64)).filter_map(|p| crate::wire_client::decode_system_message(&p.body).ok().map(|m| m.message_id)).collect();
            let mob_pos: Vec<(i32, i32)> = th_neg.packets_from(seq_auto).filter(|p| p.opcode == Some(0x01) && p.body.len() >= 13 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mob_neg.object_id).map(|p| (i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]), i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]))).collect();
            let th_moves: Vec<(i32, i32)> = th_neg.packets_from(seq_auto).filter(|p| p.opcode == Some(0x01) && p.body.len() >= 13 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == th_neg_id).map(|p| (i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]), i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]))).collect();
            let ops: Vec<Option<u8>> = th_neg.packets_from(seq_auto).map(|p| p.opcode).collect();
            return Err(format!("auto_attack negative control failed: {e} (th_neg_hp={neg_hp:?}, neg_dead={neg_dead}, mob_hp={mob_hp:?}, th_atks={atks:?}, msgs={msgs:?}, mob_moves={mob_pos:?}, th_moves={th_moves:?}, op_count={})", ops.len()));
        }
        th_neg.pump(Duration::from_millis(250));
        let _ = stop_auto_attack(&mut th_neg, (mob_neg.x, mob_neg.y, mob_neg.z));
        if th_neg.packets_from(seq_auto).any(|p| {
            p.opcode == Some(0x64)
                && crate::wire_client::decode_system_message(&p.body)
                    .is_ok_and(|sm| sm.message_id == 361)
        }) {
            return Err("auto-attack kill emitted Over-hit SystemMessage 361".to_string());
        }
        let exp_auto = extract_exp_95(&th_neg, seq_auto).unwrap_or(0);
        th_neg.logout_graceful(Duration::from_secs(2));
        if exp_auto <= 0 || exp_overhit <= exp_auto {
            return Err(format!(
                "live blow overhit EXP bonus missing: overhit={exp_overhit}, auto={exp_auto}"
            ));
        }
        // Raise TH back to Lv74 for Part C Bleed (96) lv6.
        admin_set_level(&mut th, 74, timeout).map_err(|e| format!("th_set_lv74: {e}"))?;

        // B. Live Shield block (front with shield -> HITFLAG_SHLD 0x40; unshielded / behind / bow -> 0 blocks).
        let (mut shd, _) = login_or_create_char(game_port, "headless_shd", "HeadlessShD", 0, timeout)?;
        let (mut sha, _) = login_or_create_char(game_port, "headless_sha", "HeadlessShA", 0, timeout)?;
        let shd_id = shd.actor_id().ok_or("missing shd actor_id")?;
        let sha_id = sha.actor_id().ok_or("missing sha actor_id")?;
        admin_set_level(&mut shd, 20, timeout)?;
        admin_change_class(&mut shd, KNIGHT_CLASS_ID, timeout)?;
        admin_set_level(&mut shd, 60, timeout)?;
        admin_change_class(&mut shd, 5, timeout)?;
        admin_give_adena(&mut shd, "HeadlessShD", 500_000, timeout)?;
        let sh_items = admin_shop_buy(&mut shd, "armor-none", 18, 1, timeout)?;
        let shield_obj = sh_items.iter().find(|i| i.item_id == 18).ok_or("Leather Shield (18) missing")?.object_id;
        shd.use_item(shield_obj)?;
        shd.pump(Duration::from_millis(150));

        admin_set_level(&mut sha, 60, timeout)?;
        admin_give_adena(&mut sha, "HeadlessShA", 500_000, timeout)?;
        let sha_dag = admin_shop_buy(&mut sha, "weapon-none", 10, 1, timeout)?
            .into_iter().find(|i| i.item_id == 10).ok_or("sha dagger 10 missing")?.object_id;
        let sha_bow = admin_shop_buy(&mut sha, "weapon-none", SHORT_BOW_ID, 1, timeout)?
            .into_iter().find(|i| i.item_id == SHORT_BOW_ID).ok_or("sha bow 13 missing")?.object_id;
        let sha_arr = admin_shop_buy(&mut sha, "supply-arrows", WOODEN_ARROW_ID, 100, timeout)?
            .into_iter().find(|i| i.item_id == WOODEN_ARROW_ID).ok_or("sha arrow 17 missing")?.object_id;
        sha.use_item(sha_dag)?;
        sha.pump(Duration::from_millis(150));

        admin_teleport_and_appear(&mut shd, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(|e| format!("shd_tp: {e}"))?;
        set_actor_heading(&mut shd, OPEN_SPOT, 0, timeout).map_err(|e| format!("shd_heading: {e}"))?;
        admin_teleport_and_appear(&mut sha, OPEN_SPOT.0 + 25, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(|e| format!("sha_tp_front: {e}"))?;
        select_target(&mut sha, shd_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(|e| format!("sha_sel_shd: {e}"))?;
        let front_hits = collect_melee_attacks(
            &mut sha, sha_id, shd_id, OPEN_SPOT, true, 40,
            Some(l2_hot_combat_core::HITFLAG_SHLD), Duration::from_secs(28),
        );
        if !front_hits.iter().any(|h| (h.flags & l2_hot_combat_core::HITFLAG_SHLD) != 0) {
            return Err(format!("shielded Paladin front melee saw 0 blocks in {} swings", front_hits.len()));
        }

        // Negative control 1: unshielded front melee -> 0 blocks across landed hits.
        shd.use_item(shield_obj)?;
        shd.pump(Duration::from_millis(150));
        let unsh_hits = collect_melee_attacks(
            &mut sha, sha_id, shd_id, OPEN_SPOT, true, 12, None, Duration::from_secs(12),
        );
        let unsh_landed: Vec<_> = unsh_hits.iter().filter(|h| (h.flags & 0x80) == 0).collect();
        if unsh_landed.is_empty() || unsh_landed.iter().any(|h| (h.flags & l2_hot_combat_core::HITFLAG_SHLD) != 0) {
            return Err(format!("unshielded shield negative control failed: landed={} blocks={}", unsh_landed.len(), unsh_landed.iter().filter(|h| (h.flags & 0x40) != 0).count()));
        }

        // Negative control 2: behind shielded Paladin (no Aegis) -> 0 blocks.
        shd.use_item(shield_obj)?;
        shd.pump(Duration::from_millis(150));
        set_actor_heading(&mut shd, OPEN_SPOT, 0, timeout).map_err(|e| format!("shd_heading: {e}"))?;
        admin_teleport_and_appear(&mut sha, OPEN_SPOT.0 - 25, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(|e| format!("sha_tp_behind: {e}"))?;
        select_target(&mut sha, shd_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(|e| format!("sha_sel_shd: {e}"))?;
        let behind_hits = collect_melee_attacks(
            &mut sha, sha_id, shd_id, OPEN_SPOT, true, 12, None, Duration::from_secs(12),
        );
        let behind_landed: Vec<_> = behind_hits.iter().filter(|h| (h.flags & 0x80) == 0).collect();
        if behind_landed.is_empty() || behind_landed.iter().any(|h| (h.flags & l2_hot_combat_core::HITFLAG_SHLD) != 0) {
            return Err(format!("behind shield negative control failed: landed={} blocks={}", behind_landed.len(), behind_landed.iter().filter(|h| (h.flags & 0x40) != 0).count()));
        }

        // Positive control 2 (C4 shield blocks arrows): bow against front shielded Paladin -> HITFLAG_SHLD (0x40).
        sha.use_item(sha_bow)?;
        sha.use_item(sha_arr)?;
        sha.pump(Duration::from_millis(150));
        admin_teleport_and_appear(&mut sha, OPEN_SPOT.0 + 180, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(|e| format!("sha_tp_bow: {e}"))?;
        set_actor_heading(&mut shd, OPEN_SPOT, 0, timeout).map_err(|e| format!("shd_heading: {e}"))?;
        select_target(&mut sha, shd_id, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout).map_err(|e| format!("sha_sel_shd: {e}"))?;
        let bow_hits = collect_melee_attacks(
            &mut sha, sha_id, shd_id, OPEN_SPOT, true, 40,
            Some(l2_hot_combat_core::HITFLAG_SHLD), Duration::from_secs(28),
        );
        if !bow_hits.iter().any(|h| (h.flags & l2_hot_combat_core::HITFLAG_SHLD) != 0) {
            return Err(format!("shielded Paladin front bow saw 0 blocks in {} shots", bow_hits.len()));
        }
        // Negative control 3: bow against unshielded Paladin -> 0 blocks across landed shots.
        shd.use_item(shield_obj)?;
        shd.pump(Duration::from_millis(150));
        let bow_unsh_hits = collect_melee_attacks(
            &mut sha, sha_id, shd_id, OPEN_SPOT, true, 10, None, Duration::from_secs(24),
        );
        let bow_unsh_landed: Vec<_> = bow_unsh_hits.iter().filter(|h| (h.flags & 0x80) == 0).collect();
        if bow_unsh_landed.is_empty() || bow_unsh_landed.iter().any(|h| (h.flags & l2_hot_combat_core::HITFLAG_SHLD) != 0) {
            return Err(format!("unshielded bow negative control failed: landed={} blocks={}", bow_unsh_landed.len(), bow_unsh_landed.iter().filter(|h| (h.flags & 0x40) != 0).count()));
        }
        shd.logout_graceful(Duration::from_secs(2));
        sha.logout_graceful(Duration::from_secs(2));

        // C. Live Negate/Cleanse slot-level filter (Purify 1018 vs Sting 223 + Bleed 96).
        // Use Elven Mystic (25, CON=24) as target so CON bleed resistance does not starve Sting (223) retries.
        let (mut ngt, _) = login_or_create_char(game_port, "headless_ngt", "HeadlessNgT", 25, timeout)?;
        let (mut ngd, _) = login_or_create_char(game_port, "headless_ngd", "HeadlessNgD", 31, timeout)?;
        let ngt_id = ngt.actor_id().ok_or("missing ngt actor_id")?;

        admin_set_level(&mut ngt, 40, timeout)?;
        admin_set_level(&mut ngd, 20, timeout)?;
        admin_change_class(&mut ngd, 35, timeout)?;
        admin_set_level(&mut ngd, 40, timeout)?;
        admin_change_class(&mut ngd, 36, timeout)?; // Sting 223 lv13..15 -> slot_level 3
        admin_give_adena(&mut ngd, "HeadlessNgD", 500_000, timeout)?;
        let ngd_dag = admin_shop_buy(&mut ngd, "weapon-none", 10, 1, timeout)?
            .into_iter().find(|i| i.item_id == 10).ok_or("ngd dagger 10 missing")?.object_id;
        ngd.use_item(ngd_dag)?;
        ngd.pump(Duration::from_millis(150));

        let ng_spot = (OPEN_SPOT.0 + 400, OPEN_SPOT.1, OPEN_SPOT.2);
        // Pre-login, pre-level, and pre-position all 5 Bishops before applying timed debuffs
        // so negative- and positive-control Purify casts execute well inside the 20s duration window.
        let spawn_bishop = |acc: &str, name: &str, lv: i32, dx: i32| -> Result<C4WireClient, String> {
            let (mut b, _) = login_or_create_char(game_port, acc, name, HUMAN_MYSTIC_CLASS_ID, timeout)?;
            admin_set_level(&mut b, 20, timeout)?;
            admin_change_class(&mut b, CLERIC_CLASS_ID, timeout)?;
            admin_set_level(&mut b, lv, timeout)?;
            admin_change_class(&mut b, 16, timeout)?;
            admin_teleport_and_appear(&mut b, ng_spot.0 + dx, ng_spot.1, ng_spot.2, timeout).map_err(|e| format!("bishop_{name}_tp: {e}"))?;
            Ok(b)
        };
        let mut ngb = spawn_bishop("headless_ngb", "HeadlessNgB", 44, 60)?;   // Purify lv1 (cap 3)
        let mut ngb2 = spawn_bishop("headless_nb2", "HeadlessNb2", 44, 70)?;  // Purify lv1 (cap 3)
        let mut ngb3 = spawn_bishop("headless_nb3", "HeadlessNb3", 52, 80)?;  // Purify lv2 (cap 7)
        let mut ngb4 = spawn_bishop("headless_nb4", "HeadlessNb4", 52, 90)?;  // Purify lv2 (cap 7)
        let mut ngb5 = spawn_bishop("headless_nb5", "HeadlessNb5", 62, 100)?; // Purify lv3 (cap 9)

        admin_teleport_and_appear(&mut ngt, ng_spot.0, ng_spot.1, ng_spot.2, timeout).map_err(|e| format!("ngt_tp: {e}"))?;
        admin_teleport_and_appear(&mut ngd, ng_spot.0 + 25, ng_spot.1, ng_spot.2, timeout).map_err(|e| format!("ngd_tp: {e}"))?;
        admin_teleport_and_appear(&mut th, ng_spot.0 - 25, ng_spot.1, ng_spot.2, timeout).map_err(|e| format!("th_ng_tp: {e}"))?;

        let heal_ngt = |healer: &mut C4WireClient| {
            let healer_id = healer.actor_id().unwrap_or(0);
            if select_target(healer, ngt_id, ng_spot.0, ng_spot.1, ng_spot.2, timeout).is_err() {
                return;
            }
            let seq_h = healer.next_seq();
            if healer.skill_use(1218, false, false).is_ok() {
                let _ = healer.wait_packet(seq_h, Duration::from_secs(6), |p| {
                    p.opcode == Some(0x76)
                        && p.body.len() >= 13
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == healer_id
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 1218
                });
                healer.pump(Duration::from_millis(150));
            }
        };
        let apply_debuff_live = |caster: &mut C4WireClient, tgt: &mut C4WireClient, mut healer: Option<&mut C4WireClient>, sid: i32, tries: usize| -> Result<(), String> {
            select_target(caster, ngt_id, ng_spot.0, ng_spot.1, ng_spot.2, timeout).map_err(|e| format!("apply_debuff_{sid}_sel: {e}"))?;
            let mut last_diag = String::new();
            for attempt in 0..tries {
                if let Some(h) = healer.as_deref_mut()
                    && latest_actor_hp(tgt, ngt_id, 0).is_some_and(|hp| hp < 1200)
                {
                    heal_ngt(h);
                }
                let seq_c = caster.next_seq();
                let seq_t = tgt.next_seq();
                caster.skill_use(sid, true, false)?;
                let cast_0x48 = caster
                    .wait_packet(seq_c, Duration::from_secs(3), |p| {
                        p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == sid)
                    })
                    .is_ok();
                if wait_for_effect(tgt, seq_t, sid, Duration::from_secs(3)).is_ok() {
                    return Ok(());
                }
                let c_ops: Vec<Option<u8>> = caster.packets_from(seq_c).map(|p| p.opcode).collect();
                let c_msgs: Vec<i32> = caster
                    .packets_from(seq_c)
                    .filter(|p| p.opcode == Some(0x64))
                    .filter_map(|p| crate::wire_client::decode_system_message(&p.body).ok().map(|m| m.message_id))
                    .collect();
                let ngt_hp = latest_actor_hp(tgt, ngt_id, 0);
                let ngt_dead = tgt.packets_from(seq_t).any(|p| p.opcode == Some(0x06) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == ngt_id);
                last_diag = format!("attempt={attempt},0x48={cast_0x48},ops={c_ops:?},msgs={c_msgs:?},ngt_hp={ngt_hp:?},ngt_dead={ngt_dead}");
                if !cast_0x48 || ngt_dead {
                    break;
                }
                tgt.pump(Duration::from_millis(13_200));
                caster.pump(Duration::from_millis(100));
            }
            Err(format!("debuff {sid} never landed on HeadlessNgT in {tries} tries ({last_diag})"))
        };
        let cast_purify_and_check = |bishop: &mut C4WireClient, tgt: &mut C4WireClient, sid: i32, expect_removed: bool, label: &str| -> Result<(), String> {
            let bishop_id = bishop.actor_id().ok_or_else(|| format!("{label}: missing bishop actor_id"))?;
            select_target(bishop, ngt_id, ng_spot.0, ng_spot.1, ng_spot.2, timeout).map_err(|e| format!("{label}_sel_ngt: {e}"))?;
            let seq_t = tgt.next_seq();
            let seq_b = bishop.next_seq();
            bishop.skill_use(1018, false, false)?;
            if let Err(e) = bishop.wait_packet(seq_b, timeout, |p| p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1018)) {
                let ops: Vec<Option<u8>> = bishop.packets_from(seq_b).map(|p| p.opcode).collect();
                let msgs: Vec<i32> = bishop.packets_from(seq_b).filter(|p| p.opcode == Some(0x64)).filter_map(|p| crate::wire_client::decode_system_message(&p.body).ok().map(|m| m.message_id)).collect();
                let ngt_hp = latest_actor_hp(tgt, ngt_id, 0);
                return Err(format!("{label}: Purify 1018 did not emit 0x48: {e} (ops={ops:?}, msgs={msgs:?}, ngt_hp={ngt_hp:?})"));
            }
            // Wait for Purify 1018 MagicSkillLaunched (0x76) so negative controls never pass before the 4s cast lands.
            bishop
                .wait_packet(seq_b, Duration::from_secs(8), |p| {
                    p.opcode == Some(0x76)
                        && p.body.len() >= 13
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == bishop_id
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == 1018
                })
                .map_err(|e| format!("{label}: Purify 1018 did not launch 0x76: {e}"))?;
            if expect_removed {
                tgt.wait_packet(seq_t, Duration::from_secs(4), |p| {
                    p.opcode == Some(0x7f)
                        && decode_abnormal_status_entries(&p.body).is_ok_and(|es| !es.iter().any(|e| e.0 == sid))
                })
                .map_err(|e| format!("{label}: expected skill {sid} removed from 0x7f: {e}"))?;
            } else {
                tgt.pump(Duration::from_millis(500));
                let dropped = tgt.packets_from(seq_t).any(|p| {
                    p.opcode == Some(0x7f)
                        && decode_abnormal_status_entries(&p.body).is_ok_and(|es| !es.iter().any(|e| e.0 == sid))
                });
                if dropped {
                    return Err(format!("{label}: skill {sid} was wrongly removed"));
                }
            }
            Ok(())
        };

        // 1) Sting lv13..15 (raw>>3, slot_level<=3) cleansed by Purify lv1 (cap 3).
        apply_debuff_live(&mut ngd, &mut ngt, Some(&mut ngb5), 223, 8)?;
        cast_purify_and_check(&mut ngb, &mut ngt, 223, true, "sting_lv13_purify_lv1")?;

        // 2) Bleed lv6 (slot_level=6) survives Purify lv1 (cap 3), cleansed by Purify lv2 (cap 7).
        apply_debuff_live(&mut th, &mut ngt, Some(&mut ngb5), 96, 8)?;
        cast_purify_and_check(&mut ngb2, &mut ngt, 96, false, "bleed_lv6_purify_lv1_keep")?;
        cast_purify_and_check(&mut ngb3, &mut ngt, 96, true, "bleed_lv6_purify_lv2_remove")?;

        // 3) Sting lv49 (slot_level=9, power 1218) survives Purify lv2 (cap 7), cleansed by Purify lv3 (cap 9).
        // Keep HeadlessNgT at Lv74 and healed by Bishop ngb5 (Greater Heal 1218) so Sting lv49 cannot kill it.
        admin_set_level(&mut ngt, 74, timeout)?;
        admin_set_level(&mut ngd, 74, timeout)?;
        heal_ngt(&mut ngb5);
        apply_debuff_live(&mut ngd, &mut ngt, Some(&mut ngb5), 223, 8)?;
        cast_purify_and_check(&mut ngb4, &mut ngt, 223, false, "sting_lv49_purify_lv2_keep")?;
        cast_purify_and_check(&mut ngb5, &mut ngt, 223, true, "sting_lv49_purify_lv3_remove")?;

        for mut c in [th, ngt, ngb, ngb2, ngb3, ngb4, ngb5, ngd] {
            c.logout_graceful(Duration::from_secs(2));
        }
        Ok(format!(
            "live blow overhit (msg 361, exp {exp_overhit}>{exp_auto} vs auto-attack), live shield block (front melee+bow vs unshielded/behind + block-first core), and live Purify slot-level filter (Sting lv13/lv49 + Bleed lv6) verified"
        ))
    })();
    drop(harness);
    live_res.map_err(|e| fail_ev("live blow overhit / shield / negate slot-level check failed", e))
}

fn check_new_1_12_buckets_quiver_race_fortune_unlock(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const CRYSTAL_A_ID: i32 = 1461;
    const MITHRIL_ARROW_ID: i32 = 1344;
    const THIEF_KEY_ID: i32 = 1661;
    const CHARM_LUCK_A_ID: i32 = 5806;
    const PAST_KNIGHT_ID: i32 = 956;
    const PAST_KNIGHT_SPOT: (i32, i32, i32) = (107_424, -894, -3_132);
    const GLUDIO_DOOR_ID: i32 = 19_210_001;
    const GLUDIO_DOOR_SPOT: (i32, i32, i32) = (-18_416, 113_100, -2_787);

    let mut gaps = Vec::new();
    // Core checks: Quiver 323 no longer hardcoded 450 & separate dance/song/music MP buckets.
    let quiver = resolve_rule(323, 1, "Quiver of Arrows: Grade A", 0.0, 0.0, false, -1.0);
    if quiver.create_item_count == Some(450.0) {
        gaps.push("quiver_323_still_fixed_450".to_string());
    }
    let mut mods = l2_hot_combat_core::effects::EffectStatModifiers::default();
    mods.apply_stat("danceMpConsumeRate", 0.8);
    if (mods.dance_mp_consume_mul - 0.8).abs() > 1e-9 || (mods.song_mp_consume_mul - 1.0).abs() > 1e-9 {
        gaps.push("dance_song_mp_buckets_not_separated".to_string());
    }
    mods.apply_stat("songMpConsumeRate", 0.7);
    if (mods.song_mp_consume_mul - 0.7).abs() > 1e-9 {
        gaps.push("song_mp_bucket_not_applied".to_string());
    }

    // 1. Live MP & reuse bucket (Arcane Agility 338: magicalMpConsumeMul 1.1, mReuseMul 0.9)
    let (mut wiz, _) = login_or_create_char(game_port, "headless_bk1", "HeadlessBk1", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let mp_res: Result<(), String> = (|| {
        admin_set_level(&mut wiz, 78, timeout)?;
        admin_change_class(&mut wiz, WIZARD_CLASS_ID, timeout)?;
        admin_change_class(&mut wiz, 14, timeout)?; // Warlock
        admin_change_class(&mut wiz, 96, timeout)?; // Arcana Lord (learns Arcane Agility 338)
        // Use single-level Mage Bane (1351, 70 MP, mp1=14 mp2=56, hit=4s) without Clarity/regen buffs
        // so Arcane Agility (338) magicalMpConsumeMul=1.1 (70 -> 77 MP) dominates any regen tick.
        admin_teleport_and_appear(&mut wiz, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
        let mob = wait_for_mob(&mut wiz, YOUNG_KELTIR_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        admin_teleport_and_appear(&mut wiz, mob.x + 120, mob.y, mob.z, timeout)?;
        select_target(&mut wiz, mob.object_id, mob.x, mob.y, mob.z, timeout)?;

        let wiz_id = wiz.actor_id().ok_or("missing wiz actor_id")?;
        let min_mp_since = |c: &C4WireClient, since: u64, fallback: i64| -> i64 {
            c.packets_from(since)
                .filter_map(|p| {
                    if p.opcode != Some(0x0e) {
                        return None;
                    }
                    let su = decode_status_update(&p.body).ok()?;
                    if su.object_id != wiz_id {
                        return None;
                    }
                    su.attrs.iter().find_map(|&(a, v)| (a == 0x0b).then_some(i64::from(v)))
                })
                .min()
                .unwrap_or(fallback)
        };
        let mp_b0 = latest_actor_mp(&wiz, wiz_id, 0).map(i64::from).ok_or("missing wiz baseline mp")?;
        let seq_b = wiz.next_seq();
        wiz.skill_use(1351, false, false)?;
        let msu_b = wiz
            .wait_packet(seq_b, Duration::from_secs(4), |p| {
                p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1351)
            })
            .map_err(|e| format!("baseline Mage Bane 1351: {e}"))?;
        let msu_before = decode_magic_skill_use(&msu_b.body).map_err(|e| format!("{e}"))?;
        wiz.wait_packet(seq_b, Duration::from_secs(6), |p| {
            p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, wiz_id, 1351)
        })
        .map_err(|e| format!("baseline Mage Bane 1351 launch 0x76: {e}"))?;
        wiz.pump(Duration::from_millis(900));
        let mp_b1 = min_mp_since(&wiz, seq_b, mp_b0);
        let mp_cost_before = mp_b0 - mp_b1;
        wiz.pump(Duration::from_millis(u64::try_from(msu_before.reuse_ms).unwrap_or(0).max(1000) + 1200));

        // Toggle Arcane Agility (338) ON
        let seq_t = wiz.next_seq();
        wiz.skill_use(338, false, false)?;
        wait_for_effect(&mut wiz, seq_t, 338, Duration::from_secs(3))
            .map_err(|e| format!("Arcane Agility 338 effect missing: {e}"))?;
        wiz.pump(Duration::from_millis(200));

        let mob2 = wait_for_mob(&mut wiz, YOUNG_KELTIR_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        admin_teleport_and_appear(&mut wiz, mob2.x + 120, mob2.y, mob2.z, timeout)?;
        select_target(&mut wiz, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout)?;
        let mp_a0 = latest_actor_mp(&wiz, wiz_id, 0).map(i64::from).ok_or("missing wiz buffed mp")?;
        let seq_a = wiz.next_seq();
        wiz.skill_use(1351, false, false)?;
        let msu_a = wiz
            .wait_packet(seq_a, Duration::from_secs(4), |p| {
                p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1351)
            })
            .map_err(|e| format!("buffed Mage Bane 1351: {e}"))?;
        let msu_after = decode_magic_skill_use(&msu_a.body).map_err(|e| format!("{e}"))?;
        wiz.wait_packet(seq_a, Duration::from_secs(6), |p| {
            p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, wiz_id, 1351)
        })
        .map_err(|e| format!("buffed Mage Bane 1351 launch 0x76: {e}"))?;
        wiz.pump(Duration::from_millis(900));
        let mp_a1 = min_mp_since(&wiz, seq_a, mp_a0);
        let mp_cost_after = mp_a0 - mp_a1;
        if msu_after.reuse_ms >= msu_before.reuse_ms {
            gaps.push(format!("arcane_agility_338_did_not_reduce_magic_reuse({} -> {})", msu_before.reuse_ms, msu_after.reuse_ms));
        }
        if msu_after.hit_time_ms >= msu_before.hit_time_ms {
            gaps.push(format!("arcane_agility_338_did_not_reduce_cast_time({} -> {})", msu_before.hit_time_ms, msu_after.hit_time_ms));
        }
        if mp_cost_before <= 0 || mp_cost_after - mp_cost_before < 4 {
            gaps.push(format!("arcane_agility_338_did_not_increase_magic_mp_cost({mp_cost_before} -> {mp_cost_after})"));
        }
        Ok(())
    })();
    wiz.logout_graceful(Duration::from_secs(2));
    mp_res.map_err(fail_msg)?;

    // 1b. Live physical vs magic MP/reuse bucket isolation (Song of Champion 364: pReuseMul=0.7, physicalMpConsumeMul=0.8)
    let (mut sws, _) = login_or_create_char(game_port, "headless_bk1p", "HeadlessBk1p", 18, timeout)
        .map_err(fail_msg)?;
    let p_res: Result<(), String> = (|| {
        admin_set_level(&mut sws, 78, timeout)?;
        admin_change_class(&mut sws, 19, timeout)?; // Elven Knight
        admin_change_class(&mut sws, 21, timeout)?; // Swordsinger
        admin_change_class(&mut sws, 100, timeout)?; // Sword Muse (learns Song of Champion 364)
        let sws_id = sws.actor_id().ok_or("missing sws actor_id")?;
        let measure_self_skill = |c: &mut C4WireClient, skill_id: i32, is_magic: bool, label: &str| -> Result<(i32, i64), String> {
            if latest_actor_mp(c, sws_id, 0).unwrap_or(500) < 200 {
                refill_mp_fixture(c, sws_id, timeout)?;
            }
            let mp0 = latest_actor_mp(c, sws_id, 0).map(i64::from).ok_or_else(|| format!("missing sws mp before {label}"))?;
            let seq = c.next_seq();
            c.skill_use(skill_id, false, false)?;
            let msu_pkt = c
                .wait_packet(seq, Duration::from_secs(4), |p| {
                    p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == skill_id)
                })
                .map_err(|e| format!("{label} ({skill_id}) 0x48 missing: {e}"))?;
            let msu = decode_magic_skill_use(&msu_pkt.body).map_err(|e| format!("{e}"))?;
            if is_magic {
                c.wait_packet(seq, Duration::from_secs(6), |p| {
                    p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, sws_id, skill_id)
                })
                .map_err(|e| format!("{label} ({skill_id}) 0x76 missing: {e}"))?;
            }
            wait_for_effect(c, seq, skill_id, Duration::from_secs(6))
                .map_err(|e| format!("{label} ({skill_id}) effect missing: {e}"))?;
            c.pump(Duration::from_millis(600));
            let mp1 = c
                .packets_from(seq)
                .filter_map(|p| {
                    if p.opcode != Some(0x0e) { return None; }
                    let su = decode_status_update(&p.body).ok()?;
                    if su.object_id != sws_id { return None; }
                    su.attrs.iter().find_map(|&(a, v)| (a == 0x0b).then_some(i64::from(v)))
                })
                .min()
                .unwrap_or(mp0);
            Ok((msu.reuse_ms, mp0 - mp1))
        };
        let (phys_reuse_0, phys_mp_0) = measure_self_skill(&mut sws, 112, false, "deflect_arrow_base")?;
        let (mag_reuse_0, mag_mp_0) = measure_self_skill(&mut sws, 230, true, "sprint_base")?;
        let seq_soc = sws.next_seq();
        sws.skill_use(364, false, false)?;
        wait_for_effect(&mut sws, seq_soc, 364, Duration::from_secs(6))
            .map_err(|e| format!("Song of Champion 364 effect missing: {e}"))?;
        sws.pump(Duration::from_millis(200));
        // Clear cooldowns by waiting reuse window so both skills are castable under 364.
        sws.pump(Duration::from_millis(10_500));
        let (phys_reuse_1, phys_mp_1) = measure_self_skill(&mut sws, 112, false, "deflect_arrow_soc")?;
        let (mag_reuse_1, mag_mp_1) = measure_self_skill(&mut sws, 230, true, "sprint_soc")?;
        if phys_reuse_1 >= phys_reuse_0 {
            gaps.push(format!("song_champion_364_did_not_reduce_physical_reuse({phys_reuse_0} -> {phys_reuse_1})"));
        }
        if phys_mp_0 <= 0 || phys_mp_0 - phys_mp_1 < 4 {
            gaps.push(format!("song_champion_364_did_not_reduce_physical_mp({phys_mp_0} -> {phys_mp_1})"));
        }
        if mag_reuse_1 != mag_reuse_0 {
            gaps.push(format!("song_champion_364_leaked_into_magic_reuse({mag_reuse_0} -> {mag_reuse_1})"));
        }
        if mag_mp_0 - mag_mp_1 >= 4 {
            gaps.push(format!("song_champion_364_leaked_into_magic_mp({mag_mp_0} -> {mag_mp_1})"));
        }
        Ok(())
    })();
    sws.logout_graceful(Duration::from_secs(2));
    p_res.map_err(fail_msg)?;

    // 2. Live Quiver of Arrow: Grade A (323) weighted random (450/900/1800)
    let (mut he, _) = login_or_create_char(game_port, "headless_bk2", "HeadlessBk2", 0, timeout)
        .map_err(fail_msg)?;
    let q_res: Result<(), String> = (|| {
        admin_set_level(&mut he, 66, timeout)?;
        admin_change_class(&mut he, ROGUE_CLASS_ID, timeout)?;
        admin_change_class(&mut he, HAWKEYE_CLASS_ID, timeout)?;
        admin_give_adena(&mut he, "HeadlessBk2", 5_000_000, timeout)?;

        // Negative control: 0 A-Grade Crystals -> rejected.
        let seq_nq = he.next_seq();
        he.skill_use(323, false, false)?;
        if he.wait_packet(seq_nq, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("quiver_323_without_crystal_not_rejected".to_string());
        }

        let _ = admin_shop_buy(&mut he, "supply-crystals", CRYSTAL_A_ID, 2, timeout)?;
        let mut seen_counts = BTreeSet::new();
        // Cast 0 on `he`: verify 30-min canonical C4 reuse (~1800s) and immediate cooldown rejection.
        let aid0 = he.actor_id().ok_or("missing he actor_id")?;
        if latest_actor_mp(&he, aid0, 0).unwrap_or(500) < 180 {
            refill_mp_fixture(&mut he, aid0, timeout)?;
        }
        let c0_before = read_item_amount_ro(db_path, "HeadlessBk2", CRYSTAL_A_ID)?;
        let a0_before = read_item_amount_ro(db_path, "HeadlessBk2", MITHRIL_ARROW_ID)?;
        let seq_q0 = he.next_seq();
        he.skill_use(323, false, false)?;
        let q0_pkt = he
            .wait_packet(seq_q0, Duration::from_secs(4), |p| {
                p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 323)
            })
            .map_err(|e| format!("quiver 323 cast 0: {e}"))?;
        let q0_msu = decode_magic_skill_use(&q0_pkt.body).map_err(|e| format!("decode quiver 0x48: {e}"))?;
        if q0_msu.reuse_ms < 1_000_000 {
            gaps.push(format!("quiver_323_reuse_too_short({}ms, expected ~1800000ms)", q0_msu.reuse_ms));
        }
        // Quiver 323 is a magic skill (`spell: true`), so Hawkeye (WIT=11, castSpd~213) takes ~4.7s.
        let q0_wait = Duration::from_millis(u64::try_from(q0_msu.hit_time_ms.max(3000)).unwrap_or(5000).saturating_add(3500));
        he.wait_packet(seq_q0, q0_wait, |p| {
            p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, aid0, 323)
        })
        .map_err(|e| format!("quiver 323 cast 0 launch 0x76 (hit_time={}ms): {e}", q0_msu.hit_time_ms))?;
        he.pump(Duration::from_millis(900));
        let c0_after = read_item_amount_ro(db_path, "HeadlessBk2", CRYSTAL_A_ID)?;
        let a0_after = read_item_amount_ro(db_path, "HeadlessBk2", MITHRIL_ARROW_ID)?;
        let g0 = a0_after - a0_before;
        if c0_before - c0_after != 1 {
            gaps.push(format!("quiver_323_crystal_delta_{}", c0_before - c0_after));
        }
        if !matches!(g0, 450 | 900 | 1800) {
            gaps.push(format!("quiver_323_invalid_arrow_count_{g0}"));
        }
        seen_counts.insert(g0);
        // Negative control: immediate recast on `he` while on 30-min reuse MUST reject with 0x25.
        let seq_qcd = he.next_seq();
        he.skill_use(323, false, false)?;
        if he.wait_packet(seq_qcd, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("quiver_323_cooldown_recast_not_rejected".to_string());
        }
        // Remaining 9 casts use fresh Hawkeyes so each obeys canonical 30-min reuse independently.
        for i in 1..10 {
            let acc = format!("headless_q{i}");
            let cname = format!("HeadlessQ{i}");
            let (mut hq, _) = login_or_create_char(game_port, &acc, &cname, 0, timeout)?;
            let step_res: Result<(), String> = (|| {
                admin_set_level(&mut hq, 66, timeout)?;
                admin_change_class(&mut hq, ROGUE_CLASS_ID, timeout)?;
                admin_change_class(&mut hq, HAWKEYE_CLASS_ID, timeout)?;
                admin_give_adena(&mut hq, &cname, 1_000_000, timeout)?;
                let _ = admin_shop_buy(&mut hq, "supply-crystals", CRYSTAL_A_ID, 1, timeout)?;
                let aid = hq.actor_id().ok_or("missing hq actor_id")?;
                if latest_actor_mp(&hq, aid, 0).unwrap_or(500) < 180 {
                    refill_mp_fixture(&mut hq, aid, timeout)?;
                }
                let c_before = read_item_amount_ro(db_path, &cname, CRYSTAL_A_ID)?;
                let a_before = read_item_amount_ro(db_path, &cname, MITHRIL_ARROW_ID)?;
                let seq_q = hq.next_seq();
                hq.skill_use(323, false, false)?;
                let q_pkt = hq.wait_packet(seq_q, Duration::from_secs(4), |p| {
                    p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 323)
                })
                .map_err(|e| format!("quiver 323 cast {i}: {e}"))?;
                let q_msu = decode_magic_skill_use(&q_pkt.body).map_err(|e| format!("decode quiver {i} 0x48: {e}"))?;
                let q_wait = Duration::from_millis(u64::try_from(q_msu.hit_time_ms.max(3000)).unwrap_or(5000).saturating_add(3500));
                hq.wait_packet(seq_q, q_wait, |p| {
                    p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, aid, 323)
                })
                .map_err(|e| format!("quiver 323 cast {i} launch 0x76 (hit_time={}ms): {e}", q_msu.hit_time_ms))?;
                hq.pump(Duration::from_millis(900));
                let c_after = read_item_amount_ro(db_path, &cname, CRYSTAL_A_ID)?;
                let a_after = read_item_amount_ro(db_path, &cname, MITHRIL_ARROW_ID)?;
                let gained = a_after - a_before;
                if c_before - c_after != 1 {
                    gaps.push(format!("quiver_323_crystal_delta_{}", c_before - c_after));
                }
                if !matches!(gained, 450 | 900 | 1800) {
                    gaps.push(format!("quiver_323_invalid_arrow_count_{gained}"));
                }
                seen_counts.insert(gained);
                Ok(())
            })();
            hq.logout_graceful(Duration::from_secs(1));
            step_res?;
        }
        if seen_counts.len() < 2 {
            gaps.push(format!("quiver_323_no_variance_across_10_casts({seen_counts:?})"));
        }
        Ok(())
    })();
    he.logout_graceful(Duration::from_secs(2));
    q_res.map_err(fail_msg)?;

    // 3. Live Race Restriction: Disrupt Undead (1031) rejects non-undead 545, hits undead 956!
    let (mut bp, _) = login_or_create_char(game_port, "headless_bk3", "HeadlessBk3", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let r_res: Result<(), String> = (|| {
        admin_set_level(&mut bp, 75, timeout)?;
        admin_change_class(&mut bp, CLERIC_CLASS_ID, timeout)?;
        admin_change_class(&mut bp, 16, timeout)?; // Bishop
        admin_full_buff(&mut bp, timeout)?;
        equip_mage_weapon_and_bssp(&mut bp, "HeadlessBk3", 20, timeout)?;

        // Negative control: non-undead Young Keltir (545)
        admin_teleport_and_appear(&mut bp, YOUNG_KELTIR_SPOT.0, YOUNG_KELTIR_SPOT.1, YOUNG_KELTIR_SPOT.2, timeout)?;
        let non_u = wait_for_mob(&mut bp, YOUNG_KELTIR_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        select_target(&mut bp, non_u.object_id, non_u.x, non_u.y, non_u.z, timeout)?;
        let seq_nu = bp.next_seq();
        bp.skill_use(1031, false, false)?;
        if bp.wait_packet(seq_nu, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("disrupt_undead_1031_not_rejected_on_non_undead_545".to_string());
        }

        // Positive control: undead Past Knight (956)
        admin_teleport_and_appear(&mut bp, PAST_KNIGHT_SPOT.0, PAST_KNIGHT_SPOT.1, PAST_KNIGHT_SPOT.2, timeout)?;
        let undead = wait_for_mob(&mut bp, PAST_KNIGHT_ID, true, &std::collections::HashSet::new(), 3500.0, timeout)?;
        admin_teleport_and_appear(&mut bp, undead.x + 150, undead.y, undead.z, timeout)?;
        select_target(&mut bp, undead.object_id, undead.x, undead.y, undead.z, timeout)?;
        let seq_u = bp.next_seq();
        bp.skill_use(1031, false, false)?;
        if bp.wait_packet(seq_u, Duration::from_secs(4), |p| {
            p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1031)
        }).is_err() {
            gaps.push("disrupt_undead_1031_failed_on_undead_956".to_string());
        } else if {
            let bp_id = bp.actor_id().unwrap_or(0);
            bp.wait_packet(seq_u, Duration::from_secs(6), |p| {
                p.opcode == Some(0x76) && magic_skill_launched_matches(&p.body, bp_id, 1031)
            }).is_err()
        } {
            gaps.push("disrupt_undead_1031_did_not_launch_on_undead_956".to_string());
        }

        // 4. Live Fortune of Noblesse (1325): move out of Past Knight aggro to peace zone so the 4s cast
        //    cannot be interrupted mid-cast, then test non-Noblesse refused, Noblesse grant, 0-charm refused,
        //    4-charm consumed + party share.
        admin_teleport_and_appear(&mut bp, GIRAN_PEACE_SPOT.0, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;
        let seq_nn = bp.next_seq();
        bp.skill_use(1325, false, false)?;
        bp.pump(Duration::from_millis(800));
        let cast_without_noblesse = bp.packets_from(seq_nn).any(|p| {
            (p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1325))
                || (p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body)
                        .is_ok_and(|v| v.iter().any(|e| e.0 == 1325)))
        });
        if cast_without_noblesse {
            gaps.push("fortune_of_noblesse_1325_non_noblesse_allowed".to_string());
        }
        let seq_nb = bp.next_seq();
        bp.bypass("admin-grant-noblesse")?;
        bp.wait_packet(seq_nb, timeout, |p| p.opcode == Some(0x4a))?;
        bp.pump(Duration::from_millis(250));

        // Negative control: 0 Charm of Luck: A-Grade -> rejected.
        let seq_nf = bp.next_seq();
        bp.skill_use(1325, false, false)?;
        if bp.wait_packet(seq_nf, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("fortune_of_noblesse_1325_without_5806_not_rejected".to_string());
        }

        let (mut bp_ally, _) = login_or_create_char(game_port, "headless_bk3p", "HeadlessBk3p", 0, timeout)?;
        let f_res: Result<(), String> = (|| {
            admin_teleport_and_appear(&mut bp_ally, GIRAN_PEACE_SPOT.0 + 40, GIRAN_PEACE_SPOT.1, GIRAN_PEACE_SPOT.2, timeout)?;
            let seq_inv = bp_ally.next_seq();
            bp.ask_for_team_up("HeadlessBk3p", 0)?;
            bp_ally.wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x39))
                .map_err(|e| format!("bp_ally did not receive AskJoinParty (0x39): {e}"))?;
            let seq_acc = bp.next_seq();
            let seq_acc_ally = bp_ally.next_seq();
            bp_ally.answer_for_team_up(1)?;
            bp.wait_packet(seq_acc, timeout, |p| matches!(p.opcode, Some(0x4e | 0x4f)))
                .map_err(|e| format!("party form 0x4e/0x4f missing on leader: {e}"))?;
            bp_ally.wait_packet(seq_acc_ally, timeout, |p| matches!(p.opcode, Some(0x4e | 0x4f)))
                .map_err(|e| format!("party form 0x4e/0x4f missing on member: {e}"))?;
            bp_ally.pump(Duration::from_millis(200));

            let bp_id = bp.actor_id().ok_or("missing bp actor_id")?;
            if latest_actor_mp(&bp, bp_id, 0).unwrap_or(0) < 350 {
                refill_mp_fixture(&mut bp, bp_id, timeout)?;
            }
            admin_give_adena(&mut bp, "HeadlessBk3", 5_000_000, timeout)?;
            let _ = admin_shop_buy(&mut bp, "supply-misc", CHARM_LUCK_A_ID, 4, timeout)?;
            let luck_before = read_item_amount_ro(db_path, "HeadlessBk3", CHARM_LUCK_A_ID)?;
            let seq_pf = bp.next_seq();
            let seq_pfa = bp_ally.next_seq();
            bp.skill_use(1325, false, false)?;
            wait_for_effect(&mut bp, seq_pf, 1325, Duration::from_secs(10))
                .map_err(|e| format!("Fortune of Noblesse 1325 effect missing on caster: {e}"))?;
            wait_for_effect(&mut bp_ally, seq_pfa, 1325, Duration::from_secs(10))
                .map_err(|e| format!("Fortune of Noblesse 1325 effect missing on party member: {e}"))?;
            let luck_after = read_item_amount_ro(db_path, "HeadlessBk3", CHARM_LUCK_A_ID)?;
            if luck_before - luck_after != 4 {
                gaps.push(format!("fortune_1325_item_5806_delta_{}", luck_before - luck_after));
            }
            let _ = bp_ally.request_dismiss_party();
            Ok(())
        })();
        bp_ally.logout_graceful(Duration::from_secs(1));
        f_res?;
        Ok(())
    })();
    bp.logout_graceful(Duration::from_secs(2));
    r_res.map_err(fail_msg)?;

    // 5. Live Unlock (27) on Gludio Castle outer door 19210001
    let (mut th, _) = login_or_create_char(game_port, "headless_bk4", "HeadlessBk4", 0, timeout)
        .map_err(fail_msg)?;
    let u_res: Result<(), String> = (|| {
        admin_set_level(&mut th, 66, timeout)?;
        admin_change_class(&mut th, ROGUE_CLASS_ID, timeout)?;
        admin_change_class(&mut th, 8, timeout)?; // Treasure Hunter
        let seq_tp = th.next_seq();
        admin_teleport_and_appear(&mut th, GLUDIO_DOOR_SPOT.0, GLUDIO_DOOR_SPOT.1, GLUDIO_DOOR_SPOT.2, timeout)?;
        let door_pkt = th
            .wait_packet(seq_tp, timeout, |p| {
                p.opcode == Some(0x4c)
                    && decode_door_info(&p.body).is_ok_and(|d| d.door_id == GLUDIO_DOOR_ID)
            })
            .map_err(|e| format!("Gludio door {GLUDIO_DOOR_ID} DoorInfo (0x4c) missing: {e}"))?;
        let door = decode_door_info(&door_pkt.body).map_err(|e| format!("decode DoorInfo: {e}"))?;
        select_target(&mut th, door.object_id, GLUDIO_DOOR_SPOT.0, GLUDIO_DOOR_SPOT.1, GLUDIO_DOOR_SPOT.2, timeout)?;

        // Negative control: Unlock (27) without Thief Key (1661) rejected.
        let seq_nu = th.next_seq();
        th.skill_use(27, false, false)?;
        if th.wait_packet(seq_nu, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            gaps.push("unlock_27_without_thief_key_not_rejected".to_string());
        }

        admin_give_adena(&mut th, "HeadlessBk4", 5_000_000, timeout)?;
        let _ = admin_shop_buy(&mut th, "supply-misc", THIEF_KEY_ID, 13, timeout)?;
        let keys_before = read_item_amount_ro(db_path, "HeadlessBk4", THIEF_KEY_ID)?;
        let seq_pu = th.next_seq();
        th.skill_use(27, false, false)?;
        let ds_pkt = th
            .wait_packet(seq_pu, Duration::from_secs(6), |p| {
                p.opcode == Some(0x4d)
                    && decode_door_status_update(&p.body)
                        .is_ok_and(|ds| ds.object_id == door.object_id && ds.is_open)
            })
            .map_err(|e| format!("Unlock 27 did not emit open DoorStatusUpdate (0x4d): {e}"))?;
        let _ = ds_pkt;
        let keys_after = read_item_amount_ro(db_path, "HeadlessBk4", THIEF_KEY_ID)?;
        if keys_before - keys_after != 13 {
            gaps.push(format!("unlock_27_thief_key_delta_mismatch({keys_before}->{keys_after}, expected -13)"));
        }
        // Negative control: a fresh Treasure Hunter (NOT on Unlock 120s reuse) casting
        // Unlock (27) on the already-open door MUST be rejected with SystemMessage 109
        // (CONSOLE_INCORRECT_TARGET) and consume 0 Thief Keys.
        let (mut th2, _) = login_or_create_char(game_port, "headless_bk4b", "HeadlessBk4b", 0, timeout)?;
        let open_res: Result<(), String> = (|| {
            admin_set_level(&mut th2, 66, timeout)?;
            admin_change_class(&mut th2, ROGUE_CLASS_ID, timeout)?;
            admin_change_class(&mut th2, 8, timeout)?;
            admin_give_adena(&mut th2, "HeadlessBk4b", 5_000_000, timeout)?;
            let _ = admin_shop_buy(&mut th2, "supply-misc", THIEF_KEY_ID, 13, timeout)?;
            let seq_tp2 = th2.next_seq();
            admin_teleport_and_appear(&mut th2, GLUDIO_DOOR_SPOT.0, GLUDIO_DOOR_SPOT.1, GLUDIO_DOOR_SPOT.2, timeout)?;
            let door_pkt2 = th2
                .wait_packet(seq_tp2, timeout, |p| {
                    p.opcode == Some(0x4c)
                        && decode_door_info(&p.body).is_ok_and(|d| d.door_id == GLUDIO_DOOR_ID)
                })
                .map_err(|e| format!("Gludio door {GLUDIO_DOOR_ID} DoorInfo for th2 missing: {e}"))?;
            let door2 = decode_door_info(&door_pkt2.body).map_err(|e| format!("decode DoorInfo th2: {e}"))?;
            select_target(&mut th2, door2.object_id, GLUDIO_DOOR_SPOT.0, GLUDIO_DOOR_SPOT.1, GLUDIO_DOOR_SPOT.2, timeout)?;
            let keys_open_before = read_item_amount_ro(db_path, "HeadlessBk4b", THIEF_KEY_ID)?;
            let seq_open = th2.next_seq();
            th2.skill_use(27, false, false)?;
            let open_rej = th2.wait_packet(seq_open, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_ok()
                && th2.packets_from(seq_open).any(|p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|sm| sm.message_id == 109)
                });
            if !open_rej {
                gaps.push("unlock_27_on_already_open_door_missing_incorrect_target_109".to_string());
            }
            let keys_open_after = read_item_amount_ro(db_path, "HeadlessBk4b", THIEF_KEY_ID)?;
            if keys_open_after != keys_open_before {
                gaps.push(format!("unlock_27_on_open_door_consumed_keys({keys_open_before}->{keys_open_after})"));
            }
            Ok(())
        })();
        th2.logout_graceful(Duration::from_secs(1));
        open_res?;
        Ok(())
    })();
    th.logout_graceful(Duration::from_secs(2));
    u_res.map_err(fail_msg)?;

    if !gaps.is_empty() {
        return Err(fail_ev(
            "MP/reuse buckets, Quiver, race restriction, Fortune of Noblesse, or Unlock parity gap",
            gaps.join("; "),
        ));
    }
    Ok("live MP/reuse buckets, Quiver 323, race restriction 1031, Fortune of Noblesse 1325, and Unlock 27 verified".to_string())
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new(GROUP);
    ctx.set_progress(config.progress);
    let timeout = config.timeout.max(Duration::from_secs(6));

    // All combat checks now run in isolated parallel live shards below.

    // 6 balanced parallel shards (each with an isolated 0-bot server gated by `config.server_slots`)
    // eliminate cross-check state leakage and cut full-module wall time ~6x (~15.5m -> ~2.5m).
    let shard1_ids = [
        "c4_combat_skills::dispel_cancel_bane_mass_rules",
        "c4_combat_skills::blow_backstab_caps_shield_and_dex_crit",
        "c4_combat_skills::one_sided_clan_war_exp_quarter",
    ];
    let shard2_ids = [
        "c4_combat_skills::live_shots_and_arrows",
        "c4_combat_skills::enchanting_beyond_plus_one",
    ];
    let shard3_ids = [
        "c4_combat_skills::effect_pool_20_and_debuff_refresh",
        "c4_combat_skills::curse_of_disease_heal_halving",
        "c4_combat_skills::positional_angle_sectors_90_deg",
        "c4_combat_skills::mp_reuse_buckets_quiver_race_fortune_unlock",
    ];
    let shard4_ids = [
        "c4_combat_skills::cp_combat_potions_regen",
        "c4_combat_skills::live_pvp_pk_karma_wash",
        "c4_combat_skills::dance_song_mp_stacking",
        "c4_combat_skills::henna_tattoos",
    ];
    let shard5_ids = [
        "c4_combat_skills::cast_interrupt_maxhp_and_level",
        "c4_combat_skills::reflect_skill_debuff_and_overwrite",
        "c4_combat_skills::debuff_land_rate_range_0_to_95",
        "c4_combat_skills::resurrect_low_wit_and_scrolls",
        "c4_combat_skills::petrify_fear_aggro_seeds_energy_territory",
    ];
    let shard9_ids = [
        "c4_combat_skills::armor_set_bonuses_live",
        "c4_combat_skills::weapon_sa_stat_and_economy",
    ];
    let shard10_ids = [
        "c4_combat_skills::weapon_archetype_mechanics",
        "c4_combat_skills::skill_enchanting",
    ];
    let shard6_ids = [
        "c4_combat_skills::mp_consume_split_start_and_finish",
        "c4_combat_skills::pvp_flag_duration_20s",
        "c4_combat_skills::raid_boss_curse_level_gap",
        "c4_combat_skills::resurrect_confirm_dlg_and_offer_guard",
        "c4_combat_skills::active_skill_stats_and_flags",
        "c4_combat_skills::damage_shield_additive_no_bow",
    ];
    let shard7_ids = ["c4_combat_skills::death_drop_pk6_cap5_and_white_mob_drop"];
    let shard8_ids = ["c4_combat_skills::blow_overhit_shield_order_and_negate_level"];

    let shard_results: Vec<(&[&str], Result<OracleCtx, ()>)> = std::thread::scope(|s| {
        let h1 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard1_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-cs1-", false) {
                Ok(pair) => pair,
                Err(err) => {
                    for id in shard1_ids {
                        if config.matches_check(id) {
                            record_check(&mut sub, id, GROUP, Err(fail_msg(err.clone())));
                        }
                    }
                    return sub;
                }
            };
            if config.matches_check("c4_combat_skills::dispel_cancel_bane_mass_rules") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::dispel_cancel_bane_mass_rules",
                    GROUP,
                    check_new_1_3_dispel_cancel_bane_mass(game_port, &config.data_dir, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::blow_backstab_caps_shield_and_dex_crit") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::blow_backstab_caps_shield_and_dex_crit",
                    GROUP,
                    check_new_1_4_blow_backstab_caps_shield_dex_crit(&config.repo_root, game_port, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::one_sided_clan_war_exp_quarter") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::one_sided_clan_war_exp_quarter",
                    GROUP,
                    check_4_11_one_sided_clan_war_exp_quarter(game_port, harness.db_path(), timeout),
                );
            }
            finalize_harness(&mut sub, harness);
            sub
        });

        let h2 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard2_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            if config.matches_check("c4_combat_skills::live_shots_and_arrows") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::live_shots_and_arrows",
                    GROUP,
                    check_live_shots_and_arrows(config, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::enchanting_beyond_plus_one") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::enchanting_beyond_plus_one",
                    GROUP,
                    check_enchanting_beyond_plus_one(config, timeout),
                );
            }
            sub
        });

        let h3 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard3_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-cs3-", false) {
                Ok(pair) => pair,
                Err(err) => {
                    for id in shard3_ids {
                        if config.matches_check(id) {
                            record_check(&mut sub, id, GROUP, Err(fail_msg(err.clone())));
                        }
                    }
                    return sub;
                }
            };
            if config.matches_check("c4_combat_skills::effect_pool_20_and_debuff_refresh") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::effect_pool_20_and_debuff_refresh",
                    GROUP,
                    check_4_6_effect_pool_20_and_refresh(game_port, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::curse_of_disease_heal_halving") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::curse_of_disease_heal_halving",
                    GROUP,
                    check_new_1_7_curse_of_disease(game_port, &config.data_dir, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::positional_angle_sectors_90_deg") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::positional_angle_sectors_90_deg",
                    GROUP,
                    check_new_1_10_positional_90_deg_sectors(&config.repo_root, game_port, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::mp_reuse_buckets_quiver_race_fortune_unlock") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::mp_reuse_buckets_quiver_race_fortune_unlock",
                    GROUP,
                    check_new_1_12_buckets_quiver_race_fortune_unlock(game_port, harness.db_path(), timeout),
                );
            }
            finalize_harness(&mut sub, harness);
            sub
        });

        let h4 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard4_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            if config.matches_check("c4_combat_skills::cp_combat_potions_regen") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::cp_combat_potions_regen",
                    GROUP,
                    check_cp_combat_potions_regen(config, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::live_pvp_pk_karma_wash") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::live_pvp_pk_karma_wash",
                    GROUP,
                    check_live_pvp_pk_karma_wash(config, timeout),
                );
            }
            let need_ext = config.matches_check("c4_combat_skills::dance_song_mp_stacking")
                || config.matches_check("c4_combat_skills::henna_tattoos");
            if need_ext {
                let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-cs4-", false) {
                    Ok(pair) => pair,
                    Err(err) => {
                        for id in [
                            "c4_combat_skills::dance_song_mp_stacking",
                            "c4_combat_skills::henna_tattoos",
                        ] {
                            if config.matches_check(id) {
                                record_check(&mut sub, id, GROUP, Err(fail_msg(err.clone())));
                            }
                        }
                        return sub;
                    }
                };
                run_extra_checks(&mut sub, config, game_port, harness.db_path(), timeout);
                finalize_harness(&mut sub, harness);
            }
            sub
        });

        let h5 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard5_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-cs5-", false) {
                Ok(pair) => pair,
                Err(err) => {
                    for id in shard5_ids {
                        if config.matches_check(id) {
                            record_check(&mut sub, id, GROUP, Err(fail_msg(err.clone())));
                        }
                    }
                    return sub;
                }
            };
            if config.matches_check("c4_combat_skills::cast_interrupt_maxhp_and_level") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::cast_interrupt_maxhp_and_level",
                    GROUP,
                    check_4_7_cast_interrupt_maxhp_and_level(game_port, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::reflect_skill_debuff_and_overwrite") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::reflect_skill_debuff_and_overwrite",
                    GROUP,
                    check_new_1_1_reflect_skill(game_port, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::debuff_land_rate_range_0_to_95") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::debuff_land_rate_range_0_to_95",
                    GROUP,
                    check_new_1_2_debuff_land_rate_0_to_95(game_port, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::resurrect_low_wit_and_scrolls") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::resurrect_low_wit_and_scrolls",
                    GROUP,
                    check_new_1_9_resurrect_low_wit(game_port, harness.db_path(), timeout),
                );
            }
            if config.matches_check("c4_combat_skills::petrify_fear_aggro_seeds_energy_territory") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::petrify_fear_aggro_seeds_energy_territory",
                    GROUP,
                    check_new_1_8_operators_and_territory(game_port, &config.data_dir, timeout),
                );
            }
            finalize_harness(&mut sub, harness);
            sub
        });

        let h6 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard6_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-cs6-", false) {
                Ok(pair) => pair,
                Err(err) => {
                    for id in shard6_ids {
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
                    record_check(&mut sub, "c4_combat_skills::login_char1", GROUP, Err(fail_msg(err)));
                    finalize_harness(&mut sub, harness);
                    return sub;
                }
            };
            let mut c2 = match login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout) {
                Ok((c, _)) => c,
                Err(err) => {
                    record_check(&mut sub, "c4_combat_skills::login_char2", GROUP, Err(fail_msg(err)));
                    c1.close_now();
                    finalize_harness(&mut sub, harness);
                    return sub;
                }
            };
            let mut c3 = match login_or_create_char(game_port, ACCOUNT_3, CHAR_3, HUMAN_MYSTIC_CLASS_ID, timeout) {
                Ok((c, _)) => c,
                Err(err) => {
                    record_check(&mut sub, "c4_combat_skills::login_char3", GROUP, Err(fail_msg(err)));
                    c1.close_now();
                    c2.close_now();
                    finalize_harness(&mut sub, harness);
                    return sub;
                }
            };
            let _ = admin_give_adena(&mut c1, CHAR_1, 500_000, timeout);
            if let Ok(items) = admin_shop_buy(&mut c1, "weapon-none", 1, 1, timeout)
                && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
            {
                let _ = c1.use_item(wpn.object_id);
                c1.pump(Duration::from_millis(120));
            }

            if config.matches_check("c4_combat_skills::mp_consume_split_start_and_finish") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::mp_consume_split_start_and_finish",
                    GROUP,
                    check_4_10_mp_consume_split(&mut c3, &config.data_dir, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::pvp_flag_duration_20s") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::pvp_flag_duration_20s",
                    GROUP,
                    check_4_9_pvp_flag_duration_20s(game_port, &mut c1, &mut c2, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::raid_boss_curse_level_gap") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::raid_boss_curse_level_gap",
                    GROUP,
                    check_4_15_raid_boss_curse(game_port, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::resurrect_confirm_dlg_and_offer_guard") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::resurrect_confirm_dlg_and_offer_guard",
                    GROUP,
                    check_new_1_5_resurrect_confirm_dlg(game_port, harness.db_path(), &mut c1, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::active_skill_stats_and_flags") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::active_skill_stats_and_flags",
                    GROUP,
                    check_new_1_6_active_skill_stats_and_flags(game_port, &mut c1, &config.data_dir, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::damage_shield_additive_no_bow") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::damage_shield_additive_no_bow",
                    GROUP,
                    check_4_5_damage_shield(&mut c1, &mut c2, &config.data_dir, timeout),
                );
            }
            c1.logout_graceful(Duration::from_secs(3));
            c2.logout_graceful(Duration::from_secs(3));
            c3.logout_graceful(Duration::from_secs(3));
            finalize_harness(&mut sub, harness);
            sub
        });

        let h7 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard7_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            record_check(
                &mut sub,
                "c4_combat_skills::death_drop_pk6_cap5_and_white_mob_drop",
                GROUP,
                check_4_8_death_drop_pk6_and_white_mob(config, timeout),
            );
            sub
        });

        let h8 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard8_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            record_check(
                &mut sub,
                "c4_combat_skills::blow_overhit_shield_order_and_negate_level",
                GROUP,
                check_new_1_11_overhit_shield_order_negate(config, timeout),
            );
            sub
        });

        let h9 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard9_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            if config.matches_check("c4_combat_skills::armor_set_bonuses_live") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::armor_set_bonuses_live",
                    GROUP,
                    check_armor_set_bonuses_live(config, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::weapon_sa_stat_and_economy") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::weapon_sa_stat_and_economy",
                    GROUP,
                    check_weapon_sa_stat_and_economy(config, timeout),
                );
            }
            sub
        });

        let h10 = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !shard10_ids.iter().any(|id| config.matches_check(id)) {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            if config.matches_check("c4_combat_skills::weapon_archetype_mechanics") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::weapon_archetype_mechanics",
                    GROUP,
                    check_weapon_archetype_mechanics(config, timeout),
                );
            }
            if config.matches_check("c4_combat_skills::skill_enchanting") {
                record_check(
                    &mut sub,
                    "c4_combat_skills::skill_enchanting",
                    GROUP,
                    check_skill_enchanting(config, timeout),
                );
            }
            sub
        });

        vec![
            (&shard6_ids[..], h6.join().map_err(|_| ())),
            (&shard7_ids[..], h7.join().map_err(|_| ())),
            (&shard8_ids[..], h8.join().map_err(|_| ())),
            (&shard9_ids[..], h9.join().map_err(|_| ())),
            (&shard10_ids[..], h10.join().map_err(|_| ())),
            (&shard3_ids[..], h3.join().map_err(|_| ())),
            (&shard5_ids[..], h5.join().map_err(|_| ())),
            (&shard1_ids[..], h1.join().map_err(|_| ())),
            (&shard4_ids[..], h4.join().map_err(|_| ())),
            (&shard2_ids[..], h2.join().map_err(|_| ())),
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
                            Err(fail_msg("c4_combat_skills shard worker thread panicked")),
                        );
                    }
                }
            }
        }
    }

    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    ctx.into_result(&[GROUP], elapsed)
}

fn read_item_amount_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i64, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i \
         JOIN characters c ON c.id = i.characterId \
         WHERE c.name = ?1 AND i.selfId = ?2 AND i.amount > 0",
        rusqlite::params![char_name, self_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only item amount '{char_name}' selfId={self_id}: {e}"))
}

fn read_pet_state_ro(db_path: &Path, collar_obj_id: i32) -> Result<(i64, f64, i64, i64), String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT dead, hp, exp, lost_exp FROM pet_data WHERE object_id = ?1",
        rusqlite::params![i64::from(collar_obj_id)],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .map_err(|e| format!("read-only pet_data state collar={collar_obj_id}: {e}"))
}

fn read_item_enchant_ro(db_path: &Path, object_id: i32) -> Result<i64, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT enchant FROM items WHERE id = ?1",
        rusqlite::params![i64::from(object_id)],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only item enchant id={object_id}: {e}"))
}

fn item_exists_ro(db_path: &Path, object_id: i32) -> Result<bool, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    let cnt: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE id = ?1",
            rusqlite::params![i64::from(object_id)],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only item exists id={object_id}: {e}"))?;
    Ok(cnt > 0)
}

fn decode_atk_hdr(body: &[u8]) -> Option<(i32, i32, i32, u8)> {
    if body.len() < 14 || body[0] != 0x05 {
        return None;
    }
    Some((
        i32::from_le_bytes([body[1], body[2], body[3], body[4]]),
        i32::from_le_bytes([body[5], body[6], body[7], body[8]]),
        i32::from_le_bytes([body[9], body[10], body[11], body[12]]),
        body[13],
    ))
}

fn spawn_custom_combat_harness(
    config: &OracleConfig,
    prefix: &'static str,
    extra_ini: &str,
) -> Result<(crate::server_harness::ServerHarness, u16, std::path::PathBuf), String> {
    let env = crate::oracles::oracle_env();
    let ini = format!("{}\n{extra_ini}\n", crate::oracles::oracle_base_ini_content());
    let opts = crate::server_harness::HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        require_observer: false,
        temp_prefix: prefix,
        ..Default::default()
    };
    let h = crate::server_harness::ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(30),
        &env,
    )?;
    let port = h.game_port();
    let db = h.db_path().to_path_buf();
    Ok((h, port, db))
}

fn check_live_shots_and_arrows(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut h, port, db_path) = spawn_custom_combat_harness(config, "l2-oracle-shots-", "")
        .map_err(fail_msg)?;
    let res: Result<String, String> = (|| {
        let mut f = login_or_create_char(port, ACCOUNT_1, CHAR_1, 0, timeout)?.0;
        let mut m = login_or_create_char(port, ACCOUNT_3, CHAR_3, HUMAN_MYSTIC_CLASS_ID, timeout)?.0;
        let fid = f.actor_id().ok_or("missing fighter actor_id")?;
        let mid = m.actor_id().ok_or("missing mystic actor_id")?;
        let mut gaps = Vec::new();
        let killed = std::collections::HashSet::new();

        // 1. Soulshots + Auto-Soulshot (0xd0:0x05) on Lv20 Fighter with NG Long Sword (2, ss=2 multi-shot).
        // Level fighter to 20 before Section 1 so both bare and SS hits compare apples-to-apples on Gora Werewolf (12).
        admin_set_level(&mut f, 20, timeout)?;
        admin_give_adena(&mut f, CHAR_1, 50_000, timeout)?;
        let inv_sw = admin_shop_buy(&mut f, "weapon-none", 2, 1, timeout)?;
        let sw_obj = inv_sw.iter().find(|i| i.item_id == 2).map(|i| i.object_id).ok_or("Long Sword 2 missing")?;
        f.use_item(sw_obj)?;
        f.pump(Duration::from_millis(150));

        let _ = admin_shop_buy(&mut f, "supply-soulshots", 1835, 20, timeout)?;
        let inv_bad_ss = admin_shop_buy(&mut f, "supply-soulshots", 1463, 5, timeout)?;
        let bad_ss_obj = inv_bad_ss.iter().find(|i| i.item_id == 1463).map(|i| i.object_id).ok_or("D Soulshot 1463 missing")?;

        // Negative control: wrong-grade D-soulshot (1463) on NG weapon rejected via UseItem & 0xd0:0x05.
        let seq_bad = f.next_seq();
        f.use_item(bad_ss_obj)?;
        f.auto_soulshot(1463, true)?;
        f.pump(Duration::from_millis(200));
        let bad_charged = f.packets_from(seq_bad).any(|p| p.opcode == Some(0x48));
        let bad_auto_ack = f.packets_from(seq_bad).any(|p| {
            crate::wire_client::decode_ex_auto_soul_shot(&p.body).is_ok_and(|(id, en)| id == 1463 && en)
        });
        let bad_db = read_item_amount_ro(&db_path, CHAR_1, 1463)?;
        if bad_charged || bad_auto_ack || bad_db != 5 {
            gaps.push(format!("wrong_grade_ss_1463_accepted(charged={bad_charged}, ack={bad_auto_ack}, db={bad_db})"));
        }

        // Bare non-crit melee hit vs auto-soulshot (0xd0:0x05) hit on Gora Werewolf (12, same template & pDef).
        // Each werewolf spawn spot holds 1 wolf, so cycle spots instead of blocking the lone spot in `killed`.
        let mut bare_dmg = None;
        for attempt in 0..6 {
            let sp = [
                GORA_WEREWOLF_SPOT,
                (-73_890, 99_919, -3_624),
                (-65_535, 98_327, -3_704),
            ][attempt % 3];
            admin_teleport_and_appear(&mut f, sp.0, sp.1, sp.2, timeout)?;
            let mob = wait_for_mob(&mut f, GORA_WEREWOLF_ID, true, &killed, 3500.0, timeout)?;
            admin_teleport_and_appear(&mut f, mob.x + 35, mob.y, mob.z, timeout)?;
            select_target(&mut f, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
            let seq = f.next_seq();
            f.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
            if let Ok(pkt) = f.wait_packet(seq, timeout, |p| decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == mob.object_id))
                && let Some((_, _, dmg, flags)) = decode_atk_hdr(&pkt.body)
                && dmg > 0 && (flags & 0xf0) == 0
            {
                bare_dmg = Some(dmg);
                let _ = stop_auto_attack(&mut f, (mob.x + 35, mob.y, mob.z));
                break;
            }
            let _ = stop_auto_attack(&mut f, (mob.x + 35, mob.y, mob.z));
        }
        let ss_db0 = read_item_amount_ro(&db_path, CHAR_1, 1835)?;
        let seq_auto = f.next_seq();
        f.auto_soulshot(1835, true)?;
        let auto_ack = f.wait_packet(seq_auto, timeout, |p| {
            crate::wire_client::decode_ex_auto_soul_shot(&p.body).is_ok_and(|(id, en)| id == 1835 && en)
        }).is_ok();
        let charge_48 = f.packets_from(seq_auto).any(|p| {
            p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|ms| ms.skill_id == 2039)
        }) || f.wait_packet(seq_auto, Duration::from_millis(800), |p| {
            p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|ms| ms.skill_id == 2039)
        }).is_ok();
        if !auto_ack || !charge_48 {
            gaps.push(format!("auto_soulshot_0xd0_05_failed(ack={auto_ack}, charge_2039={charge_48})"));
        }
        // Two consecutive swings with Long Sword (ss=2) must consume exact 4 soulshots (2 loaded on enable + 2 reloaded on swing 2).
        admin_teleport_and_appear(&mut f, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let mob_ss = wait_for_mob(&mut f, GORA_WEREWOLF_ID, true, &killed, 3500.0, timeout)?;
        admin_teleport_and_appear(&mut f, mob_ss.x + 35, mob_ss.y, mob_ss.z, timeout)?;
        select_target(&mut f, mob_ss.object_id, mob_ss.x, mob_ss.y, mob_ss.z, timeout)?;
        let seq_swings = f.next_seq();
        let mut ss_hits = Vec::new();
        f.attack(mob_ss.object_id, mob_ss.x, mob_ss.y, mob_ss.z, false)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut cursor = seq_swings;
        while Instant::now() < deadline && ss_hits.len() < 4 {
            let _ = f.poll_packet(Duration::from_millis(120));
            for p in f.packets_from(cursor) {
                cursor = p.seq.saturating_add(1);
                if let Some((s, d, dmg, flags)) = decode_atk_hdr(&p.body)
                    && s == fid && d == mob_ss.object_id
                {
                    ss_hits.push((dmg, flags));
                }
            }
            if ss_hits.len() >= 2
                && ss_hits.iter().any(|&(d, fl)| d > 0 && (fl & 0x10) != 0 && (fl & 0xe0) == 0)
            {
                break;
            }
        }
        let _ = f.auto_soulshot(1835, false);
        let _ = stop_auto_attack(&mut f, (mob_ss.x + 35, mob_ss.y, mob_ss.z));
        let ss_db1 = read_item_amount_ro(&db_path, CHAR_1, 1835)?;
        let non_miss_hits: Vec<_> = ss_hits.iter().copied().filter(|(_, fl)| (fl & 0x80) == 0).collect();
        let ss_flagged = non_miss_hits.iter().filter(|(_, fl)| (fl & 0x10) != 0).count();
        let ss_clean = non_miss_hits.iter().find(|(d, fl)| *d > 0 && (fl & 0x10) != 0 && (fl & 0xe0) == 0).map(|(d, _)| *d);
        if ss_hits.len() < 2 || non_miss_hits.is_empty() || ss_flagged != non_miss_hits.len() {
            gaps.push(format!("auto_ss_2_swings_incomplete(hits={ss_hits:?}, flagged={ss_flagged}/{})", non_miss_hits.len()));
        }
        let expected_ss_used = (ss_hits.len() as i64) * 2;
        if ss_db0 - ss_db1 != expected_ss_used {
            gaps.push(format!("auto_ss_multishot_consumption_mismatch({ss_db0}->{ss_db1}, expected -{expected_ss_used} for {} swings at ss=2)", ss_hits.len()));
        }
        match (bare_dmg, ss_clean) {
            (Some(b), Some(s)) => {
                if s * 100 < b * 160 {
                    gaps.push(format!("ss_boost_below_2x_band(bare={b}, ss={s})"));
                }
            }
            (b, s) => {
                gaps.push(format!("ss_damage_comparison_missing(bare={b:?}, ss={s:?})"));
            }
        }

        // 2. Bow & Arrows: 0 arrows blocks attack; wrong-grade rejected; 2 arrows allows 2 shots and blocks 3rd.
        // Fighter is already Lv20 so the Lv16 Gora Werewolf (12) never kills `f` during the 6.4s bow cycle.
        let inv_bow = admin_shop_buy(&mut f, "weapon-none", SHORT_BOW_ID, 1, timeout)?;
        let bow_obj = inv_bow.iter().find(|i| i.item_id == SHORT_BOW_ID).map(|i| i.object_id).ok_or("Short Bow 13 missing")?;
        f.use_item(bow_obj)?;
        f.pump(Duration::from_millis(150));
        admin_teleport_and_appear(&mut f, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let mob_bow = wait_for_mob(&mut f, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 2500.0, timeout)?;
        admin_teleport_and_appear(&mut f, mob_bow.x + 250, mob_bow.y, mob_bow.z, timeout)?;
        select_target(&mut f, mob_bow.object_id, mob_bow.x, mob_bow.y, mob_bow.z, timeout)?;
        let seq_no_arr = f.next_seq();
        f.attack(mob_bow.object_id, mob_bow.x, mob_bow.y, mob_bow.z, false)?;
        f.pump(Duration::from_millis(700));
        let no_arr_failed = f.packets_from(seq_no_arr).any(|p| p.opcode == Some(0x25));
        let no_arr_fired = f.packets_from(seq_no_arr).any(|p| decode_atk_hdr(&p.body).is_some_and(|(s, _, _, _)| s == fid));
        if !no_arr_failed || no_arr_fired {
            gaps.push(format!("bow_0_arrows_not_blocked(action_failed={no_arr_failed}, fired={no_arr_fired})"));
        }
        // Negative control: wrong-grade D Bone Arrow (1341) on NG Short Bow (13) must reject with 0x25 and 0 stack loss.
        let _ = admin_shop_buy(&mut f, "supply-arrows", 1341, 2, timeout)?;
        let seq_bad_arr = f.next_seq();
        f.attack(mob_bow.object_id, mob_bow.x, mob_bow.y, mob_bow.z, false)?;
        f.pump(Duration::from_millis(700));
        let bad_arr_failed = f.packets_from(seq_bad_arr).any(|p| p.opcode == Some(0x25));
        let bad_arr_fired = f.packets_from(seq_bad_arr).any(|p| decode_atk_hdr(&p.body).is_some_and(|(s, _, _, _)| s == fid));
        let bad_arr_db = read_item_amount_ro(&db_path, CHAR_1, 1341)?;
        if !bad_arr_failed || bad_arr_fired || bad_arr_db != 2 {
            gaps.push(format!("bow_wrong_grade_arrow_1341_not_blocked(failed={bad_arr_failed}, fired={bad_arr_fired}, db={bad_arr_db})"));
        }
        let inv_arr = admin_shop_buy(&mut f, "supply-arrows", WOODEN_ARROW_ID, 2, timeout)?;
        let arr_obj = inv_arr.iter().find(|i| i.item_id == WOODEN_ARROW_ID).map(|i| i.object_id).ok_or("Wooden Arrow 17 missing")?;
        f.use_item(arr_obj)?;
        f.pump(Duration::from_millis(150));
        let mut arrow_shots = 0usize;
        for _ in 0..2 {
            let seq_shot = f.next_seq();
            f.attack(mob_bow.object_id, mob_bow.x, mob_bow.y, mob_bow.z, false)?;
            if f.wait_packet(seq_shot, Duration::from_secs(4), |p| {
                decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == mob_bow.object_id)
            }).is_ok() {
                arrow_shots += 1;
            }
            let _ = stop_auto_attack(&mut f, (mob_bow.x + 250, mob_bow.y, mob_bow.z));
            // Wait past the full bow swing cycle (~2.8s) so the next shot does not hit QueueAttack.
            f.pump(Duration::from_millis(3200));
        }
        let arr_db_after = read_item_amount_ro(&db_path, CHAR_1, WOODEN_ARROW_ID)?;
        if arrow_shots != 2 || arr_db_after != 0 {
            gaps.push(format!("bow_2_arrows_mismatch(shots={arrow_shots}, db_after={arr_db_after})"));
        }
        // Same Gora Werewolf stays alive after 2 shots; verify 3rd shot with 0 arrows is blocked.
        let seq_3rd = f.next_seq();
        f.attack(mob_bow.object_id, mob_bow.x, mob_bow.y, mob_bow.z, false)?;
        f.pump(Duration::from_millis(800));
        let third_ops: Vec<Option<u8>> = f.packets_from(seq_3rd).map(|p| p.opcode).collect();
        let third_blocked = f.packets_from(seq_3rd).any(|p| p.opcode == Some(0x25))
            && !f.packets_from(seq_3rd).any(|p| decode_atk_hdr(&p.body).is_some_and(|(s, _, _, _)| s == fid));
        let fighter_died = f.packets_from(seq_no_arr).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == fid
        });
        if fighter_died {
            gaps.push("bow_section_fighter_died_before_3rd_shot_check".to_string());
        } else if !third_blocked {
            gaps.push(format!("bow_3rd_shot_with_0_arrows_not_blocked(ops={third_ops:?})"));
        }
        admin_teleport_and_appear(&mut f, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;

        // 3. Spiritshot (2509) & Blessed Spiritshot (3947) on Mystic (Wind Strike 1177) vs bare cast.
        // Cast on 3 fresh higher-HP Gora Werewolves (12) from 540u so neither bare, sps, nor bsps
        // overkills to 0 HP, verifying both faster cast time AND bare_dmg < sps_dmg < bsps_dmg.
        let werewolf_spots = [
            (-66_830, 98_219, -3_659),
            (-65_624, 96_522, -3_633),
            (-73_890, 99_919, -3_624),
            (-71_567, 99_865, -3_630),
            (-71_094, 102_790, -3_870),
            (-68_318, 98_984, -3_708),
            (-65_955, 99_422, -3_656),
            (-65_535, 98_327, -3_704),
            (-64_446, 98_532, -3_656),
        ];
        let sec3_res: Result<(), String> = (|| {
            admin_set_level(&mut m, 10, timeout)?;
            admin_give_adena(&mut m, CHAR_3, 50_000, timeout)?;
            let inv_m_sw = admin_shop_buy(&mut m, "weapon-none", 1, 1, timeout)?;
            let m_sw = inv_m_sw.iter().find(|i| i.item_id == 1).map(|i| i.object_id).ok_or("Mystic weapon 1 missing")?;
            m.use_item(m_sw)?;
            let inv_sps = admin_shop_buy(&mut m, "supply-spiritshots", 2509, 5, timeout)?;
            let _ = inv_sps.iter().find(|i| i.item_id == 2509).ok_or("NG Spiritshot 2509 missing")?;
            let inv_bsps = admin_shop_buy(&mut m, "supply-blessed-spiritshots", 3947, 5, timeout)?;
            let _ = inv_bsps.iter().find(|i| i.item_id == 3947).ok_or("NG Blessed Spiritshot 3947 missing")?;
            // Negative control: wrong-grade D-spiritshot (2510) on NG weapon must be rejected via UseItem & 0xd0:0x05.
            let inv_bad_sps = admin_shop_buy(&mut m, "supply-spiritshots", 2510, 5, timeout)?;
            let bad_sps_obj = inv_bad_sps.iter().find(|i| i.item_id == 2510).map(|i| i.object_id).ok_or("D Spiritshot 2510 missing")?;
            let seq_bad_sps = m.next_seq();
            m.use_item(bad_sps_obj)?;
            m.auto_soulshot(2510, true)?;
            m.pump(Duration::from_millis(200));
            let bad_sps_charged = m.packets_from(seq_bad_sps).any(|p| p.opcode == Some(0x48));
            let bad_sps_ack = m.packets_from(seq_bad_sps).any(|p| {
                crate::wire_client::decode_ex_auto_soul_shot(&p.body).is_ok_and(|(id, en)| id == 2510 && en)
            });
            let bad_sps_db = read_item_amount_ro(&db_path, CHAR_3, 2510)?;
            if bad_sps_charged || bad_sps_ack || bad_sps_db != 5 {
                gaps.push(format!("wrong_grade_sps_2510_accepted(charged={bad_sps_charged}, ack={bad_sps_ack}, db={bad_sps_db})"));
            }

            let cast_one = |cli: &mut C4WireClient, label: &str, target: i32, tx: i32, ty: i32, tz: i32| -> Result<(i32, i32, i32), String> {
                let seq_sel = cli.next_seq();
                select_target(cli, target, tx, ty, tz, timeout).map_err(|e| format!("{label} select_target: {e}"))?;
                let mut max_hp: i32 = 0;
                let mut cur_hp_after: Option<i32> = None;
                for p in cli.packets_from(seq_sel) {
                    if p.opcode == Some(0x0e)
                        && let Ok(su) = decode_status_update(&p.body)
                        && su.object_id == target
                    {
                        for (a, v) in su.attrs {
                            if a == 0x0a { max_hp = v as i32; }
                        }
                    }
                }
                let seq = cli.next_seq();
                cli.skill_use(1177, false, false)?;
                let msu_pkt = cli.wait_packet(seq, Duration::from_secs(5), |p| {
                    p.opcode == Some(0x48) && decode_magic_skill_use(&p.body).is_ok_and(|x| x.actor_id == mid && x.skill_id == 1177)
                }).map_err(|e| {
                    let ops: Vec<Option<u8>> = cli.packets_from(seq).map(|p| p.opcode).collect();
                    format!("{label} wait 0x48: {e} (ops={ops:?})")
                })?;
                let hit_time = decode_magic_skill_use(&msu_pkt.body).map_err(|e| format!("{e:?}"))?.hit_time_ms;
                let su_pkt = cli.wait_packet(seq, Duration::from_secs(6), |p| {
                    p.opcode == Some(0x0e)
                        && decode_status_update(&p.body).is_ok_and(|su| {
                            if su.object_id != target {
                                return false;
                            }
                            let pkt_max = su.attrs.iter().find(|(a, _)| *a == 0x0a).map(|(_, v)| *v as i32).unwrap_or(max_hp);
                            su.attrs.iter().any(|(a, v)| *a == 0x09 && pkt_max > 0 && (*v as i32) < pkt_max)
                        })
                }).map_err(|e| {
                    let ops: Vec<Option<u8>> = cli.packets_from(seq).map(|p| p.opcode).collect();
                    format!("{label} wait 0x0e damage: {e} (ops={ops:?})")
                })?;
                if let Ok(su) = decode_status_update(&su_pkt.body) {
                    for (a, v) in su.attrs {
                        if a == 0x0a { max_hp = v as i32; }
                        if a == 0x09 { cur_hp_after = Some(v as i32); }
                    }
                }
                let dmg = match cur_hp_after {
                    Some(hp) if max_hp > 0 => (max_hp - hp).max(0),
                    _ => 0,
                };
                // Move away safely while waiting out Wind Strike (1177) reuse delay (~6s in C4).
                let _ = admin_teleport_and_appear(cli, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout);
                cli.pump(Duration::from_millis(6500));
                Ok((hit_time, dmg, cur_hp_after.unwrap_or(0)))
            };
            let mut used_wolves = std::collections::HashSet::new();
            let mut spot_idx = 0usize;
            let mut sample_mode = |cli: &mut C4WireClient, label: &str| -> Result<(i32, i32, i32, usize), String> {
                let mut hts = Vec::new();
                let mut dmgs = Vec::new();
                let mut min_hp_left = i32::MAX;
                let mut casts = 0usize;
                for attempt in 0..3 {
                    // Always use a fresh full-HP werewolf per cast so a prior passive regen 0x0e
                    // packet (< max_hp) can never prematurely end wait_packet and cancel the cast.
                    let sp = werewolf_spots[spot_idx % werewolf_spots.len()];
                    spot_idx += 1;
                    admin_teleport_and_appear(cli, sp.0, sp.1, sp.2, timeout)?;
                    let mob = wait_for_mob(cli, GORA_WEREWOLF_ID, true, &used_wolves, 2500.0, timeout)?;
                    used_wolves.insert(mob.object_id);
                    admin_teleport_and_appear(cli, mob.x + 540, mob.y, mob.z, timeout)?;
                    let (ht, dmg, hp_left) = cast_one(cli, label, mob.object_id, mob.x, mob.y, mob.z)?;
                    hts.push(ht);
                    dmgs.push(dmg);
                    min_hp_left = min_hp_left.min(hp_left);
                    casts += 1;
                    // After 2 casts, take a 3rd tiebreaker only if variance > 25% (rare magic crit or half-resist).
                    if attempt == 1 {
                        let (lo, hi) = (dmgs[0].min(dmgs[1]), dmgs[0].max(dmgs[1]));
                        if lo > 0 && hi * 100 <= lo * 125 {
                            break;
                        }
                    }
                }
                dmgs.sort_unstable();
                let med_dmg = dmgs[dmgs.len() / 2];
                Ok((hts[0], med_dmg, min_hp_left, casts))
            };
            let (bare_ht, bare_mdmg, bare_hp_left, _bare_casts) = sample_mode(&mut m, "bare")?;
            let _ = refill_mp_fixture(&mut m, mid, timeout)?;

            let sps_db0 = read_item_amount_ro(&db_path, CHAR_3, 2509)?;
            let seq_auto_sps = m.next_seq();
            m.auto_soulshot(2509, true)?;
            let sps_ack = m.wait_packet(seq_auto_sps, timeout, |p| {
                crate::wire_client::decode_ex_auto_soul_shot(&p.body).is_ok_and(|(id, en)| id == 2509 && en)
            }).is_ok();
            m.pump(Duration::from_millis(150));
            let (sps_ht, sps_mdmg, sps_hp_left, sps_casts) = sample_mode(&mut m, "sps")?;
            let _ = m.auto_soulshot(2509, false);
            m.pump(Duration::from_millis(150));
            let sps_db1 = read_item_amount_ro(&db_path, CHAR_3, 2509)?;
            let _ = refill_mp_fixture(&mut m, mid, timeout)?;

            let bsps_db0 = read_item_amount_ro(&db_path, CHAR_3, 3947)?;
            let seq_auto_bsps = m.next_seq();
            m.auto_soulshot(3947, true)?;
            let bsps_ack = m.wait_packet(seq_auto_bsps, timeout, |p| {
                crate::wire_client::decode_ex_auto_soul_shot(&p.body).is_ok_and(|(id, en)| id == 3947 && en)
            }).is_ok();
            m.pump(Duration::from_millis(150));
            let (bsps_ht, bsps_mdmg, bsps_hp_left, bsps_casts) = sample_mode(&mut m, "bsps")?;
            let _ = m.auto_soulshot(3947, false);
            let bsps_db1 = read_item_amount_ro(&db_path, CHAR_3, 3947)?;

            if !sps_ack || !bsps_ack {
                gaps.push(format!("auto_spiritshot_ack_missing(sps={sps_ack}, bsps={bsps_ack})"));
            }
            if sps_db0 - sps_db1 != sps_casts as i64 || bsps_db0 - bsps_db1 != bsps_casts as i64 {
                gaps.push(format!("spiritshot_auto_reload_mismatch(sps={sps_db0}->{sps_db1}/casts={sps_casts}, bsps={bsps_db0}->{bsps_db1}/casts={bsps_casts})"));
            }
            if sps_ht * 100 > bare_ht * 85 || bsps_ht * 100 > bare_ht * 85 {
                gaps.push(format!("spiritshot_hit_time_not_fast_enough(bare={bare_ht}, sps={sps_ht}, bsps={bsps_ht})"));
            }
            if bare_mdmg <= 0 || bare_hp_left <= 0 || sps_hp_left <= 0 || bsps_hp_left <= 0 {
                gaps.push(format!(
                    "spiritshot_damage_probe_nonpositive_or_overkill(bare={bare_mdmg}/left={bare_hp_left}, sps={sps_mdmg}/left={sps_hp_left}, bsps={bsps_mdmg}/left={bsps_hp_left})"
                ));
            } else if sps_mdmg * 100 < bare_mdmg * 125
                || bsps_mdmg * 100 < bare_mdmg * 175
                || bsps_mdmg * 100 < sps_mdmg * 125
            {
                gaps.push(format!(
                    "spiritshot_damage_magnitude_broken(bare={bare_mdmg}, sps={sps_mdmg}, bsps={bsps_mdmg})"
                ));
            }
            Ok(())
        })();
        if let Err(e) = sec3_res {
            gaps.push(format!("spiritshot_probe_error: {e}"));
        }

        f.logout_graceful(Duration::from_secs(2));
        m.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(gaps.join("; "));
        }
        Ok(format!(
            "live shots & arrows ok: ss_2_swings={ss_db0}->{ss_db1} bare={bare_dmg:?} ss={ss_clean:?}, bow 0-arrow blocked & 2 arrows consumed, sps/bsps dmg & hit_time verified"
        ))
    })();
    h.shutdown();
    res.map_err(|e| fail_ev("live_shots_and_arrows failed", e))
}

fn check_cp_combat_potions_regen(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut h, port, db_path) = spawn_custom_combat_harness(config, "l2-oracle-cp-", "")
        .map_err(fail_msg)?;
    let res: Result<String, String> = (|| {
        let mut c1 = login_or_create_char(port, ACCOUNT_1, CHAR_1, 0, timeout)?.0;
        let mut c2 = login_or_create_char(port, ACCOUNT_2, CHAR_2, 0, timeout)?.0;
        let c2_id = c2.actor_id().ok_or("missing c2 actor_id")?;
        let mut gaps = Vec::new();

        admin_set_level(&mut c1, 20, timeout)?;
        admin_set_level(&mut c2, 20, timeout)?;
        admin_give_adena(&mut c1, CHAR_1, 50_000, timeout)?;
        let inv_sw = admin_shop_buy(&mut c1, "weapon-none", 1, 1, timeout)?;
        let sw_obj = inv_sw.iter().find(|i| i.item_id == 1).map(|i| i.object_id).ok_or("weapon 1 missing")?;
        c1.use_item(sw_obj)?;
        let inv_cp = admin_shop_buy(&mut c2, "supply-potions", 5591, 3, timeout)?;
        let cp_obj = inv_cp.iter().find(|i| i.item_id == 5591).map(|i| i.object_id).ok_or("CP Potion 5591 missing")?;

        admin_teleport_and_appear(&mut c1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut c2, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let ui_c2_0 = latest_user_info_for(&c2, c2_id, 0).ok_or("missing c2 UserInfo")?;
        let max_hp = ui_c2_0.max_hp as u32;
        let max_cp = ui_c2_0.max_cp as u32;
        if max_cp == 0 {
            return Err("c2 Lv20 has max_cp == 0".to_string());
        }

        // 1. PvP hit drains CP BEFORE HP (drain >= 50% of max_cp so both standing and seated
        //    passive regen tick up strictly AND CP Potion 5591 (+50 CP) has full headroom).
        select_target(&mut c1, c2_id, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let seq_pvp = c2.next_seq();
        let deadline = Instant::now() + Duration::from_secs(16);
        let mut last_atk = Instant::now() - Duration::from_secs(2);
        let mut cp_after_hit = None;
        let mut hp_after_hit = None;
        let target_cp = max_cp / 2;
        while Instant::now() < deadline {
            if last_atk.elapsed() >= Duration::from_millis(900) {
                let _ = c1.attack(c2_id, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, true);
                last_atk = Instant::now();
            }
            let _ = c2.poll_packet(Duration::from_millis(120));
            let _ = c1.poll_packet(Duration::from_millis(40));
            if let Some(su) = c2.packets_from(seq_pvp)
                .filter(|p| p.opcode == Some(0x0e))
                .filter_map(|p| decode_status_update(&p.body).ok())
                .filter(|su| su.object_id == c2_id)
                .last()
            {
                let cp = su.attrs.iter().find(|(a, _)| *a == 0x21).map(|(_, v)| *v);
                let hp = su.attrs.iter().find(|(a, _)| *a == 0x09).map(|(_, v)| *v);
                if cp.is_some_and(|v| v < max_cp) {
                    cp_after_hit = cp;
                    hp_after_hit = hp;
                    if cp.is_some_and(|v| v > 0 && v <= target_cp) {
                        break;
                    }
                }
            }
        }
        let _ = stop_auto_attack(&mut c1, OPEN_SPOT);
        admin_teleport_and_appear(&mut c1, OPEN_SPOT.0 + 1500, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let (Some(cp_hit), Some(hp_hit)) = (cp_after_hit, hp_after_hit) else {
            return Err(format!("PvP hit did not drain c2 CP (max_cp={max_cp})"));
        };
        if cp_hit > 0 && hp_hit < max_hp {
            gaps.push(format!("pvp_hit_drained_hp_before_cp_depleted(cp={cp_hit}/{max_cp}, hp={hp_hit}/{max_hp})"));
        }

        // 2. Passive CP regen ticks upward standing (~4.2s) AND seated (~4.2s).
        let seq_reg = c2.next_seq();
        c2.pump(Duration::from_millis(4200));
        let cp_after_stand = c2.packets_from(seq_reg)
            .filter(|p| p.opcode == Some(0x0e))
            .filter_map(|p| decode_status_update(&p.body).ok())
            .filter(|su| su.object_id == c2_id)
            .filter_map(|su| su.attrs.iter().find(|(a, _)| *a == 0x21).map(|(_, v)| *v))
            .max();
        if cp_after_stand.is_none_or(|r| r <= cp_hit) {
            gaps.push(format!("passive_cp_regen_standing_did_not_tick_up(after_hit={cp_hit}, after_stand={cp_after_stand:?})"));
        }
        let cp_stand_base = cp_after_stand.unwrap_or(cp_hit);
        c2.send_raw(&[0x1d, 0, 0, 0, 0])?; // ChangeWaitType sit
        let seq_sit_reg = c2.next_seq();
        c2.pump(Duration::from_millis(4200));
        let cp_after_regen = c2.packets_from(seq_sit_reg)
            .filter(|p| p.opcode == Some(0x0e))
            .filter_map(|p| decode_status_update(&p.body).ok())
            .filter(|su| su.object_id == c2_id)
            .filter_map(|su| su.attrs.iter().find(|(a, _)| *a == 0x21).map(|(_, v)| *v))
            .max();
        c2.send_raw(&[0x1d, 1, 0, 0, 0])?; // ChangeWaitType stand
        c2.pump(Duration::from_millis(120));
        if cp_after_regen.is_none_or(|r| r <= cp_stand_base) {
            gaps.push(format!("passive_cp_regen_seated_did_not_tick_up(after_stand={cp_stand_base}, after_sit={cp_after_regen:?})"));
        }

        // 3. CP Potion (5591 -> skill 2166 Lv1 power 50) restores >= +45 CP (clamped <= max_cp) and consumes 1 potion.
        let cp_base_pot = cp_after_regen.unwrap_or(cp_stand_base);
        let cp_db0 = read_item_amount_ro(&db_path, CHAR_2, 5591)?;
        let seq_pot = c2.next_seq();
        c2.use_item(cp_obj)?;
        c2.pump(Duration::from_millis(450));
        let msu_2166 = c2.packets_from(seq_pot)
            .filter(|p| p.opcode == Some(0x48))
            .filter_map(|p| decode_magic_skill_use(&p.body).ok())
            .any(|m| m.skill_id == 2166);
        let cp_after_pot = c2.packets_from(seq_pot)
            .filter(|p| p.opcode == Some(0x0e))
            .filter_map(|p| decode_status_update(&p.body).ok())
            .filter(|su| su.object_id == c2_id)
            .filter_map(|su| su.attrs.iter().find(|(a, _)| *a == 0x21).map(|(_, v)| *v))
            .max();
        let cp_db1 = read_item_amount_ro(&db_path, CHAR_2, 5591)?;
        if !msu_2166 {
            gaps.push("cp_potion_5591_missing_0x48_skill_2166".to_string());
        }
        if cp_db1 != cp_db0 - 1 {
            gaps.push(format!("cp_potion_5591_stack_mismatch({cp_db0}->{cp_db1})"));
        }
        let exp_min_cp = cp_base_pot.saturating_add(45).min(max_cp);
        if cp_after_pot.is_none_or(|v| v <= cp_base_pot || v < exp_min_cp || v > max_cp) {
            gaps.push(format!("cp_potion_5591_cp_restore_invalid({cp_base_pot}->{cp_after_pot:?}/{max_cp}, exp_min={exp_min_cp})"));
        }

        // 4. Mob PvE hit bypasses CP directly into HP (C4 rule).
        let cp_pre_pve = cp_after_pot.unwrap_or(cp_base_pot);
        admin_teleport_and_appear(&mut c2, GORA_WEREWOLF_SPOT.0, GORA_WEREWOLF_SPOT.1, GORA_WEREWOLF_SPOT.2, timeout)?;
        let mob = wait_for_mob(&mut c2, GORA_WEREWOLF_ID, true, &std::collections::HashSet::new(), 2500.0, timeout)?;
        let seq_pve = c2.next_seq();
        admin_teleport_and_appear(&mut c2, mob.x, mob.y, mob.z, timeout)?;
        let pve_deadline = Instant::now() + Duration::from_secs(12);
        let mut pve_hp = None;
        let mut pve_cp = None;
        while Instant::now() < pve_deadline {
            let _ = c2.poll_packet(Duration::from_millis(120));
            if let Some(su) = c2.packets_from(seq_pve)
                .filter(|p| p.opcode == Some(0x0e))
                .filter_map(|p| decode_status_update(&p.body).ok())
                .filter(|su| su.object_id == c2_id)
                .last()
            {
                let hp = su.attrs.iter().find(|(a, _)| *a == 0x09).map(|(_, v)| *v);
                let cp = su.attrs.iter().find(|(a, _)| *a == 0x21).map(|(_, v)| *v);
                if hp.is_some_and(|v| v < max_hp) {
                    pve_hp = hp;
                    pve_cp = cp;
                    break;
                }
            }
        }
        if pve_hp.is_none() {
            gaps.push("mob_pve_did_not_damage_c2_hp".to_string());
        } else if pve_cp.is_none_or(|cp_pve| cp_pve < cp_pre_pve) {
            gaps.push(format!("mob_pve_hit_drained_or_missing_cp({cp_pre_pve}->{pve_cp:?})"));
        }

        c1.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(gaps.join("; "));
        }
        Ok(format!(
            "CP verified: PvP {max_cp}->{cp_hit} (HP={hp_hit}/{max_hp}), regen->{cp_after_regen:?}, potion 5591->{cp_after_pot:?} (db {cp_db0}->{cp_db1}), PvE HP={pve_hp:?} CP={pve_cp:?}"
        ))
    })();
    h.shutdown();
    res.map_err(|e| fail_ev("cp_combat_potions_regen failed", e))
}

fn check_enchanting_beyond_plus_one(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const D_WEAPON_ID: i32 = 129; // Sword of Revolution (D, cristals=2545)
    const D_FULL_ARMOR_ID: i32 = 396; // Salamander Skin Mail (D, slot=15 full-body, pDef=136)
    const NG_SWORD_ID: i32 = 1;
    const SCROLL_EW_D: i32 = 955;
    const SCROLL_EA_D: i32 = 956;
    const BLESSED_EW_D: i32 = 6575;
    const CRYSTAL_D: i32 = 1458;

    // Enchant scrolls (955/956/6575) are non-stackable in C4 data, so pick a live object_id
    // matching `scroll_self` from the latest ItemList (0x1b) before each attempt.
    let enchant_once = |c: &mut C4WireClient, scroll_self: i32, target_obj: i32| -> Result<i32, String> {
        let scroll_obj = c
            .packet_log()
            .iter()
            .rev()
            .find(|p| p.opcode == Some(0x1b))
            .and_then(|p| crate::wire_client::decode_items_list(&p.body).ok())
            .and_then(|list| list.items.into_iter().find(|it| it.item_id == scroll_self && it.amount > 0))
            .map(|it| it.object_id)
            .ok_or_else(|| format!("no live scroll {scroll_self} in latest ItemList"))?;
        let seq_u = c.next_seq();
        c.use_item(scroll_obj)?;
        c.wait_packet(seq_u, timeout, |p| {
            p.opcode == Some(0x6f)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == scroll_self
        })?;
        let seq_e = c.next_seq();
        c.enchant_item(target_obj)?;
        let res_pkt = c.wait_packet(seq_e, timeout, |p| p.opcode == Some(0x81) && p.body.len() >= 5)?;
        let code = i32::from_le_bytes([res_pkt.body[1], res_pkt.body[2], res_pkt.body[3], res_pkt.body[4]]);
        let _ = c.wait_packet(seq_e, Duration::from_secs(2), |p| p.opcode == Some(0x1b));
        c.pump(Duration::from_millis(80));
        Ok(code)
    };

    // Part A: 100% weapon chance — negative controls, safe +0->+3 weapon, +0->+4 full-body armor, +4 glow on UserInfo & viewer CharInfo, relog persistence.
    let (mut h100, port100, db100) = spawn_custom_combat_harness(
        config,
        "l2-oracle-ench100-",
        "[Enchant]\nweaponChance = 100\nmageWeaponChance = 100\narmorChance = 100\n",
    )
    .map_err(fail_msg)?;
    let res100: Result<String, String> = (|| {
        let mut c1 = login_or_create_char(port100, ACCOUNT_1, CHAR_1, 0, timeout)?.0;
        let mut viewer = login_or_create_char(port100, ACCOUNT_2, CHAR_2, 0, timeout)?.0;
        let c1_id = c1.actor_id().ok_or("missing c1 actor_id")?;
        admin_teleport_and_appear(&mut c1, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut viewer, OPEN_SPOT.0 + 50, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        viewer.pump(Duration::from_millis(300));

        let mut gaps = Vec::new();
        // Neg 1: unarmed EnchantItem -> EnchantResult(2).
        let seq_un = c1.next_seq();
        c1.enchant_item(0x7fff_1234)?;
        let un_pkt = c1.wait_packet(seq_un, timeout, |p| p.opcode == Some(0x81) && p.body.len() >= 5)?;
        let un_code = i32::from_le_bytes([un_pkt.body[1], un_pkt.body[2], un_pkt.body[3], un_pkt.body[4]]);
        if un_code != 2 {
            gaps.push(format!("unarmed_enchant_expected_2_got_{un_code}"));
        }

        admin_give_adena(&mut c1, CHAR_1, 100_000, timeout)?;
        let inv_w = admin_shop_buy(&mut c1, "weapon-d", D_WEAPON_ID, 1, timeout)?;
        let w_obj = inv_w.iter().find(|i| i.item_id == D_WEAPON_ID).map(|i| i.object_id).ok_or("D weapon 129 missing")?;
        let inv_ng = admin_shop_buy(&mut c1, "weapon-none", NG_SWORD_ID, 1, timeout)?;
        let ng_obj = inv_ng.iter().find(|i| i.item_id == NG_SWORD_ID).map(|i| i.object_id).ok_or("NG sword 1 missing")?;
        let inv_fa = admin_shop_buy(&mut c1, "armor-d", D_FULL_ARMOR_ID, 1, timeout)?;
        let fa_obj = inv_fa.iter().find(|i| i.item_id == D_FULL_ARMOR_ID).map(|i| i.object_id).ok_or("D full armor 396 missing")?;
        let inv_jewel = admin_shop_buy(&mut c1, "armor-d", 847, 1, timeout)?; // Red Crescent Earring (D)
        let jewel_obj = inv_jewel.iter().find(|i| i.item_id == 847).map(|i| i.object_id).ok_or("D earring 847 missing")?;
        let _ = admin_shop_buy(&mut c1, "enchant-weapon-normal", SCROLL_EW_D, 5, timeout)?;
        let _ = admin_shop_buy(&mut c1, "enchant-armor-normal", SCROLL_EA_D, 9, timeout)?;

        // Neg 2: armed bogus object ID -> EnchantResult(2), 0 scroll loss.
        let code_bogus = enchant_once(&mut c1, SCROLL_EW_D, 0x7fff_1234)?;
        let ew_after_bogus = read_item_amount_ro(&db100, CHAR_1, SCROLL_EW_D)?;
        if code_bogus != 2 || ew_after_bogus != 5 {
            gaps.push(format!("armed_bogus_mismatch(code={code_bogus}, scrolls={ew_after_bogus})"));
        }

        // Neg 3: wrong-grade D-scroll on NG sword -> EnchantResult(2), 0 scroll loss.
        let code_wrong = enchant_once(&mut c1, SCROLL_EW_D, ng_obj)?;
        let ew_after_wrong = read_item_amount_ro(&db100, CHAR_1, SCROLL_EW_D)?;
        if code_wrong != 2 || ew_after_wrong != 5 {
            gaps.push(format!("wrong_grade_mismatch(code={code_wrong}, scrolls={ew_after_wrong})"));
        }

        // Safe +0 -> +3 weapon (equipped): verify P.Atk & M.Atk strictly increase, glow == 0 at +3.
        let seq_eq = c1.next_seq();
        c1.use_item(w_obj)?;
        c1.wait_packet(seq_eq, timeout, |p| p.opcode == Some(0x04))?;
        let ui0 = latest_user_info_for(&c1, c1_id, seq_eq).ok_or("missing UserInfo after equip 129")?;
        let mut prev_patk = ui0.p_atk;
        let mut prev_matk = ui0.m_atk;
        for step in 1..=3 {
            let seq_s = c1.next_seq();
            let code = enchant_once(&mut c1, SCROLL_EW_D, w_obj)?;
            let ui = latest_user_info_for(&c1, c1_id, seq_s).ok_or("missing UserInfo after weapon enchant")?;
            if code != 0 || ui.p_atk <= prev_patk || ui.m_atk <= prev_matk || ui.enchant_effect != 0 {
                gaps.push(format!("weapon_plus_{step}_mismatch(code={code}, pAtk={prev_patk}->{} mAtk={prev_matk}->{} glow={})", ui.p_atk, ui.m_atk, ui.enchant_effect));
            }
            prev_patk = ui.p_atk;
            prev_matk = ui.m_atk;
        }
        // Enchant weapon +3 -> +4: glow MUST become 4 on self UserInfo AND viewer CharInfo!
        let seq_p4_v = viewer.next_seq();
        let seq_p4 = c1.next_seq();
        let code4 = enchant_once(&mut c1, SCROLL_EW_D, w_obj)?;
        let ui4 = latest_user_info_for(&c1, c1_id, seq_p4).ok_or("missing UserInfo at +4")?;
        viewer.pump(Duration::from_millis(350));
        let ci4_glow = viewer.packets_from(seq_p4_v)
            .filter(|p| p.opcode == Some(0x03))
            .filter_map(|p| crate::wire_client::decode_char_info(&p.body).ok())
            .filter(|ci| ci.actor_id == c1_id)
            .last()
            .map(|ci| ci.enchant_effect);
        if code4 != 0 || ui4.enchant_effect != 4 || ci4_glow != Some(4) {
            gaps.push(format!("weapon_plus_4_glow_mismatch(code={code4}, ui_glow={}, ci_glow={ci4_glow:?})", ui4.enchant_effect));
        }

        // Full-body D armor (396) safe +0 -> +4 while equipped: P.Def strictly increases.
        let seq_eq_a = c1.next_seq();
        c1.use_item(fa_obj)?;
        c1.wait_packet(seq_eq_a, timeout, |p| p.opcode == Some(0x04))?;
        let mut prev_pdef = latest_user_info_for(&c1, c1_id, seq_eq_a).ok_or("missing UserInfo after equip armor")?.p_def;
        for step in 1..=4 {
            let seq_a = c1.next_seq();
            let code = enchant_once(&mut c1, SCROLL_EA_D, fa_obj)?;
            let ui = latest_user_info_for(&c1, c1_id, seq_a).ok_or("missing UserInfo after armor enchant")?;
            if code != 0 || ui.p_def <= prev_pdef {
                gaps.push(format!("full_armor_plus_{step}_mismatch(code={code}, pDef={prev_pdef}->{})", ui.p_def));
            }
            prev_pdef = ui.p_def;
        }
        // D jewelry (Red Crescent Earring 847) safe +0 -> +3 while equipped: M.Def strictly increases.
        let seq_eq_j = c1.next_seq();
        c1.use_item(jewel_obj)?;
        c1.wait_packet(seq_eq_j, timeout, |p| p.opcode == Some(0x04))?;
        let mut prev_mdef = latest_user_info_for(&c1, c1_id, seq_eq_j).ok_or("missing UserInfo after equip jewelry")?.m_def;
        for step in 1..=3 {
            let seq_j = c1.next_seq();
            let code = enchant_once(&mut c1, SCROLL_EA_D, jewel_obj)?;
            let ui = latest_user_info_for(&c1, c1_id, seq_j).ok_or("missing UserInfo after jewelry enchant")?;
            if code != 0 || ui.m_def <= prev_mdef {
                gaps.push(format!("jewelry_plus_{step}_mismatch(code={code}, mDef={prev_mdef}->{})", ui.m_def));
            }
            prev_mdef = ui.m_def;
        }

        // Relog persistence: weapon +4 glow & armor +4 preserved in UserInfo & SQLite.
        viewer.logout_graceful(Duration::from_secs(2));
        c1.logout_graceful(Duration::from_secs(2));
        let (mut c1_re, ui_re) = login_or_create_char(port100, ACCOUNT_1, CHAR_1, 0, timeout)?;
        let db_w_ench = read_item_enchant_ro(&db100, w_obj)?;
        let db_fa_ench = read_item_enchant_ro(&db100, fa_obj)?;
        if ui_re.enchant_effect != 4 || db_w_ench != 4 || db_fa_ench != 4 {
            gaps.push(format!("relog_persist_mismatch(glow={}, db_w={db_w_ench}, db_fa={db_fa_ench})", ui_re.enchant_effect));
        }
        c1_re.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(gaps.join("; "));
        }
        Ok("100% enchant path ok: neg controls, +0->+4 weapon & full armor stats, +4 glow (UserInfo & CharInfo), relog persist".to_string())
    })();
    h100.shutdown();
    let msg100 = res100.map_err(|e| fail_ev("enchanting_beyond_plus_one (safe/glow) failed", e))?;

    // Part B: 0% overenchant chance — safe +3 weapon/unequipped full-armor +4, blessed reset to +0, normal break to D crystals.
    let (mut h0, port0, db0) = spawn_custom_combat_harness(
        config,
        "l2-oracle-ench0-",
        "[Enchant]\nweaponChance = 0\nmageWeaponChance = 0\narmorChance = 0\nblessedWeaponChance = 0\nblessedMageWeaponChance = 0\n",
    )
    .map_err(fail_msg)?;
    let res0: Result<String, String> = (|| {
        let mut c1 = login_or_create_char(port0, ACCOUNT_1, CHAR_1, 0, timeout)?.0;
        let mut gaps = Vec::new();
        admin_give_adena(&mut c1, CHAR_1, 100_000, timeout)?;
        let inv_w = admin_shop_buy(&mut c1, "weapon-d", D_WEAPON_ID, 1, timeout)?;
        let w_obj = inv_w.iter().find(|i| i.item_id == D_WEAPON_ID).map(|i| i.object_id).ok_or("D weapon 129 missing")?;
        let inv_fa = admin_shop_buy(&mut c1, "armor-d", D_FULL_ARMOR_ID, 1, timeout)?;
        let fa_obj = inv_fa.iter().find(|i| i.item_id == D_FULL_ARMOR_ID).map(|i| i.object_id).ok_or("D full armor 396 missing")?;
        let inv_helm = admin_shop_buy(&mut c1, "armor-d", 45, 1, timeout)?; // Bone Helmet (D, slot 6 non-full-body)
        let helm_obj = inv_helm.iter().find(|i| i.item_id == 45).map(|i| i.object_id).ok_or("D helmet 45 missing")?;
        let _ = admin_shop_buy(&mut c1, "enchant-weapon-normal", SCROLL_EW_D, 10, timeout)?;
        let _ = admin_shop_buy(&mut c1, "enchant-armor-normal", SCROLL_EA_D, 9, timeout)?;
        let _ = admin_shop_buy(&mut c1, "enchant-weapon-blessed", BLESSED_EW_D, 2, timeout)?;

        // Unequipped full-body armor (396) MUST still be safe up to +4 even with armorChance = 0!
        for step in 1..=4 {
            let code = enchant_once(&mut c1, SCROLL_EA_D, fa_obj)?;
            let ench = read_item_enchant_ro(&db0, fa_obj)?;
            if code != 0 || ench != step {
                gaps.push(format!("unequipped_full_armor_safe_{step}_failed(code={code}, db_ench={ench})"));
                break;
            }
        }
        // Non-full-body armor (Bone Helmet 45) MUST be safe up to +3 and break at +3 -> +4 with armorChance = 0!
        for step in 1..=3 {
            let code = enchant_once(&mut c1, SCROLL_EA_D, helm_obj)?;
            let ench = read_item_enchant_ro(&db0, helm_obj)?;
            if code != 0 || ench != step {
                gaps.push(format!("std_armor_safe_{step}_failed(code={code}, db_ench={ench})"));
                break;
            }
        }
        let helm_brk = enchant_once(&mut c1, SCROLL_EA_D, helm_obj)?;
        let helm_alive = item_exists_ro(&db0, helm_obj)?;
        if helm_brk != 1 || helm_alive {
            gaps.push(format!("std_armor_plus_4_break_failed(code={helm_brk}, alive={helm_alive})"));
        }
        // Safe +0 -> +3 on weapon with 0% chance.
        for step in 1..=3 {
            let code = enchant_once(&mut c1, SCROLL_EW_D, w_obj)?;
            let ench = read_item_enchant_ro(&db0, w_obj)?;
            if code != 0 || ench != step {
                gaps.push(format!("weapon_safe_{step}_failed(code={code}, db_ench={ench})"));
                break;
            }
        }
        // Overenchant +3 -> +4 with BLESSED scroll (0% chance): EnchantResult(2), item survives at enchant=0!
        let bw_code = enchant_once(&mut c1, BLESSED_EW_D, w_obj)?;
        let w_alive_after_blessed = item_exists_ro(&db0, w_obj)?;
        let w_ench_after_blessed = read_item_enchant_ro(&db0, w_obj).unwrap_or(-1);
        let bw_left = read_item_amount_ro(&db0, CHAR_1, BLESSED_EW_D)?;
        if bw_code != 2 || !w_alive_after_blessed || w_ench_after_blessed != 0 || bw_left != 1 {
            gaps.push(format!("blessed_fail_mismatch(code={bw_code}, alive={w_alive_after_blessed}, ench={w_ench_after_blessed}, bw_left={bw_left})"));
        }

        // Bring back to +3 safe, then overenchant +3 -> +4 with NORMAL scroll (0% chance): breaks into exact D crystals!
        for _ in 1..=3 {
            let _ = enchant_once(&mut c1, SCROLL_EW_D, w_obj)?;
        }
        let cryst0 = read_item_amount_ro(&db0, CHAR_1, CRYSTAL_D)?;
        let brk_code = enchant_once(&mut c1, SCROLL_EW_D, w_obj)?;
        let w_alive_after_break = item_exists_ro(&db0, w_obj)?;
        let cryst1 = read_item_amount_ro(&db0, CHAR_1, CRYSTAL_D)?;
        // Independent C4 reference crystal yield for D-weapon 2545 cristals at +3 overenchant break:
        // floor(2545 / 2) + 3 * 90 = 1272 + 270 = 1542 D crystals.
        const EXPECTED_D_CRYSTALS_AT_PLUS3: i64 = 1542;
        if brk_code != 1 || w_alive_after_break || (cryst1 - cryst0) != EXPECTED_D_CRYSTALS_AT_PLUS3 {
            gaps.push(format!("normal_break_mismatch(code={brk_code}, alive={w_alive_after_break}, cryst={cryst0}->{cryst1}, exp_delta={EXPECTED_D_CRYSTALS_AT_PLUS3})"));
        }

        c1.logout_graceful(Duration::from_secs(2));
        if !gaps.is_empty() {
            return Err(gaps.join("; "));
        }
        Ok(format!("0% overenchant ok: unequipped full-armor safe +4, std armor +3/+4 break, blessed reset +0, break +{EXPECTED_D_CRYSTALS_AT_PLUS3} D-crystals"))
    })();
    h0.shutdown();
    let msg0 = res0.map_err(|e| fail_ev("enchanting_beyond_plus_one (break/blessed) failed", e))?;
    Ok(format!("{msg100} | {msg0}"))
}


fn round_i32(v: f64) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    let out = v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    out
}

/// Decodes `UserInfo (0x04)` together with `(max_load, evasion, accuracy, critical)`.
fn decode_user_info_extras(
    buf: &[u8],
) -> Result<(crate::wire_client::UserInfoPacket, i32, i32, i32, i32), String> {
    let ui = decode_user_info(buf).map_err(|e| format!("decode UserInfo: {e}"))?;
    if buf.first() != Some(&0x04) {
        return Err("UserInfo opcode mismatch".to_string());
    }
    let mut pos = 1 + 16; // opcode + x,y,z,boat
    if pos + 4 > buf.len() {
        return Err("UserInfo truncated before actor_id".to_string());
    }
    pos += 4; // actor_id
    while pos + 2 <= buf.len() {
        let code = u16::from_le_bytes([buf[pos], buf[pos + 1]]);
        pos += 2;
        if code == 0 {
            break;
        }
    }
    let read_i32 = |offset: usize| -> Result<i32, String> {
        let slice = buf
            .get(offset..offset + 4)
            .ok_or_else(|| format!("UserInfo truncated at byte {offset}"))?;
        Ok(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    };
    let max_load = read_i32(pos + 17 * 4)?;
    let evasion = read_i32(pos + 54 * 4)?;
    let accuracy = read_i32(pos + 55 * 4)?;
    let critical = read_i32(pos + 56 * 4)?;
    Ok((ui, max_load, evasion, accuracy, critical))
}

fn buy_item_obj(
    c: &mut C4WireClient,
    category: &str,
    item_id: i32,
    timeout: Duration,
) -> Result<i32, String> {
    let items = admin_shop_buy(c, category, item_id, 1, timeout)?;
    items
        .iter()
        .find(|i| i.item_id == item_id)
        .map(|i| i.object_id)
        .ok_or_else(|| format!("bought item {item_id} from {category} missing in ItemsList"))
}

fn toggle_equip_and_read(
    c: &mut C4WireClient,
    obj_id: i32,
    timeout: Duration,
) -> Result<(crate::wire_client::UserInfoPacket, i32, i32, i32, i32), String> {
    let seq = c.next_seq();
    c.use_item(obj_id)?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("wait UserInfo after UseItem({obj_id}): {e}"))?;
    decode_user_info_extras(&pkt.body)
}

fn decode_user_info_cur_load(buf: &[u8]) -> Result<i32, String> {
    if buf.first() != Some(&0x04) {
        return Err("UserInfo opcode mismatch".to_string());
    }
    let mut pos = 1 + 16; // opcode + x,y,z,boat
    if pos + 4 > buf.len() {
        return Err("UserInfo truncated before actor_id".to_string());
    }
    pos += 4; // actor_id
    while pos + 2 <= buf.len() {
        let code = u16::from_le_bytes([buf[pos], buf[pos + 1]]);
        pos += 2;
        if code == 0 {
            break;
        }
    }
    let slice = buf
        .get(pos + 16 * 4..pos + 17 * 4)
        .ok_or_else(|| format!("UserInfo truncated at cur_load byte {}", pos + 16 * 4))?;
    Ok(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn wait_weight_penalty(
    c: &mut C4WireClient,
    seq: u64,
    expected: i32,
    label: &str,
    timeout: Duration,
) -> Result<(), String> {
    c.wait_packet(seq, timeout, |p| {
        p.opcode == Some(0xf3)
            && decode_etc_status_update(&p.body).is_ok_and(|vals| vals[1] == expected)
    })
    .map(|_| ())
    .map_err(|e| format!("{label}: expected EtcStatusUpdate weight_penalty={expected}: {e}"))
}

/// Loads `c` via Wooden Arrows (`17`, mass=6) into the overlap window where the partial set
/// hits Weight Penalty grade 1 (`> 0.5 * max_load_partial`) while the full set's `+5759`
/// `p_weight_penalty` threshold offset clears it back to grade 0, then verifies removing
/// `set_piece_oid` restores grade 1 and drops the temporary arrows.
/// Caller must invoke with `set_piece_oid` currently unequipped (partial set).
fn verify_weight_penalty_shift(
    c: &mut C4WireClient,
    char_name: &str,
    set_piece_oid: i32,
    max_load_partial: i32,
    max_load_full: i32,
    label: &str,
    timeout: Duration,
) -> Result<(), String> {
    let cur_load = c
        .packets_from(0)
        .filter(|p| p.opcode == Some(0x04))
        .last()
        .ok_or_else(|| format!("{label}: missing UserInfo before weight penalty check"))
        .and_then(|p| decode_user_info_cur_load(&p.body))?;
    let t1_partial = f64::from(max_load_partial) * 0.5;
    let t1_full = f64::from(max_load_full) * 0.5 + 5759.0;
    let target_load = t1_partial + 500.0;
    if target_load + 12.0 >= t1_full {
        return Err(format!(
            "{label}: weight penalty window invalid (t1_partial={t1_partial:.1}, t1_full={t1_full:.1})"
        ));
    }
    if f64::from(cur_load) >= target_load {
        return Err(format!(
            "{label}: cur_load {cur_load} already exceeds target_load {target_load:.1}"
        ));
    }
    let arrows = (round_i32(target_load) - cur_load + 5) / 6;
    open_admin_panel(c, timeout)?;
    let seq_give = c.next_seq();
    c.bypass(&format!("admin-give-item {char_name} 17 {arrows}"))?;
    let inv_pkt = c
        .wait_packet(seq_give, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("{label}: admin-give-item 17 {arrows} wait 0x1b: {e}"))?;
    let arrows_oid = decode_items_list(&inv_pkt.body)
        .map_err(|e| format!("{label}: decode ItemsList: {e}"))?
        .items
        .iter()
        .find(|it| it.item_id == 17)
        .map(|it| it.object_id)
        .ok_or_else(|| format!("{label}: granted Wooden Arrows (17) missing from ItemsList"))?;
    let ui_loaded = c
        .wait_packet(seq_give, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("{label}: wait UserInfo after arrow grant: {e}"))?;
    let loaded = decode_user_info_cur_load(&ui_loaded.body)?;
    if f64::from(loaded) <= t1_partial || f64::from(loaded) >= t1_full {
        return Err(format!(
            "{label}: loaded weight {loaded} outside ({t1_partial:.1}, {t1_full:.1})"
        ));
    }
    wait_weight_penalty(c, seq_give, 1, &format!("{label}_partial_loaded"), timeout)?;

    // Completing the set adds p_weight_penalty (+5759) -> penalty clears (1 -> 0).
    let seq_eq = c.next_seq();
    c.use_item(set_piece_oid)?;
    wait_weight_penalty(c, seq_eq, 0, &format!("{label}_full_clears_penalty"), timeout)?;

    // Breaking the set removes p_weight_penalty (+5759) -> penalty returns (0 -> 1).
    let seq_un = c.next_seq();
    c.use_item(set_piece_oid)?;
    wait_weight_penalty(c, seq_un, 1, &format!("{label}_broken_restores_penalty"), timeout)?;

    // Clean up temporary Wooden Arrows so subsequent sets start unencumbered.
    let (ax, ay, az) = c.actor_loc();
    let seq_drop = c.next_seq();
    c.drop_item(arrows_oid, arrows, ax, ay, az)?;
    let _ = c
        .wait_packet(seq_drop, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("{label}: wait ItemsList after dropping arrows: {e}"))?;
    wait_weight_penalty(c, seq_drop, 0, &format!("{label}_arrows_dropped"), timeout)?;
    Ok(())
}

fn assert_set_skills(
    c: &mut C4WireClient,
    expected_present: &[i32],
    expected_absent: &[i32],
    label: &str,
    timeout: Duration,
) -> Result<(), String> {
    let skills = fetch_known_skill_ids(c, timeout)?;
    for &id in expected_present {
        if !skills.contains(&id) {
            return Err(format!("{label}: missing expected set skill {id}"));
        }
    }
    for &id in expected_absent {
        if skills.contains(&id) {
            return Err(format!("{label}: unexpected set skill {id} still active"));
        }
    }
    Ok(())
}

/// Live unseeded TCP E2E oracle for `d2.armor_set_bonuses_live`.
/// Zero SQLite access. Verifies D/C/B/A/S armor sets, shield bonuses,
/// conditional bow bonus (Majestic Light), `SkillsList` passive IDs, and
/// negative controls (removing 1 piece disables both set and shield bonuses).
fn check_armor_set_bonuses_live(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut h, port, _db) = spawn_custom_combat_harness(config, "l2-oracle-armor-sets-", "")
        .map_err(fail_msg)?;
    let res: Result<String, String> = (|| {
        let mut c = login_or_create_char(port, ACCOUNT_1, CHAR_1, 0, timeout)?.0;
        admin_set_level(&mut c, 76, timeout)?;
        admin_change_class(&mut c, 1, timeout)?;
        admin_change_class(&mut c, 2, timeout)?;
        admin_give_adena(&mut c, CHAR_1, 200_000_000, timeout)?;

        let mut verified = Vec::new();
        let buy_set = |c: &mut C4WireClient, cat: &str, ids: &[i32]| -> Result<Vec<i32>, String> {
            let mut objs = Vec::with_capacity(ids.len());
            for &id in ids {
                objs.push(buy_item_obj(c, cat, id, timeout)?);
            }
            Ok(objs)
        };
        let unequip_all = |c: &mut C4WireClient, objs: &[i32]| -> Result<(), String> {
            for &oid in objs {
                let _ = toggle_equip_and_read(c, oid, timeout)?;
            }
            Ok(())
        };

        // 1. D-grade Wooden Breastplate Set (23, 2386, 43 -> 3500: pDefMul 1.02, maxHpAdd +41)
        let wood = buy_set(&mut c, "armor-none", &[23, 2386, 43])?;
        let _ = toggle_equip_and_read(&mut c, wood[0], timeout)?;
        let (wood_partial, _, _, _, _) = toggle_equip_and_read(&mut c, wood[1], timeout)?;
        assert_set_skills(&mut c, &[], &[3500], "wood_partial", timeout)?;
        let (wood_full, _, _, _, _) = toggle_equip_and_read(&mut c, wood[2], timeout)?;
        if (wood_full.max_hp - wood_partial.max_hp - 41).abs() > 1 {
            return Err(format!("wood_full maxHp {} vs partial {} (+41 expected)", wood_full.max_hp, wood_partial.max_hp));
        }
        if wood_full.p_def <= wood_partial.p_def {
            return Err(format!("wood_full pDef {} <= partial {}", wood_full.p_def, wood_partial.p_def));
        }
        assert_set_skills(&mut c, &[3500], &[], "wood_full", timeout)?;
        let (wood_removed, _, _, _, _) = toggle_equip_and_read(&mut c, wood[2], timeout)?;
        if wood_removed.max_hp != wood_partial.max_hp || wood_removed.p_def != wood_partial.p_def {
            return Err(format!("wood_removed did not revert: hp {} vs {}, pDef {} vs {}", wood_removed.max_hp, wood_partial.max_hp, wood_removed.p_def, wood_partial.p_def));
        }
        assert_set_skills(&mut c, &[], &[3500], "wood_removed", timeout)?;
        unequip_all(&mut c, &wood[..2])?;
        verified.push("D:Wooden(3500)");

        // 2. D-grade Mithril Breastplate Set + Shield (58, 59, 47 -> 3502; shield 628 -> 3543 maxHp +126)
        let mith = buy_set(&mut c, "armor-d", &[58, 59, 47, 628])?;
        let _ = toggle_equip_and_read(&mut c, mith[0], timeout)?;
        let _ = toggle_equip_and_read(&mut c, mith[1], timeout)?;
        let (mith_full, _, _, _, _) = toggle_equip_and_read(&mut c, mith[2], timeout)?;
        assert_set_skills(&mut c, &[3502], &[3543], "mith_full_no_shield", timeout)?;
        let (mith_shld, _, _, _, _) = toggle_equip_and_read(&mut c, mith[3], timeout)?;
        if (mith_shld.max_hp - mith_full.max_hp - 126).abs() > 1 {
            return Err(format!("mith_shield maxHp {} vs no_shield {} (+126 expected)", mith_shld.max_hp, mith_full.max_hp));
        }
        assert_set_skills(&mut c, &[3502, 3543], &[], "mith_full_with_shield", timeout)?;
        let (mith_broken, _, _, _, _) = toggle_equip_and_read(&mut c, mith[2], timeout)?;
        if (mith_shld.max_hp - mith_broken.max_hp - 126).abs() > 1 {
            return Err(format!("mith_broken kept shield hp bonus: {} vs {}", mith_broken.max_hp, mith_shld.max_hp));
        }
        assert_set_skills(&mut c, &[], &[3502, 3543], "mith_broken", timeout)?;
        unequip_all(&mut c, &[mith[0], mith[1], mith[3]])?;
        verified.push("D:Mithril+Shield(3502,3543)");

        // 3. C-grade Composite Set + Shield (60, 517 -> 3512; shield 107 -> 3546 mDefMul 1.0526)
        let comp = buy_set(&mut c, "armor-c", &[60, 517, 107])?;
        let _ = toggle_equip_and_read(&mut c, comp[0], timeout)?;
        let (comp_full, _, _, _, _) = toggle_equip_and_read(&mut c, comp[1], timeout)?;
        assert_set_skills(&mut c, &[3512], &[3546], "comp_full_no_shield", timeout)?;
        let (comp_shld, _, _, _, _) = toggle_equip_and_read(&mut c, comp[2], timeout)?;
        let exp_comp_mdef = round_i32(f64::from(comp_full.m_def) * 1.0526);
        if (comp_shld.m_def - exp_comp_mdef).abs() > 2 {
            return Err(format!("comp_shield mDef {} vs expected {exp_comp_mdef} (base {})", comp_shld.m_def, comp_full.m_def));
        }
        assert_set_skills(&mut c, &[3512, 3546], &[], "comp_full_with_shield", timeout)?;
        let (comp_broken, _, _, _, _) = toggle_equip_and_read(&mut c, comp[1], timeout)?;
        if comp_broken.m_def != comp_full.m_def {
            return Err(format!("comp_broken mDef {} did not revert to {}", comp_broken.m_def, comp_full.m_def));
        }
        assert_set_skills(&mut c, &[], &[3512, 3546], "comp_broken", timeout)?;
        unequip_all(&mut c, &[comp[0], comp[2]])?;
        // Drop bulky retired chest pieces (Mithril 8670 + Composite 10980) so carried load stays
        // below 50% maxLoad when testing Majestic and Draconic p_weight_penalty (+5759) shifts.
        let (dx, dy, dz) = c.actor_loc();
        for oid in [mith[0], comp[0]] {
            let seq_d = c.next_seq();
            c.drop_item(oid, 1, dx, dy, dz)?;
            let _ = c
                .wait_packet(seq_d, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| format!("drop retired armor {oid}: {e}"))?;
        }
        verified.push("C:Composite+Shield(3512,3546)");

        // 4. B-grade Avadon Robe Set (2406, 2415, 5716, 5732 -> 3523: pDefMul 1.0547, castSpdMul 1.15)
        let ava = buy_set(&mut c, "armor-b", &[2406, 5716, 5732, 2415])?;
        let _ = toggle_equip_and_read(&mut c, ava[0], timeout)?;
        let _ = toggle_equip_and_read(&mut c, ava[1], timeout)?;
        let (ava_partial, _, _, _, _) = toggle_equip_and_read(&mut c, ava[2], timeout)?;
        assert_set_skills(&mut c, &[], &[3523], "avadon_partial", timeout)?;
        let (ava_full, _, _, _, _) = toggle_equip_and_read(&mut c, ava[3], timeout)?;
        let exp_cast = round_i32(f64::from(ava_partial.cast_spd) * 1.15);
        if (ava_full.cast_spd - exp_cast).abs() > 2 || ava_full.p_def <= ava_partial.p_def {
            return Err(format!("avadon_full castSpd {} (exp {exp_cast}) pDef {} (partial {})", ava_full.cast_spd, ava_full.p_def, ava_partial.p_def));
        }
        assert_set_skills(&mut c, &[3523], &[], "avadon_full", timeout)?;
        let (ava_removed, _, _, _, _) = toggle_equip_and_read(&mut c, ava[3], timeout)?;
        if ava_removed.cast_spd != ava_partial.cast_spd || ava_removed.p_def != ava_partial.p_def {
            return Err(format!("avadon_removed did not revert: castSpd {} vs {}", ava_removed.cast_spd, ava_partial.cast_spd));
        }
        assert_set_skills(&mut c, &[], &[3523], "avadon_removed", timeout)?;
        unequip_all(&mut c, &ava[..3])?;
        verified.push("B:AvadonRobe(3523)");

        // 5. A-grade Majestic Leather Set (2395, 2419, 5775, 5787 -> 3539: DEX+1 CON-1 maxMp+240,
        // weightPenaltyBonus+5759 without changing UserInfo maxLoad, Bow pAtkMul 1.08)
        let maj = buy_set(&mut c, "armor-a", &[2395, 5775, 5787, 2419])?;
        let bow = buy_item_obj(&mut c, "weapon-c", 282, timeout)?;
        let sword = buy_item_obj(&mut c, "weapon-none", 1, timeout)?;
        let _ = toggle_equip_and_read(&mut c, bow, timeout)?;
        let _ = toggle_equip_and_read(&mut c, maj[0], timeout)?;
        let _ = toggle_equip_and_read(&mut c, maj[1], timeout)?;
        let (maj_bow_p, maj_bow_p_load, _, _, _) = toggle_equip_and_read(&mut c, maj[2], timeout)?;
        assert_set_skills(&mut c, &[], &[3539], "majestic_partial", timeout)?;
        let (maj_bow_f, maj_bow_f_load, _, _, _) = toggle_equip_and_read(&mut c, maj[3], timeout)?;
        // CON 43->42 drops base maxLoad by 3450 (1.58->1.53 * 69000); p_weight_penalty (+5759)
        // shifts penalty thresholds without changing UserInfo.maxLoad.
        let exp_maj_load_delta = -3450;
        let exp_maj_patk = round_i32(f64::from(maj_bow_p.p_atk) * 1.08);
        if maj_bow_f.dex != maj_bow_p.dex + 1
            || maj_bow_f.con != maj_bow_p.con - 1
            || (maj_bow_f_load - maj_bow_p_load - exp_maj_load_delta).abs() > 2
            || (maj_bow_f.max_mp - maj_bow_p.max_mp - 240).abs() > 2
            || (maj_bow_f.p_atk - exp_maj_patk).abs() > 3
        {
            return Err(format!(
                "majestic_bow_full mismatch: dex {}->{}, con {}->{}, maxLoad {}->{}, maxMp {}->{}, pAtk {}->{} (exp {exp_maj_patk})",
                maj_bow_p.dex, maj_bow_f.dex, maj_bow_p.con, maj_bow_f.con,
                maj_bow_p_load, maj_bow_f_load, maj_bow_p.max_mp, maj_bow_f.max_mp,
                maj_bow_p.p_atk, maj_bow_f.p_atk
            ));
        }
        assert_set_skills(&mut c, &[3539], &[], "majestic_bow_full", timeout)?;
        let (maj_sw_f, _, _, _, _) = toggle_equip_and_read(&mut c, sword, timeout)?;
        let (maj_sw_p, _, _, _, _) = toggle_equip_and_read(&mut c, maj[3], timeout)?;
        if maj_sw_f.p_atk != maj_sw_p.p_atk {
            return Err(format!("majestic sword erroneously received pAtk bonus: full {} vs partial {}", maj_sw_f.p_atk, maj_sw_p.p_atk));
        }
        // `maj[3]` is currently unequipped (partial): verify p_weight_penalty (+5759) clears and restores penalty.
        verify_weight_penalty_shift(
            &mut c,
            CHAR_1,
            maj[3],
            maj_bow_p_load,
            maj_bow_f_load,
            "majestic",
            timeout,
        )?;
        unequip_all(&mut c, &[maj[0], maj[1], maj[2], sword])?;
        let _ = toggle_equip_and_read(&mut c, bow, timeout)?;
        verified.push("A:MajesticLight+BowCond+WeightPenalty(3539)");

        // 6. S-grade Draconic Leather Set (6379, 6382, 6380, 6381 -> 3555)
        let dra = buy_set(&mut c, "armor-s", &[6379, 6380, 6381, 6382])?;
        let _ = toggle_equip_and_read(&mut c, dra[0], timeout)?;
        let _ = toggle_equip_and_read(&mut c, dra[1], timeout)?;
        let (dra_p, dra_p_load, _, _, _) = toggle_equip_and_read(&mut c, dra[2], timeout)?;
        let (dra_f, dra_f_load, _, _, _) = toggle_equip_and_read(&mut c, dra[3], timeout)?;
        if dra_f.str_stat != dra_p.str_stat + 1
            || dra_f.dex != dra_p.dex + 1
            || dra_f.con != dra_p.con - 2
            // CON 43->41 drops base maxLoad by 6900 (1.58->1.48 * 69000); p_weight_penalty (+5759)
            // shifts penalty thresholds without changing UserInfo.maxLoad.
            || (dra_f_load - dra_p_load - (-6900)).abs() > 2
            || (dra_f.max_mp - dra_p.max_mp - 289).abs() > 2
            || dra_f.p_atk <= dra_p.p_atk
            || dra_f.atk_spd <= dra_p.atk_spd
        {
            return Err(format!(
                "draconic_full mismatch: STR {}->{} DEX {}->{} CON {}->{} maxLoad {}->{} maxMp {}->{} pAtk {}->{} atkSpd {}->{}",
                dra_p.str_stat, dra_f.str_stat, dra_p.dex, dra_f.dex, dra_p.con, dra_f.con,
                dra_p_load, dra_f_load, dra_p.max_mp, dra_f.max_mp, dra_p.p_atk, dra_f.p_atk,
                dra_p.atk_spd, dra_f.atk_spd
            ));
        }
        assert_set_skills(&mut c, &[3555], &[], "draconic_full", timeout)?;
        let (dra_rem, _, _, _, _) = toggle_equip_and_read(&mut c, dra[3], timeout)?;
        if dra_rem.str_stat != dra_p.str_stat || dra_rem.atk_spd != dra_p.atk_spd || dra_rem.max_mp != dra_p.max_mp {
            return Err("draconic_removed did not revert".to_string());
        }
        assert_set_skills(&mut c, &[], &[3555], "draconic_removed", timeout)?;
        // `dra[3]` is currently unequipped (partial): verify p_weight_penalty (+5759) clears and restores penalty.
        verify_weight_penalty_shift(
            &mut c,
            CHAR_1,
            dra[3],
            dra_p_load,
            dra_f_load,
            "draconic",
            timeout,
        )?;
        unequip_all(&mut c, &dra[..3])?;
        verified.push("S:Draconic+WeightPenalty(3555)");

        // 7. S-grade Imperial Crusader Heavy + Shield (6373,6374,6378,6375,6376 -> 3553; shield 6377 -> 3554)
        let ic = buy_set(&mut c, "armor-s", &[6373, 6374, 6375, 6376, 6378, 6377])?;
        for &oid in &ic[..3] {
            let _ = toggle_equip_and_read(&mut c, oid, timeout)?;
        }
        let (ic_p, _, _, _, _) = toggle_equip_and_read(&mut c, ic[3], timeout)?;
        assert_set_skills(&mut c, &[], &[3553, 3554], "ic_partial", timeout)?;
        let (ic_f, _, _, _, _) = toggle_equip_and_read(&mut c, ic[4], timeout)?;
        if ic_f.str_stat != ic_p.str_stat + 2
            || ic_f.dex != ic_p.dex - 2
            || (ic_f.max_hp - ic_p.max_hp - 445).abs() > 2
            || ic_f.p_def <= ic_p.p_def
        {
            return Err(format!(
                "ic_full mismatch: STR {}->{} DEX {}->{} maxHp {}->{} pDef {}->{}",
                ic_p.str_stat, ic_f.str_stat, ic_p.dex, ic_f.dex, ic_p.max_hp, ic_f.max_hp, ic_p.p_def, ic_f.p_def
            ));
        }
        assert_set_skills(&mut c, &[3553], &[3554], "ic_full_no_shield", timeout)?;
        let _ = toggle_equip_and_read(&mut c, ic[5], timeout)?;
        assert_set_skills(&mut c, &[3553, 3554], &[], "ic_full_with_shield", timeout)?;
        let (ic_broken, _, _, _, _) = toggle_equip_and_read(&mut c, ic[4], timeout)?;
        if ic_broken.str_stat != ic_p.str_stat || (ic_broken.max_hp - ic_p.max_hp).abs() > 2 {
            return Err(format!("ic_broken did not revert: STR {} vs {}, maxHp {} vs {}", ic_broken.str_stat, ic_p.str_stat, ic_broken.max_hp, ic_p.max_hp));
        }
        assert_set_skills(&mut c, &[], &[3553, 3554], "ic_broken", timeout)?;

        c.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "armor sets live ok ({} sets, positive + negative controls): {}, S:ImperialCrusader+Shield(3553,3554)",
            verified.len() + 1,
            verified.join(", ")
        ))
    })();
    h.shutdown();
    res.map_err(|e| fail_ev("armor_set_bonuses_live failed", e))
}

fn latest_item_amount_in_log(c: &C4WireClient, item_id: i32, since_seq: u64) -> Option<u32> {
    let mut found = None;
    for pkt in c.packets_from(since_seq) {
        if pkt.opcode == Some(0x1b)
            && let Ok(list) = decode_items_list(&pkt.body)
        {
            let total: u32 = list
                .items
                .iter()
                .filter(|it| it.item_id == item_id)
                .map(|it| it.amount)
                .sum();
            found = Some(total);
        }
    }
    found
}

/// Live unseeded TCP E2E oracle for `d2.weapon_sa_stat_and_economy`.
/// Zero SQLite access. Verifies stat SAs (Focus, Health, Magic Power + 1.15x MP,
/// Quick Recovery bow reuse), Cheap Shot bow MP savings, Miser soulshot savings,
/// and on-crit procs (Critical Drain 5604 + Critical Bleed 5616 -> 3054) with
/// positive and negative controls.
fn check_weapon_sa_stat_and_economy(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut h, port, _db) = spawn_custom_combat_harness(config, "l2-oracle-wsa-", "")
        .map_err(fail_msg)?;
    let res: Result<String, String> = (|| {
        let mut f = login_or_create_char(port, ACCOUNT_1, CHAR_1, 0, timeout)?.0;
        let mut t = login_or_create_char(port, ACCOUNT_2, CHAR_2, 0, timeout)?.0;
        let mut m = login_or_create_char(port, ACCOUNT_3, CHAR_3, HUMAN_MYSTIC_CLASS_ID, timeout)?.0;
        let fid = f.actor_id().ok_or("missing fighter actor_id")?;
        let tid = t.actor_id().ok_or("missing target actor_id")?;
        let mid = m.actor_id().ok_or("missing mystic actor_id")?;

        admin_set_level(&mut f, 76, timeout)?;
        admin_change_class(&mut f, 1, timeout)?;
        admin_change_class(&mut f, 2, timeout)?;
        admin_set_level(&mut t, 76, timeout)?;
        admin_change_class(&mut t, 1, timeout)?;
        admin_change_class(&mut t, 2, timeout)?;
        admin_set_level(&mut m, 76, timeout)?;
        admin_change_class(&mut m, 11, timeout)?;
        admin_change_class(&mut m, 12, timeout)?;
        admin_give_adena(&mut f, CHAR_1, 200_000_000, timeout)?;
        admin_give_adena(&mut t, CHAR_2, 200_000_000, timeout)?;
        admin_give_adena(&mut m, CHAR_3, 200_000_000, timeout)?;
        admin_teleport_and_appear(&mut t, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut t_armor_objs = Vec::new();
        for sid in [6373, 6374, 6378, 6375, 6376, 6377] {
            let oid = buy_item_obj(&mut t, "armor-s", sid, timeout)?;
            let _ = toggle_equip_and_read(&mut t, oid, timeout)?;
            t_armor_objs.push(oid);
        }
        admin_full_buff(&mut t, timeout)?;

        // 1. Stat SA: Stormbringer (72) vs Focus (4682)
        let sb_base = buy_item_obj(&mut f, "weapon-c", 72, timeout)?;
        let sb_focus = buy_item_obj(&mut f, "weapon-c", 4682, timeout)?;
        let (_, _, _, _, crit_base) = toggle_equip_and_read(&mut f, sb_base, timeout)?;
        let (_, _, _, _, crit_focus) = toggle_equip_and_read(&mut f, sb_focus, timeout)?;
        if crit_focus - crit_base < 50 {
            return Err(format!("Stormbringer Focus crit {crit_focus} vs base {crit_base}"));
        }
        let (_, _, _, _, crit_back) = toggle_equip_and_read(&mut f, sb_base, timeout)?;
        if crit_back != crit_base {
            return Err(format!("Focus crit did not revert: {crit_back} vs {crit_base}"));
        }

        // 2. Stat SA: Elysian (164) vs Health (5602, maxHpMul 1.25)
        let el_base = buy_item_obj(&mut f, "weapon-a", 164, timeout)?;
        let el_hp = buy_item_obj(&mut f, "weapon-a", 5602, timeout)?;
        let (ui_el_base, _, _, _, _) = toggle_equip_and_read(&mut f, el_base, timeout)?;
        let (ui_el_hp, _, _, _, _) = toggle_equip_and_read(&mut f, el_hp, timeout)?;
        // Gladiator's Boost HP (211) adds flat maxHpAdd after maxHpMul (211 lv7/8/10 -> 150/etc.);
        // verify exact formula using base_without_add * 1.25 + add (and exact revert below).
        // Gladiator Lv76 has Boost HP (211) lv3 (+150 flat maxHpAdd applied after maxHpMul).
        let exp_hp = round_i32((f64::from(ui_el_base.max_hp) - 150.0) * 1.25 + 150.0);
        if (ui_el_hp.max_hp - exp_hp).abs() > 2 {
            return Err(format!("Elysian Health maxHp {} vs expected {exp_hp} (base {})", ui_el_hp.max_hp, ui_el_base.max_hp));
        }
        let (ui_el_back, _, _, _, _) = toggle_equip_and_read(&mut f, el_base, timeout)?;
        if ui_el_back.max_hp != ui_el_base.max_hp {
            return Err(format!("Health maxHp did not revert: {} vs {}", ui_el_back.max_hp, ui_el_base.max_hp));
        }

        // 3. Stat SA: Nirvana Axe - Magic Power (7707, mAtkAdd +99, magicalMpConsumeRateMul 1.15) vs Sage Staff (200)
        admin_teleport_and_appear(&mut m, OPEN_SPOT.0 + 200, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        m.pump(Duration::from_millis(200));
        let staff_200 = buy_item_obj(&mut m, "weapon-c", 200, timeout)?;
        let nirvana = buy_item_obj(&mut m, "weapon-c", 7707, timeout)?;
        let (m_base_ui, _, _, _, _) = toggle_equip_and_read(&mut m, staff_200, timeout)?;
        select_target(&mut m, tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let m_skills = fetch_known_skill_ids(&mut m, timeout)?;
        let nuke_id = [1230, 1235, 1172, 1177]
            .into_iter()
            .find(|id| m_skills.contains(id))
            .unwrap_or(1177);
        let measure_wind_strike_mp = |m: &mut C4WireClient| -> Result<u32, String> {
            // Top MP to exact max_mp via GM fixture helper so silent 3s passive regen is 0.0.
            let mut prev = refill_mp_fixture(m, mid, timeout)?;
            let seq = m.next_seq();
            m.skill_use(nuke_id, true, false)?;
            m.wait_packet(seq, Duration::from_secs(8), |p| p.opcode == Some(0x76))
                .map_err(|e| {
                    let seen: Vec<String> = m
                        .packets_from(seq)
                        .map(|p| format!("{:?}(len={})", p.opcode.map(|o| format!("0x{o:02x}")), p.body.len()))
                        .collect();
                    format!("wait MagicSkillLaunched(0x76) after skill {nuke_id}: {e}; seen={seen:?}")
                })?;
            // Wait past cast completion (~400ms after 0x76) so mp_consume2 is also captured.
            m.pump(Duration::from_millis(900));
            let mut spent = 0u32;
            for pkt in m.packets_from(seq) {
                if pkt.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&pkt.body)
                    && su.object_id == mid
                    && let Some(&(_, cur)) = su.attrs.iter().find(|&&(a, _)| a == 11)
                {
                    if cur < prev {
                        spent += prev - cur;
                    }
                    prev = cur;
                }
            }
            Ok(spent)
        };
        let mp_cost_200 = measure_wind_strike_mp(&mut m)?;
        m.pump(Duration::from_millis(6200));
        let (m_nirv_ui, _, _, _, _) = toggle_equip_and_read(&mut m, nirvana, timeout)?;
        if m_nirv_ui.m_atk <= m_base_ui.m_atk {
            return Err(format!("Nirvana Magic Power mAtk {} <= base {}", m_nirv_ui.m_atk, m_base_ui.m_atk));
        }
        let mp_cost_7707 = measure_wind_strike_mp(&mut m)?;
        if mp_cost_7707 <= mp_cost_200 {
            return Err(format!("Nirvana Magic Power skill {nuke_id} MP cost {mp_cost_7707} <= base {mp_cost_200}"));
        }

        // 4. Quick Recovery (4815, atkReuseMul 0.80 -> 10% faster bow cycle) vs base Elemental Bow (282)
        admin_teleport_and_appear(&mut f, OPEN_SPOT.0 + 250, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let _ = admin_shop_buy(&mut f, "supply-arrows", 1342, 120, timeout)?;
        let _ = admin_shop_buy(&mut f, "supply-arrows", 1343, 120, timeout)?;
        let _ = admin_shop_buy(&mut f, "supply-soulshots", 1465, 300, timeout)?;
        let bow_282 = buy_item_obj(&mut f, "weapon-c", 282, timeout)?;
        let bow_4815 = buy_item_obj(&mut f, "weapon-c", 4815, timeout)?;
        let bow_4818 = buy_item_obj(&mut f, "weapon-c", 4818, timeout)?;
        let bow_4827 = buy_item_obj(&mut f, "weapon-b", 4827, timeout)?;
        let bow_284 = buy_item_obj(&mut f, "weapon-b", 284, timeout)?;
        select_target(&mut f, tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;

        let measure_bow_two_cycles_ms = |f: &mut C4WireClient, t: &mut C4WireClient| -> Result<u64, String> {
            admin_full_buff(t, timeout)?;
            let seq = f.next_seq();
            f.attack(tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            f.wait_packet(seq, timeout, |p| decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == tid))?;
            let t0 = Instant::now();
            let mut cur_seq = f.next_seq();
            for _ in 0..2 {
                f.wait_packet(cur_seq, timeout, |p| decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == tid))?;
                cur_seq = f.next_seq();
            }
            let elapsed = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
            let _ = stop_auto_attack(f, (OPEN_SPOT.0 + 250, OPEN_SPOT.1, OPEN_SPOT.2));
            Ok(elapsed)
        };
        let _ = toggle_equip_and_read(&mut f, bow_282, timeout)?;
        let base_cycle_ms = measure_bow_two_cycles_ms(&mut f, &mut t)?;
        f.pump(Duration::from_millis(2500));
        let _ = toggle_equip_and_read(&mut f, bow_4815, timeout)?;
        let qr_cycle_ms = measure_bow_two_cycles_ms(&mut f, &mut t)?;
        if qr_cycle_ms >= base_cycle_ms {
            return Err(format!("Quick Recovery 2-cycle {qr_cycle_ms}ms not faster than base {base_cycle_ms}ms"));
        }

        // 5. Cheap Shot SA: 4818 (normal mp=7, cheap={mp:2, chance:46}) vs negative control 282 (always 7 MP).
        // Top MP to exact max_mp via GM fixture helper before each shot so
        // silent 3-second passive MP regen is strictly 0.0 and never masks a 2 or 7 MP deduction.
        let collect_bow_mp_drops = |f: &mut C4WireClient, t: &mut C4WireClient, shots: usize, stop_when_both: bool| -> Result<Vec<i32>, String> {
            admin_full_buff(t, timeout)?;
            let f_max_mp = latest_user_info_for(f, fid, 0).map(|u| u32::try_from(u.max_mp.max(0)).unwrap_or(0)).ok_or("missing fighter max_mp")?;
            let mut drops = Vec::new();
            let _ = refill_mp_fixture(f, fid, timeout)?;
            let mut cursor = f.next_seq();
            f.attack(tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            let mut saw_2 = false;
            let mut saw_7 = false;
            for shot_idx in 0..shots {
                let Ok(_) = f.wait_packet(cursor, Duration::from_secs(5), |p| decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == tid)) else {
                    break;
                };
                if let Some(shot_mp) = latest_actor_mp(f, fid, cursor) {
                    let d = f_max_mp as i32 - shot_mp as i32;
                    if d > 0 {
                        drops.push(d);
                        if d == 2 { saw_2 = true; }
                        if d == 7 { saw_7 = true; }
                    }
                }
                if stop_when_both && saw_2 && saw_7 {
                    break;
                }
                let _ = refill_mp_fixture(f, fid, timeout)?;
                cursor = f.next_seq();
                t.pump(Duration::from_millis(20));
                if shot_idx % 5 == 4 || latest_actor_hp(t, tid, 0).unwrap_or(1000) < 2500 {
                    let _ = admin_full_buff(t, timeout);
                }
            }
            let _ = stop_auto_attack(f, (OPEN_SPOT.0 + 250, OPEN_SPOT.1, OPEN_SPOT.2));
            f.pump(Duration::from_millis(2500));
            Ok(drops)
        };
        let _ = toggle_equip_and_read(&mut f, bow_4818, timeout)?;
        let cheap_drops = collect_bow_mp_drops(&mut f, &mut t, 45, true)?;
        if !cheap_drops.contains(&2) || !cheap_drops.contains(&7) {
            return Err(format!("Cheap Shot 4818 expected both 2 and 7 MP deductions, got {cheap_drops:?}"));
        }
        let _ = toggle_equip_and_read(&mut f, bow_282, timeout)?;
        let ctrl_mp_drops = collect_bow_mp_drops(&mut f, &mut t, 8, false)?;
        if ctrl_mp_drops.is_empty() || ctrl_mp_drops.contains(&2) || !ctrl_mp_drops.iter().all(|&d| d == 7) {
            return Err(format!("non-Cheap-Shot 282 MP deductions unexpected: {ctrl_mp_drops:?}"));
        }

        // 6. Miser SA: 4827 (B-grade ss=3, miser={count:2, chance:30}) vs negative control 284 (always 3 SS)
        let collect_miser_drops = |f: &mut C4WireClient, t: &mut C4WireClient, shots: usize, stop_when_both: bool| -> Result<Vec<i32>, String> {
            admin_full_buff(t, timeout)?;
            let mut drops = Vec::new();
            let seq_auto = f.next_seq();
            f.auto_soulshot(1465, true)?;
            f.pump(Duration::from_millis(200));
            let mut prev_ss = latest_item_amount_in_log(f, 1465, seq_auto)
                .or_else(|| latest_item_amount_in_log(f, 1465, 0))
                .ok_or("missing B-soulshot 1465 count")?;
            let mut cursor = f.next_seq();
            f.attack(tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            let mut saw_2 = false;
            let mut saw_3 = false;
            for shot_idx in 0..shots {
                let Ok(_) = f.wait_packet(cursor, Duration::from_secs(5), |p| decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == tid)) else {
                    break;
                };
                if let Some(new_ss) = latest_item_amount_in_log(f, 1465, cursor) {
                    let delta = prev_ss as i32 - new_ss as i32;
                    if delta > 0 {
                        drops.push(delta);
                        if delta == 2 { saw_2 = true; }
                        if delta == 3 { saw_3 = true; }
                        prev_ss = new_ss;
                    }
                }
                cursor = f.next_seq();
                if stop_when_both && saw_2 && saw_3 {
                    break;
                }
                t.pump(Duration::from_millis(20));
                if shot_idx % 5 == 4 || latest_actor_hp(t, tid, 0).unwrap_or(1000) < 2500 {
                    let _ = admin_full_buff(t, timeout);
                }
            }
            let _ = stop_auto_attack(f, (OPEN_SPOT.0 + 250, OPEN_SPOT.1, OPEN_SPOT.2));
            let _ = f.auto_soulshot(1465, false);
            f.pump(Duration::from_millis(2500));
            Ok(drops)
        };
        let _ = toggle_equip_and_read(&mut f, bow_4827, timeout)?;
        let miser_drops = collect_miser_drops(&mut f, &mut t, 55, true)?;
        if !miser_drops.contains(&2) || !miser_drops.contains(&3) {
            return Err(format!("Miser 4827 expected both 2 and 3 SS deductions, got {miser_drops:?}"));
        }
        let _ = toggle_equip_and_read(&mut f, bow_284, timeout)?;
        let ctrl_ss_drops = collect_miser_drops(&mut f, &mut t, 8, false)?;
        if ctrl_ss_drops.is_empty() || ctrl_ss_drops.contains(&2) || !ctrl_ss_drops.iter().all(|&d| d == 3) {
            return Err(format!("non-Miser 284 SS deductions unexpected: {ctrl_ss_drops:?}"));
        }

        // 7. On-crit SA procs (ZERO Vampiric Rage buff on fighter!):
        //    Elysian Critical Drain (5604, +19 HP) vs base Elysian (164),
        //    plus Bloody Orchid Critical Bleed (5616 -> 3054-1).
        admin_teleport_and_appear(&mut f, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_full_buff(&mut t, timeout)?;
        let t_wpn = buy_item_obj(&mut t, "weapon-a", 164, timeout)?;
        let _ = toggle_equip_and_read(&mut t, t_wpn, timeout)?;
        let inv_hp = admin_shop_buy(&mut t, "supply-potions", 1539, 80, timeout)?;
        let t_hp_pot = inv_hp
            .iter()
            .find(|i| i.item_id == 1539)
            .map(|i| i.object_id)
            .ok_or("Greater Healing Potion 1539 missing")?;
        let el_drain = buy_item_obj(&mut f, "weapon-a", 5604, timeout)?;
        let dagger_bleed = buy_item_obj(&mut f, "weapon-a", 5616, timeout)?;
        // Remove target armor so CP drains fast and melee hits deal direct HP damage.
        for &oid in &t_armor_objs {
            let _ = toggle_equip_and_read(&mut t, oid, timeout)?;
        }
        let latest_cp = |c: &C4WireClient, id: i32| -> Option<u32> {
            let mut cp = None;
            for pkt in c.packets_from(0) {
                if pkt.opcode == Some(0x04)
                    && let Ok(ui) = decode_user_info(&pkt.body)
                    && ui.actor_id == id
                {
                    cp = Some(u32::try_from(ui.cp.max(0)).unwrap_or(0));
                } else if pkt.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&pkt.body)
                    && su.object_id == id
                    && let Some(&(_, v)) = su.attrs.iter().find(|&&(a, _)| a == 33)
                {
                    cp = Some(v);
                }
            }
            cp
        };

        // Strip target CP to 0 FIRST so CP absorption never masks dealt HP damage.
        let _ = toggle_equip_and_read(&mut f, el_base, timeout)?;
        select_target(&mut f, tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut cp_cursor = f.next_seq();
        f.attack(tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
        for _ in 0..30 {
            let _ = f.wait_packet(cp_cursor, Duration::from_secs(3), |p| decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == tid));
            cp_cursor = f.next_seq();
            t.pump(Duration::from_millis(200));
            if latest_actor_hp(&t, tid, 0).unwrap_or(1000) < 2500 {
                let _ = t.use_item(t_hp_pot);
            }
            if latest_cp(&t, tid).unwrap_or(1) == 0 {
                break;
            }
        }
        let _ = stop_auto_attack(&mut f, (OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2));
        f.pump(Duration::from_millis(150));
        // Re-equip target armor now that CP=0 so target takes steady HP damage without dying during crit loops.
        for &oid in &t_armor_objs {
            let _ = toggle_equip_and_read(&mut t, oid, timeout)?;
        }

        // Injure fighter AFTER stripping target CP so passive regen cannot top HP back to max
        // before the Critical Drain crit lands.
        let f_max_hp = latest_user_info_for(&f, fid, 0).map(|u| u32::try_from(u.max_hp.max(0)).unwrap_or(0)).ok_or("missing f_max_hp")?;
        let injure_fighter = |f: &mut C4WireClient, t: &mut C4WireClient| -> Result<u32, String> {
            select_target(t, fid, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            let mut hurt_cursor = t.next_seq();
            t.attack(fid, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            for _ in 0..40 {
                let Ok(_) = t.wait_packet(hurt_cursor, Duration::from_secs(3), |p| decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == tid && d == fid)) else {
                    break;
                };
                hurt_cursor = t.next_seq();
                f.pump(Duration::from_millis(650));
                if let Some(hp) = latest_actor_hp(f, fid, 0)
                    && hp + 600 < f_max_hp
                {
                    let _ = stop_auto_attack(t, OPEN_SPOT);
                    f.pump(Duration::from_millis(150));
                    return Ok(latest_actor_hp(f, fid, 0).unwrap_or(hp));
                }
            }
            let _ = stop_auto_attack(t, OPEN_SPOT);
            Err(format!("setup failed: target did not injure fighter below max_hp-600 (f_hp={:?}/{f_max_hp})", latest_actor_hp(f, fid, 0)))
        };
        let _ = injure_fighter(&mut f, &mut t)?;

        // Anchor passive HP regen rate (HP/s) using two idle standing StatusUpdate (0x0e) broadcasts
        // so Critical Drain (+19 HP instant on crit landing) is mathematically invariant to 3s regen cadence.
        let is_f_hp_su = |p: &crate::wire_client::LoggedPacket| -> bool {
            p.opcode == Some(0x0e)
                && decode_status_update(&p.body)
                    .is_ok_and(|su| su.object_id == fid && su.attrs.iter().any(|&(a, _)| a == 9))
        };
        let extract_f_hp = |p: &crate::wire_client::LoggedPacket| -> Option<u32> {
            if p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == fid
                && let Some(&(_, cur)) = su.attrs.iter().find(|&&(a, _)| a == 9)
            {
                return Some(cur);
            }
            None
        };
        let su1_seq = f.next_seq();
        let su1_pkt = f.wait_packet(su1_seq, Duration::from_secs(5), is_f_hp_su)
            .map_err(|e| format!("wait first idle HP StatusUpdate: {e}"))?;
        let su1_at = Instant::now();
        let su1_hp = extract_f_hp(&su1_pkt).ok_or("missing HP attr in su1")?;
        let mut su2_seq = su1_pkt.seq + 1;
        let mut last_su_at = su1_at;
        let mut last_su_hp = su1_hp;
        for _ in 0..5 {
            let su2_pkt = f.wait_packet(su2_seq, Duration::from_secs(5), is_f_hp_su)
                .map_err(|e| format!("wait second idle HP StatusUpdate: {e}"))?;
            last_su_at = Instant::now();
            last_su_hp = extract_f_hp(&su2_pkt).ok_or("missing HP attr in su2")?;
            su2_seq = su2_pkt.seq + 1;
            if last_su_at.duration_since(su1_at).as_secs_f64() >= 2.0 {
                break;
            }
        }
        let idle_dt_s = last_su_at.duration_since(su1_at).as_secs_f64().max(0.5);
        let regen_per_s = ((f64::from(last_su_hp) - f64::from(su1_hp)) / idle_dt_s).max(0.0);
        if idle_dt_s < 2.0 || regen_per_s > 25.0 {
            return Err(format!("invalid idle regen calibration: su1={su1_hp} su2={last_su_hp} dt={idle_dt_s:.2}s rate={regen_per_s:.2}/s"));
        }
        if last_su_hp + 50 >= f_max_hp {
            return Err(format!("fighter regenerated too close to full before Critical Drain: {last_su_hp}/{f_max_hp}"));
        }

        // Positive control: Elysian - Critical Drain (5604) emits a StatusUpdate with +19 HP excess above regen.
        let _ = toggle_equip_and_read(&mut f, el_drain, timeout)?;
        let t_non_bleed_seq = t.next_seq();
        let mut drain_excesses = Vec::new();
        let mut saw_crit_drain = false;
        let mut seen_crits = 0usize;
        let mut cur_seq = f.next_seq();
        let mut hits_seen = 0usize;
        f.attack(tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
        while hits_seen < 200 && !saw_crit_drain {
            let Ok(pkt) = f.wait_packet(cur_seq, Duration::from_secs(4), |p| {
                decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == tid) || is_f_hp_su(p)
            }) else {
                break;
            };
            cur_seq = f.next_seq();
            if let Some(cur_hp) = extract_f_hp(&pkt) {
                let dt_s = last_su_at.elapsed().as_secs_f64();
                let delta = f64::from(cur_hp) - f64::from(last_su_hp);
                last_su_at = Instant::now();
                last_su_hp = cur_hp;
                let _ = (dt_s, delta);
                continue;
            }
            hits_seen += 1;
            let is_crit = decode_atk_hdr(&pkt.body).is_some_and(|(_, _, dmg, flags)| dmg > 0 && (flags & 0x20) != 0);
            if is_crit {
                seen_crits += 1;
                let deadline = Instant::now() + Duration::from_millis(1200);
                while Instant::now() < deadline {
                    let rem = deadline.saturating_duration_since(Instant::now());
                    let Ok(su_pkt) = f.wait_packet(cur_seq, rem, is_f_hp_su) else {
                        break;
                    };
                    cur_seq = f.next_seq();
                    if let Some(cur_hp) = extract_f_hp(&su_pkt) {
                        let dt_s = last_su_at.elapsed().as_secs_f64();
                        let delta = f64::from(cur_hp) - f64::from(last_su_hp);
                        let excess = delta - regen_per_s * dt_s;
                        last_su_at = Instant::now();
                        last_su_hp = cur_hp;
                        drain_excesses.push(format!("{delta:.0}-reg({:.1})={excess:.1}", regen_per_s * dt_s));
                        if (14.0..=24.0).contains(&excess) {
                            saw_crit_drain = true;
                            break;
                        }
                    }
                }
            }
            if !saw_crit_drain && last_su_hp + 25 >= f_max_hp {
                let _ = stop_auto_attack(&mut f, (OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2));
                last_su_hp = injure_fighter(&mut f, &mut t)?;
                let re_seq = f.next_seq();
                if let Ok(re_pkt) = f.wait_packet(re_seq, Duration::from_secs(5), is_f_hp_su)
                    && let Some(hp) = extract_f_hp(&re_pkt)
                {
                    last_su_at = Instant::now();
                    last_su_hp = hp;
                }
                cur_seq = f.next_seq();
                f.attack(tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            }
            t.pump(Duration::from_millis(20));
            if latest_actor_hp(&t, tid, 0).unwrap_or(1000) < 4000 {
                let _ = t.use_item(t_hp_pot);
            }
        }
        let _ = stop_auto_attack(&mut f, (OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2));
        if !saw_crit_drain {
            return Err(format!(
                "Critical Drain 5604 never emitted +19 HP excess on landed crit within {hits_seen} hits (seen_crits={seen_crits}, regen_per_s={regen_per_s:.2}, excesses={drain_excesses:?}, f_hp={last_su_hp}/{f_max_hp}, t_cp={:?})",
                latest_cp(&t, tid)
            ));
        }

        // Negative control on base Elysian 164: MUST observe at least one landed crit and NO +19 HP excess above regen.
        let _ = toggle_equip_and_read(&mut f, el_base, timeout)?;
        if last_su_hp + 50 >= f_max_hp {
            last_su_hp = injure_fighter(&mut f, &mut t)?;
        }
        let ctrl_su_seq = f.next_seq();
        if let Ok(su_pkt) = f.wait_packet(ctrl_su_seq, Duration::from_secs(4), is_f_hp_su)
            && let Some(hp) = extract_f_hp(&su_pkt)
        {
            last_su_at = Instant::now();
            last_su_hp = hp;
        }
        let mut ctrl_cursor = f.next_seq();
        f.attack(tid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
        let mut saw_ctrl_crit = false;
        let mut ctrl_excesses = Vec::new();
        let mut ctrl_hits = 0usize;
        while ctrl_hits < 200 && !saw_ctrl_crit {
            let Ok(pkt) = f.wait_packet(ctrl_cursor, Duration::from_secs(4), |p| {
                decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == tid) || is_f_hp_su(p)
            }) else {
                break;
            };
            ctrl_cursor = f.next_seq();
            if let Some(cur_hp) = extract_f_hp(&pkt) {
                last_su_at = Instant::now();
                last_su_hp = cur_hp;
                continue;
            }
            ctrl_hits += 1;
            let is_crit = decode_atk_hdr(&pkt.body).is_some_and(|(_, _, dmg, flags)| dmg > 0 && (flags & 0x20) != 0);
            if is_crit {
                saw_ctrl_crit = true;
                let deadline = Instant::now() + Duration::from_millis(1000);
                while Instant::now() < deadline {
                    let rem = deadline.saturating_duration_since(Instant::now());
                    let Ok(su_pkt) = f.wait_packet(ctrl_cursor, rem, is_f_hp_su) else {
                        break;
                    };
                    ctrl_cursor = f.next_seq();
                    if let Some(cur_hp) = extract_f_hp(&su_pkt) {
                        let dt_s = last_su_at.elapsed().as_secs_f64();
                        let delta = f64::from(cur_hp) - f64::from(last_su_hp);
                        let excess = delta - regen_per_s * dt_s;
                        last_su_at = Instant::now();
                        last_su_hp = cur_hp;
                        ctrl_excesses.push(excess);
                    }
                }
            }
            t.pump(Duration::from_millis(20));
            if latest_actor_hp(&t, tid, 0).unwrap_or(1000) < 4000 {
                let _ = t.use_item(t_hp_pot);
            }
        }
        let _ = stop_auto_attack(&mut f, (OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2));
        if !saw_ctrl_crit {
            return Err("base Elysian 164 negative control never landed a crit within 200 swings".to_string());
        }
        if ctrl_excesses.iter().any(|&ex| ex > 8.0) {
            return Err(format!("base Elysian 164 erroneously healed like Critical Drain on crit: excesses={ctrl_excesses:?}, regen_per_s={regen_per_s:.2}"));
        }
        // Negative control for Critical Bleed: neither Elysian (5604) nor base Elysian (164) may apply 3054.
        t.pump(Duration::from_millis(120));
        if t.packets_from(t_non_bleed_seq).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|es| es.iter().any(|&(sid, _, _)| sid == 3054))
        }) {
            return Err("non-bleed weapon (5604/164) erroneously applied Critical Bleed 3054".to_string());
        }

        // On-crit debuff proc: Bloody Orchid - Critical Bleed (5616 -> 3054-1, chance=35%, baseLandRate=12, CON save)
        // on Human Mystic `m` wearing Imperial Crusader Heavy (no shield, CON=27-2=25 -> 17% land rate) so `m`
        // survives full-buffed `f` (`admin_full_buff` boosts crit rate & atk speed after 5604/164 drain checks).
        let _ = toggle_equip_and_read(&mut f, dagger_bleed, timeout)?;
        admin_full_buff(&mut f, timeout)?;
        admin_teleport_and_appear(&mut t, OPEN_SPOT.0 - 800, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut m, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        for armor_id in [6373, 6374, 6378, 6375, 6376] {
            let oid = buy_item_obj(&mut m, "armor-s", armor_id, timeout)?;
            let _ = toggle_equip_and_read(&mut m, oid, timeout)?;
        }
        admin_full_buff(&mut m, timeout)?;
        let inv_m_hp = admin_shop_buy(&mut m, "supply-potions", 1539, 80, timeout)?;
        let m_hp_pot = inv_m_hp
            .iter()
            .find(|i| i.item_id == 1539)
            .map(|i| i.object_id)
            .ok_or("Greater Healing Potion 1539 missing for m")?;
        select_target(&mut f, mid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        let mut bleed_cursor = f.next_seq();
        let m_seq0 = m.next_seq();
        f.attack(mid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
        let mut saw_bleed = false;
        let mut seen_bleed_crits = 0usize;
        let mut bleed_hits = 0usize;
        for _hit_idx in 0..500 {
            let Ok(pkt) = f.wait_packet(bleed_cursor, Duration::from_secs(3), |p| decode_atk_hdr(&p.body).is_some_and(|(s, d, _, _)| s == fid && d == mid)) else {
                break;
            };
            bleed_hits += 1;
            if decode_atk_hdr(&pkt.body).is_some_and(|(_, _, dmg, flags)| dmg > 0 && (flags & 0x20) != 0) {
                seen_bleed_crits += 1;
            }
            m.pump(Duration::from_millis(80));
            if m.packets_from(m_seq0).any(|p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body)
                        .is_ok_and(|es| es.iter().any(|&(sid, _, _)| sid == 3054))
            }) {
                saw_bleed = true;
                break;
            }
            bleed_cursor = f.next_seq();
            m.pump(Duration::from_millis(20));
            if latest_actor_hp(&m, mid, 0).unwrap_or(1000) < 3500 {
                let _ = m.use_item(m_hp_pot);
                let _ = admin_set_level(&mut m, 76, timeout);
            }
        }
        let _ = stop_auto_attack(&mut f, (OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2));
        if !saw_bleed {
            let m_died = m.packets_from(m_seq0).any(|p| {
                p.opcode == Some(0x06)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == mid
            });
            return Err(format!("Bloody Orchid Critical Bleed (5616) never applied skill 3054 within {bleed_hits} swings (seen_crits={seen_bleed_crits}, m_died={m_died})"));
        }

        f.logout_graceful(Duration::from_secs(2));
        t.logout_graceful(Duration::from_secs(2));
        m.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "weapon SA live ok: Focus({crit_base}->{crit_focus}), Health({}->{exp_hp}), MagicPower(mAtk {}->{}, mp {mp_cost_200}->{mp_cost_7707}), QuickRecovery({base_cycle_ms}->{qr_cycle_ms}ms), CheapShot(2&7 vs {ctrl_mp_drops:?}), Miser(2&3 vs {ctrl_ss_drops:?}), CritDrain(5604 {drain_excesses:?} vs 164 {ctrl_excesses:?}, regen={regen_per_s:.1}/s), CritBleed(5616->3054, crits={seen_bleed_crits})",
            ui_el_base.max_hp, m_base_ui.m_atk, m_nirv_ui.m_atk
        ))
    })();
    h.shutdown();
    res.map_err(|e| fail_ev("weapon_sa_stat_and_economy failed", e))
}

/// Decodes `Attack (0x05)` into `(src_id, primary_target, primary_dmg, primary_flags, additional_hits)`.
fn decode_attack_full(body: &[u8]) -> Option<(i32, i32, i32, u8, Vec<(i32, i32, u8)>)> {
    if body.first() != Some(&0x05) || body.len() < 28 {
        return None;
    }
    let read_i32 = |off: usize| -> i32 {
        i32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]])
    };
    let src_id = read_i32(1);
    let dst_id = read_i32(5);
    let dmg = read_i32(9);
    let flags = body[13];
    // x, y, z at 14..26; count (i16 LE) at 26..28
    let count_i16 = i16::from_le_bytes([body[26], body[27]]);
    if count_i16 < 0 {
        return None;
    }
    let count = usize::try_from(count_i16).ok()?;
    let mut extras = Vec::with_capacity(count);
    let mut pos = 28;
    for _ in 0..count {
        if pos + 9 > body.len() {
            return None;
        }
        let tid = read_i32(pos);
        let tdmg = read_i32(pos + 4);
        let tflags = body[pos + 8];
        extras.push((tid, tdmg, tflags));
        pos += 9;
    }
    Some((src_id, dst_id, dmg, flags, extras))
}

/// Decodes attacker origin `(x, y, z)` from bytes `14..26` of `Attack (0x05)`.
fn decode_attack_origin(body: &[u8]) -> Option<(i32, i32, i32)> {
    if body.first() != Some(&0x05) || body.len() < 26 {
        return None;
    }
    let read_i32 = |off: usize| -> i32 {
        i32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]])
    };
    Some((read_i32(14), read_i32(18), read_i32(22)))
}

fn fetch_skill_level_map(
    client: &mut C4WireClient,
    timeout: Duration,
) -> Result<std::collections::HashMap<i32, i32>, String> {
    let seq = client.next_seq();
    client.send_raw(&[0x3f])?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x58))
        .map_err(|e| format!("RequestSkillList wait 0x58: {e}"))?;
    let sl = decode_skills_list(&pkt.body).map_err(|e| format!("decode SkillsList: {e}"))?;
    Ok(sl.skills.into_iter().map(|s| (s.id, s.level)).collect())
}

fn decode_ex_enchant_skill_list(body: &[u8]) -> Option<Vec<(i32, i32, i32, i64)>> {
    if body.len() < 7 || body[0] != 0xfe || u16::from_le_bytes([body[1], body[2]]) != 0x17 {
        return None;
    }
    let count_i32 = i32::from_le_bytes([body[3], body[4], body[5], body[6]]);
    let count = usize::try_from(count_i32).ok()?;
    if count > (body.len() - 7) / 16 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    let mut pos = 7;
    for _ in 0..count {
        if pos + 16 > body.len() {
            return None;
        }
        let sid = i32::from_le_bytes([body[pos], body[pos + 1], body[pos + 2], body[pos + 3]]);
        let lv = i32::from_le_bytes([body[pos + 4], body[pos + 5], body[pos + 6], body[pos + 7]]);
        let sp = i32::from_le_bytes([body[pos + 8], body[pos + 9], body[pos + 10], body[pos + 11]]);
        let exp = i64::from(i32::from_le_bytes([
            body[pos + 12],
            body[pos + 13],
            body[pos + 14],
            body[pos + 15],
        ]));
        out.push((sid, lv, sp, exp));
        pos += 16;
    }
    Some(out)
}

fn decode_ex_enchant_skill_info(
    body: &[u8],
) -> Option<(i32, i32, i32, i64, i32, Vec<(i32, i32, i32, i32)>)> {
    if body.len() < 27 || body[0] != 0xfe || u16::from_le_bytes([body[1], body[2]]) != 0x18 {
        return None;
    }
    let read_d = |off: usize| -> i32 {
        i32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]])
    };
    let sid = read_d(3);
    let lv = read_d(7);
    let sp = read_d(11);
    let exp = i64::from(read_d(15));
    let rate = read_d(19);
    let count = usize::try_from(read_d(23)).ok()?;
    if count > (body.len() - 27) / 16 {
        return None;
    }
    let mut reqs = Vec::with_capacity(count);
    let mut pos = 27;
    for _ in 0..count {
        if pos + 16 > body.len() {
            return None;
        }
        reqs.push((read_d(pos), read_d(pos + 4), read_d(pos + 8), read_d(pos + 12)));
        pos += 16;
    }
    Some((sid, lv, sp, exp, rate, reqs))
}

fn send_ex_enchant_req(client: &mut C4WireClient, sub: i16, skill_id: i32, skill_level: i32) -> Result<(), String> {
    let mut w = l2_c4_protocol::wire::PacketWriter::new(0xd0);
    w.write_h(sub).write_d(skill_id).write_d(skill_level);
    client.send_packet(w)
}

fn send_admin_give_sp(client: &mut C4WireClient, char_name: &str, amount: i32, timeout: Duration) -> Result<(), String> {
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-sp {char_name} {amount}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("admin-give-sp wait UserInfo: {e}"))?;
    Ok(())
}

/// Live unseeded TCP E2E oracle for `d2.weapon_archetype_mechanics`.
/// Zero SQLite access. Verifies all 5 C4 weapon archetypes with positive and
/// negative controls: Bow range/arrow/MP/reuse, Polearm 120-deg multi-target
/// cone vs behind exclusion & Sword control, Dual 2-hit split vs 1-hit Sword,
/// Dagger high crit/atkSpd, and DualFist 2-hit split with high accuracy & low crit.
fn check_weapon_archetype_mechanics(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut h, port, _db) = spawn_custom_combat_harness(config, "l2-oracle-archetype-", "")
        .map_err(fail_msg)?;
    let res: Result<String, String> = (|| {
        let mut f = login_or_create_char(port, ACCOUNT_1, CHAR_1, 0, timeout)?.0;
        let mut t1 = login_or_create_char(port, ACCOUNT_2, CHAR_2, 0, timeout)?.0;
        let mut t2 = login_or_create_char(port, ACCOUNT_3, CHAR_3, 0, timeout)?.0;
        let mut t3 = login_or_create_char(port, "headless_4", "HeadlessChar4", 0, timeout)?.0;
        let mut t4 = login_or_create_char(port, "headless_5", "HeadlessChar5", 0, timeout)?.0;
        let fid = f.actor_id().ok_or("missing fighter id")?;
        let t1_id = t1.actor_id().ok_or("missing t1 id")?;
        let t2_id = t2.actor_id().ok_or("missing t2 id")?;
        let t3_id = t3.actor_id().ok_or("missing t3 id")?;
        let t4_id = t4.actor_id().ok_or("missing t4 id")?;

        for c in [&mut f, &mut t1, &mut t2, &mut t3, &mut t4] {
            admin_set_level(c, 52, timeout)?;
            admin_change_class(c, 1, timeout)?;
            admin_change_class(c, 2, timeout)?;
        }
        admin_give_adena(&mut f, CHAR_1, 100_000_000, timeout)?;
        admin_teleport_and_appear(&mut f, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        // t1 directly east (+45, 0), t2 northeast (+35, +35, 45 deg inside 120-deg cone, flagged),
        // t3 directly west (-45, 0, 180 deg behind fighter, flagged),
        // t4 southeast (+35, -35, 45 deg inside 120-deg cone, unflagged innocent bystander).
        let pos_t1 = (OPEN_SPOT.0 + 45, OPEN_SPOT.1, OPEN_SPOT.2);
        let pos_t2 = (OPEN_SPOT.0 + 35, OPEN_SPOT.1 + 35, OPEN_SPOT.2);
        let pos_t3 = (OPEN_SPOT.0 - 45, OPEN_SPOT.1, OPEN_SPOT.2);
        let pos_t4 = (OPEN_SPOT.0 + 35, OPEN_SPOT.1 - 35, OPEN_SPOT.2);
        admin_teleport_and_appear(&mut t1, pos_t1.0, pos_t1.1, pos_t1.2, timeout)?;
        admin_teleport_and_appear(&mut t2, pos_t2.0, pos_t2.1, pos_t2.2, timeout)?;
        admin_teleport_and_appear(&mut t3, pos_t3.0, pos_t3.1, pos_t3.2, timeout)?;
        admin_teleport_and_appear(&mut t4, pos_t4.0, pos_t4.1, pos_t4.2, timeout)?;
        for c in [&mut f, &mut t1, &mut t2, &mut t3, &mut t4] {
            admin_full_buff(c, timeout)?;
        }
        t1.pump(Duration::from_millis(300));
        let t1_p_def = latest_user_info_for(&t1, t1_id, 0)
            .map(|u| u.p_def)
            .ok_or("missing t1 UserInfo p_def")?;
        // Flag t1, t2, and t3 in PvP by punching fighter once; leave t4 strictly unflagged.
        for (t, tid_cur, pos_cur) in [
            (&mut t1, t1_id, pos_t1),
            (&mut t2, t2_id, pos_t2),
            (&mut t3, t3_id, pos_t3),
        ] {
            select_target(t, fid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
            let flag_seq = t.next_seq();
            t.attack(fid, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, true)?;
            t.wait_packet(flag_seq, timeout, |p| {
                decode_attack_full(&p.body).is_some_and(|(s, d, _, _, _)| s == tid_cur && d == fid)
            })
            .map_err(|e| format!("flagging punch from {tid_cur} failed: {e}"))?;
            let _ = stop_auto_attack(t, pos_cur);
        }
        f.pump(Duration::from_millis(400));

        let sword_72 = buy_item_obj(&mut f, "weapon-c", 72, timeout)?; // Stormbringer (Sword)
        let pole_294 = buy_item_obj(&mut f, "weapon-d", 294, timeout)?; // War Pick (Polearm)
        let dual_2582 = buy_item_obj(&mut f, "weapon-c", 2582, timeout)?; // Katana*Katana (Dual)
        let dagger_225 = buy_item_obj(&mut f, "weapon-d", 225, timeout)?; // Mithril Dagger (Knife)
        let fist_262 = buy_item_obj(&mut f, "weapon-d", 262, timeout)?; // Scallop Jamadhr (DualFist)
        let bow_282 = buy_item_obj(&mut f, "weapon-c", 282, timeout)?; // Elemental Bow (Bow)
        let _ = admin_shop_buy(&mut f, "supply-arrows", 1342, 40, timeout)?;

        // 1. Polearm multi-target cone vs behind exclusion & unflagged bystander exclusion & Sword control.
        let _ = toggle_equip_and_read(&mut f, pole_294, timeout)?;
        select_target(&mut f, t1_id, pos_t1.0, pos_t1.1, pos_t1.2, timeout)?;
        let p_seq = f.next_seq();
        f.attack(t1_id, pos_t1.0, pos_t1.1, pos_t1.2, true)?;
        let pole_pkt = f
            .wait_packet(p_seq, timeout, |p| {
                decode_attack_full(&p.body).is_some_and(|(s, d, _, _, _)| s == fid && d == t1_id)
            })
            .map_err(|e| format!("polearm Attack wait: {e}"))?;
        let _ = stop_auto_attack(&mut f, OPEN_SPOT);
        let (_, _, _, _, pole_extras) =
            decode_attack_full(&pole_pkt.body).ok_or("decode polearm Attack")?;
        let pole_extra_ids: Vec<i32> = pole_extras.iter().map(|e| e.0).collect();
        if !pole_extra_ids.contains(&t2_id) {
            return Err(format!("Polearm War Pick failed to cleave flagged t2 ({t2_id}) inside 120-deg cone: extras={pole_extra_ids:?}"));
        }
        if pole_extra_ids.contains(&t3_id) {
            return Err(format!("Polearm War Pick erroneously hit flagged t3 ({t3_id}) behind attacker: extras={pole_extra_ids:?}"));
        }
        if pole_extra_ids.contains(&t4_id) {
            return Err(format!("Polearm War Pick erroneously cleaved unflagged bystander t4 ({t4_id}) inside cone: extras={pole_extra_ids:?}"));
        }

        // Sword negative control at identical coordinates.
        f.pump(Duration::from_millis(2000));
        let (sw_ui, _, _, _sw_acc, sw_crit) = toggle_equip_and_read(&mut f, sword_72, timeout)?;
        let s_seq = f.next_seq();
        f.attack(t1_id, pos_t1.0, pos_t1.1, pos_t1.2, true)?;
        let sw_pkt = f
            .wait_packet(s_seq, timeout, |p| {
                decode_attack_full(&p.body).is_some_and(|(s, d, _, _, _)| s == fid && d == t1_id)
            })
            .map_err(|e| format!("sword Attack wait: {e}"))?;
        let _ = stop_auto_attack(&mut f, OPEN_SPOT);
        let (_, _, _sw_dmg, _, sw_extras) =
            decode_attack_full(&sw_pkt.body).ok_or("decode sword Attack")?;
        if !sw_extras.is_empty() {
            return Err(format!("Sword negative control must emit 0 additional hits, got {sw_extras:?}"));
        }

        // Helper verifying both hits of a Dual / DualFist swing are present on t1 and split 50/50.
        let measure_dual_split = |f: &mut C4WireClient,
                                  label: &str,
                                  p_atk: i32|
         -> Result<(i32, i32, f64), String> {
            let full_expected = 70.0 * f64::from(p_atk.max(1)) / f64::from(t1_p_def.max(1));
            let lo = 0.35 * full_expected;
            let hi = 0.70 * full_expected;
            let mut cursor = f.next_seq();
            f.attack(t1_id, pos_t1.0, pos_t1.1, pos_t1.2, true)?;
            let mut found = None;
            let mut last_seen = String::new();
            for _ in 0..16 {
                let pkt = f
                    .wait_packet(cursor, timeout, |p| {
                        decode_attack_full(&p.body)
                            .is_some_and(|(s, d, _, _, _)| s == fid && d == t1_id)
                    })
                    .map_err(|e| format!("{label} Attack wait: {e}"))?;
                cursor = f.next_seq();
                let (_, _, d1, f1, extras) =
                    decode_attack_full(&pkt.body).ok_or("decode dual Attack")?;
                if extras.len() != 1 || extras[0].0 != t1_id {
                    let _ = stop_auto_attack(f, OPEN_SPOT);
                    return Err(format!(
                        "{label} must send exactly 1 extra hit on t1 ({t1_id}), got {extras:?}"
                    ));
                }
                let (_, d2, f2) = extras[0];
                last_seen = format!("d1={d1}(f=0x{f1:02x}) d2={d2}(f=0x{f2:02x})");
                if (f1 & 0xe0) == 0 && (f2 & 0xe0) == 0 && d1 > 0 && d2 > 0 {
                    found = Some((d1, d2));
                    break;
                }
            }
            let _ = stop_auto_attack(f, OPEN_SPOT);
            let Some((d1, d2)) = found else {
                return Err(format!("{label} never yielded a clean non-crit/non-miss/non-shield pair in 16 swings (last: {last_seen})"));
            };
            if !(f64::from(d1) >= lo && f64::from(d1) <= hi)
                || !(f64::from(d2) >= lo && f64::from(d2) <= hi)
            {
                return Err(format!(
                    "{label} hits ({d1}, {d2}) outside 50% split band [{lo:.1}, {hi:.1}] (full_expected={full_expected:.1}, p_atk={p_atk}, t1_p_def={t1_p_def})"
                ));
            }
            Ok((d1, d2, full_expected))
        };

        // 2. Dual 2-hit split (2582 Katana*Katana -> 2 hits each ~0.5x full expected).
        f.pump(Duration::from_millis(2000));
        let (dual_ui, _, _, _, _) = toggle_equip_and_read(&mut f, dual_2582, timeout)?;
        let (dual_d1, dual_d2, dual_full) =
            measure_dual_split(&mut f, "Dual Katana*Katana", dual_ui.p_atk)?;

        // 3. Dagger high crit & atkSpd (225 Mithril Dagger vs 72 Stormbringer).
        f.pump(Duration::from_millis(2000));
        let (dag_ui, _, _, dag_acc, dag_crit) = toggle_equip_and_read(&mut f, dagger_225, timeout)?;
        if dag_crit < sw_crit + 35 || dag_ui.atk_spd <= sw_ui.atk_spd {
            return Err(format!("Dagger archetype stats mismatch: crit {dag_crit} vs sword {sw_crit}, atkSpd {} vs {}", dag_ui.atk_spd, sw_ui.atk_spd));
        }
        let k_seq = f.next_seq();
        f.attack(t1_id, pos_t1.0, pos_t1.1, pos_t1.2, true)?;
        let dag_pkt = f
            .wait_packet(k_seq, timeout, |p| {
                decode_attack_full(&p.body).is_some_and(|(s, d, _, _, _)| s == fid && d == t1_id)
            })
            .map_err(|e| format!("dagger Attack wait: {e}"))?;
        let _ = stop_auto_attack(&mut f, OPEN_SPOT);
        let (_, _, _, _, dag_extras) =
            decode_attack_full(&dag_pkt.body).ok_or("decode dagger Attack")?;
        if !dag_extras.is_empty() {
            return Err(format!("Dagger must emit 0 additional hits, got {dag_extras:?}"));
        }

        // 4. DualFist 2-hit split (~0.5x each) + higher accuracy + lower crit than Dagger.
        f.pump(Duration::from_millis(2000));
        let (fist_ui, _, _, fist_acc, fist_crit) = toggle_equip_and_read(&mut f, fist_262, timeout)?;
        if fist_acc <= dag_acc || fist_crit >= dag_crit {
            return Err(format!("DualFist stats mismatch vs Dagger: acc {fist_acc} vs {dag_acc}, crit {fist_crit} vs {dag_crit}"));
        }
        let (fist_d1, fist_d2, fist_full) =
            measure_dual_split(&mut f, "DualFist Scallop Jamadhr", fist_ui.p_atk)?;

        // 5. Bow range (fires immediately at 320 units without MoveToLocation), arrow & MP spend, slow reuse.
        f.pump(Duration::from_millis(2000));
        // Use flat open ground east of t1 (x=10045..10365, nswe=15 in 20_22.l2j; west crosses a cliff at x=9714..9970).
        let bow_pos = (OPEN_SPOT.0 + 365, OPEN_SPOT.1, OPEN_SPOT.2);
        admin_teleport_and_appear(&mut f, bow_pos.0, bow_pos.1, bow_pos.2, timeout)?;
        let _ = toggle_equip_and_read(&mut f, sword_72, timeout)?;
        let sw_far_seq = f.next_seq();
        f.attack(t1_id, pos_t1.0, pos_t1.1, pos_t1.2, true)?;
        let sw_moved = f.wait_packet(sw_far_seq, Duration::from_secs(2), |p| {
            (p.opcode == Some(0x60)
                && p.body.len() >= 9
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == fid
                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == t1_id)
                || (p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == fid)
        });
        let _ = stop_auto_attack(&mut f, bow_pos);
        if sw_moved.is_err() {
            return Err("Sword at 320 units failed to emit MoveToPawn/MoveToLocation approach (negative control)".to_string());
        }
        admin_teleport_and_appear(&mut f, bow_pos.0, bow_pos.1, bow_pos.2, timeout)?;
        let _ = toggle_equip_and_read(&mut f, bow_282, timeout)?;
        let _ = refill_mp_fixture(&mut f, fid, timeout)?;
        let f_max_mp = latest_user_info_for(&f, fid, 0)
            .map(|u| u32::try_from(u.max_mp.max(0)).unwrap_or(0))
            .ok_or("missing fighter max_mp")?;
        let is_fighter_move = |p: &crate::wire_client::LoggedPacket| -> bool {
            (p.opcode == Some(0x60)
                && p.body.len() >= 9
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == fid
                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == t1_id)
                || (p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == fid)
        };
        let check_bow_origin = |pkt: &crate::wire_client::LoggedPacket, label: &str| -> Result<(), String> {
            let (ax, ay, _) = decode_attack_origin(&pkt.body)
                .ok_or_else(|| format!("{label}: missing Attack(0x05) origin"))?;
            let dist_from_target = f64::hypot(f64::from(pos_t1.0 - ax), f64::from(pos_t1.1 - ay));
            if (ax - bow_pos.0).abs() > 10 || (ay - bow_pos.1).abs() > 10 || dist_from_target < 300.0 {
                return Err(format!(
                    "{label}: Attack originated at ({ax}, {ay}), expected near {bow_pos:?} (dist_to_t1={dist_from_target:.1}u < 300u)"
                ));
            }
            Ok(())
        };
        let bow_seq = f.next_seq();
        f.attack(t1_id, pos_t1.0, pos_t1.1, pos_t1.2, true)?;
        let bow_t0 = Instant::now();
        let bow_atk1 = f
            .wait_packet(bow_seq, timeout, |p| {
                decode_attack_full(&p.body).is_some_and(|(s, d, _, _, _)| s == fid && d == t1_id)
            })
            .map_err(|e| format!("bow Attack at 320 units wait: {e}"))?;
        if f.packets_from(bow_seq).any(|p| p.seq < bow_atk1.seq && is_fighter_move(p)) {
            return Err("Bow at 320 units erroneously emitted MoveToPawn/MoveToLocation before Attack(0x05)".to_string());
        }
        check_bow_origin(&bow_atk1, "bow 1st Attack")?;
        let bow_mp_after = latest_actor_mp(&f, fid, bow_seq).unwrap_or(f_max_mp);
        let bow_mp_drop = f_max_mp.saturating_sub(bow_mp_after);
        let bow_next_seq = f.next_seq();
        let bow_atk2 = f
            .wait_packet(bow_next_seq, Duration::from_secs(6), |p| {
                decode_attack_full(&p.body).is_some_and(|(s, d, _, _, _)| s == fid && d == t1_id)
            })
            .map_err(|e| format!("bow 2nd Attack wait: {e}"))?;
        if f.packets_from(bow_seq).any(|p| p.seq < bow_atk2.seq && is_fighter_move(p)) {
            return Err("Bow at 320 units erroneously emitted MoveToPawn/MoveToLocation before 2nd Attack(0x05)".to_string());
        }
        check_bow_origin(&bow_atk2, "bow 2nd Attack")?;
        let bow_cycle_ms = u64::try_from(bow_t0.elapsed().as_millis()).unwrap_or(0);
        let _ = stop_auto_attack(&mut f, bow_pos);
        if bow_mp_drop != 7 {
            return Err(format!("Bow 282 expected 7 MP deduction per shot, got {bow_mp_drop}"));
        }
        if bow_cycle_ms < 1200 {
            return Err(format!("Bow cycle unexpectedly fast ({bow_cycle_ms}ms < 1200ms)"));
        }
        let arrows_left = latest_item_amount_in_log(&f, 1342, bow_seq).unwrap_or(40);
        if arrows_left >= 40 {
            return Err(format!("Bow shots failed to consume arrows (remaining={arrows_left})"));
        }

        for c in [f, t1, t2, t3, t4] {
            let mut c = c;
            c.logout_graceful(Duration::from_secs(2));
        }
        Ok(format!(
            "archetypes ok: Polearm(extras={pole_extra_ids:?}, skipped behind+unflagged vs Sword=0), Dual({dual_d1}+{dual_d2}/full={dual_full:.1}), Dagger(crit {sw_crit}->{dag_crit}, atkSpd {}->{}), DualFist({fist_d1}+{fist_d2}/full={fist_full:.1}, acc {dag_acc}->{fist_acc}, crit {dag_crit}->{fist_crit}), Bow(320u ranged, mp={bow_mp_drop}, arrows={arrows_left}, cycle={bow_cycle_ms}ms)",
            sw_ui.atk_spd, dag_ui.atk_spd
        ))
    })();
    h.shutdown();
    res.map_err(|e| fail_ev("weapon_archetype_mechanics failed", e))
}

/// Live unseeded TCP E2E oracle for `d2.skill_enchanting` (`0xd0:0x06`/`0x07`).
/// Zero SQLite writes (uses read-only DB inspection only for exact 64-bit EXP/SP
/// confirmation). Verifies gating (<76 / non-3rd-class / 0 SP / 0 book / jump /
/// route switch), `ExEnchantSkillList (0xfe:0x17)`, `ExEnchantSkillInfo (0xfe:0x18)`,
/// SP/EXP/Book of Giants deduction, `+1` Power & Cost route scaling (live MP drop),
/// relog persistence, and failure reset back to base max level (`1441`).
fn check_skill_enchanting(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut h, port, db_path) = spawn_custom_combat_harness(config, "l2-oracle-skench-", "")
        .map_err(fail_msg)?;
    let res: Result<String, String> = (|| {
        let mut m = login_or_create_char(port, ACCOUNT_1, CHAR_1, HUMAN_MYSTIC_CLASS_ID, timeout)?.0;
        let mut t = login_or_create_char(port, ACCOUNT_2, CHAR_2, 0, timeout)?.0;
        let mid = m.actor_id().ok_or("missing mystic id")?;
        let tid = t.actor_id().ok_or("missing target id")?;

        // Read exact 64-bit SP/EXP/level + skill level (read-only SQLite).
        let read_char_and_skill = |db: &Path, cid: i32, sid: i32| -> Result<(i64, i64, i32, i32), String> {
            let conn = super::open_db_readonly(db)?;
            conn.query_row(
                "SELECT c.sp, c.exp, c.level, s.level FROM characters c JOIN skills s ON s.characterId = c.id WHERE c.id = ?1 AND s.selfId = ?2",
                rusqlite::params![i64::from(cid), i64::from(sid)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|e| format!("readonly query sp/exp/level/skill({sid}) for id={cid}: {e}"))
        };

        const BITZ_ID: i32 = 7026;
        const BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
        let open_bitz_dialog = |c: &mut C4WireClient| -> Result<(), String> {
            let (_oid, html) = talk_to_npc_at(c, BITZ_ID, BITZ_SPOT, timeout)?;
            if !html.to_ascii_lowercase().contains("bypass -h enchant-skill-list") {
                return Err("Grand Master Bitz (7026) dialog missing enchant-skill-list link".to_string());
            }
            Ok(())
        };

        // 1. Negative control at Grand Master Bitz (7026): level < 76 / non-3rd-class must receive ActionFailed (no 0xfe:0x17).
        admin_set_level(&mut m, 40, timeout)?;
        admin_change_class(&mut m, 11, timeout)?;
        admin_change_class(&mut m, 12, timeout)?;
        open_bitz_dialog(&mut m)?;
        let low_seq = m.next_seq();
        m.bypass("enchant-skill-list")?;
        m.wait_packet(low_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("low-level enchant-skill-list must emit ActionFailed: {e}"))?;
        if m.packets_from(low_seq).any(|p| p.opcode == Some(0xfe) && decode_ex_enchant_skill_list(&p.body).is_some()) {
            return Err("low-level character erroneously received ExEnchantSkillList".to_string());
        }

        // Advance to level 76 3rd-class Archmage (94) with 0 SP & 0 Books.
        admin_set_level(&mut m, 76, timeout)?;
        admin_change_class(&mut m, 94, timeout)?;
        admin_set_level(&mut t, 76, timeout)?;
        admin_change_class(&mut t, 4, timeout)?;
        admin_change_class(&mut t, 5, timeout)?;
        admin_change_class(&mut t, 90, timeout)?;
        admin_give_adena(&mut t, CHAR_2, 50_000_000, timeout)?;
        for jid in [926, 864, 895] {
            let j_obj = buy_item_obj(&mut t, "armor-b", jid, timeout)?;
            let _ = toggle_equip_and_read(&mut t, j_obj, timeout)?;
        }
        admin_full_buff(&mut t, timeout)?;
        admin_give_adena(&mut m, CHAR_1, 50_000_000, timeout)?;
        open_bitz_dialog(&mut m)?;
        let no_sp_list_seq = m.next_seq();
        m.bypass("enchant-skill-list")?;
        m.wait_packet(no_sp_list_seq, timeout, |p| decode_ex_enchant_skill_list(&p.body).is_some())
            .map_err(|e| format!("wait ExEnchantSkillList at Bitz before 0 SP / 0 Book check: {e}"))?;
        let no_sp_seq = m.next_seq();
        send_ex_enchant_req(&mut m, 0x07, 1230, 101)?;
        m.wait_packet(no_sp_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("0 SP / 0 Book enchant must emit ActionFailed: {e}"))?;

        // Grant SP & books; Lv 76 at 0% EXP MUST still reject (EXP floor) even at Bitz 7026.
        send_admin_give_sp(&mut m, CHAR_1, 20_000_000, timeout)?;
        let _ = admin_shop_buy(&mut m, "enchant-skill-books", 6622, 6, timeout)?;
        let (_, exp_at_76, lv_at_76, base_1230) = read_char_and_skill(&db_path, mid, 1230)?;
        if lv_at_76 != 76 {
            return Err(format!("expected Lv 76 before floor check, got {lv_at_76}"));
        }
        open_bitz_dialog(&mut m)?;
        let fl_list_seq = m.next_seq();
        m.bypass("enchant-skill-list")?;
        m.wait_packet(fl_list_seq, timeout, |p| decode_ex_enchant_skill_list(&p.body).is_some())
            .map_err(|e| format!("wait ExEnchantSkillList at Bitz before floor check: {e}"))?;
        let floor_seq = m.next_seq();
        send_ex_enchant_req(&mut m, 0x07, 1230, 101)?;
        m.wait_packet(floor_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("Lv 76 0% EXP enchant must emit ActionFailed: {e}"))?;

        let base_skills = fetch_skill_level_map(&mut m, timeout)?;
        let base_1231 = *base_skills.get(&1231).ok_or("Archmage missing Aura Flare 1231")?;

        // Place characters adjacent in open field and measure BASE Prominence (1230 lv 28) at Lv 76.
        admin_teleport_and_appear(&mut m, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut t, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut m, tid, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        m.pump(Duration::from_millis(300));
        t.pump(Duration::from_millis(300));
        let m_base_matk = latest_user_info_for(&m, mid, 0)
            .map(|u| u.m_atk)
            .ok_or("missing mystic base m_atk")?;
        let t_mdef = latest_user_info_for(&t, tid, 0)
            .map(|u| u.m_def)
            .ok_or("missing target m_def")?;
        let measure_1230_damage =
            |m: &mut C4WireClient, expected_lv: i32, power: f64, label: &str| -> Result<i32, String> {
                let m_atk = latest_user_info_for(m, mid, 0)
                    .map(|u| u.m_atk)
                    .unwrap_or(m_base_matk);
                let expected_raw =
                    91.0 * f64::from(m_atk.max(1)).sqrt() * power / f64::from(t_mdef.max(1));
                let lo = 0.75 * expected_raw;
                let hi = 1.35 * expected_raw;
                let mut last_dmg = None;
                for attempt in 0..5 {
                    let seq = m.next_seq();
                    m.skill_use(1230, true, false)?;
                    let msu_pkt = m
                        .wait_packet(seq, Duration::from_secs(8), |p| {
                            p.opcode == Some(0x48)
                                && decode_magic_skill_use(&p.body)
                                    .is_ok_and(|msu| msu.actor_id == mid && msu.skill_id == 1230)
                        })
                        .map_err(|e| format!("{label} wait 1230 0x48 (attempt {attempt}): {e}"))?;
                    let msu = decode_magic_skill_use(&msu_pkt.body)
                        .map_err(|e| format!("{label} decode 0x48: {e}"))?;
                    if msu.skill_level != expected_lv {
                        return Err(format!(
                            "{label}: SkillStarted (0x48) emitted skill_level={}, expected {expected_lv}",
                            msu.skill_level
                        ));
                    }
                    let dmg_pkt = m
                        .wait_packet(seq, Duration::from_secs(8), |p| {
                            p.opcode == Some(0x64)
                                && decode_system_message(&p.body)
                                    .is_ok_and(|sm| sm.message_id == 35)
                        })
                        .map_err(|e| format!("{label} wait SysMsg 35 dmg: {e}"))?;
                    let sm = decode_system_message(&dmg_pkt.body)
                        .map_err(|e| format!("{label} decode SysMsg 35: {e}"))?;
                    let dmg = match sm.params.first() {
                        Some(SysMsgParam::Int { value, .. }) => *value,
                        other => return Err(format!("{label}: unexpected SysMsg 35 params {other:?}")),
                    };
                    last_dmg = Some(dmg);
                    if f64::from(dmg) >= lo && f64::from(dmg) <= hi {
                        return Ok(dmg);
                    }
                    m.pump(Duration::from_millis(6200));
                }
                Err(format!(
                    "{label}: no clean non-crit/non-resist hit in [{lo:.1}, {hi:.1}] over 5 casts (last={last_dmg:?}, expected_raw={expected_raw:.1})"
                ))
            };
        let dmg_base = measure_1230_damage(&mut m, base_1230, 108.0, "base 1230")?;
        m.pump(Duration::from_millis(6200));

        // Level up to 77 (0% EXP into Lv 77; 92% success on +1..+3).
        admin_set_level(&mut m, 77, timeout)?;
        let (sp0, exp0, lv_at_77, _) = read_char_and_skill(&db_path, mid, 1230)?;
        if lv_at_77 != 77 || exp0 <= exp_at_76 {
            return Err(format!("expected Lv 77 > Lv 76 exp: lv={lv_at_77}, exp76={exp_at_76}, exp77={exp0}"));
        }

        // Remote no-trainer negative control at OPEN_SPOT (zero active NPC dialog):
        // enchant-skill-list, 0xd0:0x06, and 0xd0:0x07 must all emit ActionFailed with zero mutation.
        let rem_list_seq = m.next_seq();
        m.bypass("enchant-skill-list")?;
        m.wait_packet(rem_list_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("remote enchant-skill-list must emit ActionFailed: {e}"))?;
        if m.packets_from(rem_list_seq).any(|p| p.opcode == Some(0xfe) && decode_ex_enchant_skill_list(&p.body).is_some()) {
            return Err("remote enchant-skill-list without trainer NPC returned ExEnchantSkillList".to_string());
        }
        let rem_info_seq = m.next_seq();
        send_ex_enchant_req(&mut m, 0x06, 1230, 101)?;
        m.wait_packet(rem_info_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("remote 0xd0:0x06 must emit ActionFailed: {e}"))?;
        let rem_req_seq = m.next_seq();
        send_ex_enchant_req(&mut m, 0x07, 1230, 101)?;
        m.wait_packet(rem_req_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("remote 0xd0:0x07 must emit ActionFailed: {e}"))?;
        let (sp_rem, exp_rem, lv_rem, sk_rem) = read_char_and_skill(&db_path, mid, 1230)?;
        if (sp_rem, exp_rem, lv_rem, sk_rem) != (sp0, exp0, 77, base_1230) {
            return Err(format!("remote enchant mutated state: ({sp_rem},{exp_rem},{lv_rem},{sk_rem})"));
        }

        // Open Grand Master Bitz (7026) dialog and skill-enchant list before requests so
        // active_skill_trainer is populated (dialog open clears it via clear_active_windows).
        open_bitz_dialog(&mut m)?;

        // 2. Open ExEnchantSkillList (0xfe:0x17) -> must list 1230 Power (101) & Cost (141) and exclude passives.
        let list_seq = m.next_seq();
        m.bypass("enchant-skill-list")?;
        let list_pkt = m
            .wait_packet(list_seq, timeout, |p| decode_ex_enchant_skill_list(&p.body).is_some())
            .map_err(|e| format!("wait ExEnchantSkillList 0xfe:0x17: {e}"))?;
        let list_entries = decode_ex_enchant_skill_list(&list_pkt.body).ok_or("decode ExEnchantSkillList")?;
        if !list_entries.iter().any(|&(id, lv, sp, exp)| id == 1230 && lv == 101 && sp == 550_000 && exp == 5_500_000)
            || !list_entries.iter().any(|&(id, lv, _, _)| id == 1230 && lv == 141)
        {
            return Err(format!("ExEnchantSkillList missing 1230 101/141 entries (sample={:?})", &list_entries[..list_entries.len().min(6)]));
        }
        for passive_id in [146, 164, 211, 216, 228, 234, 249] {
            if list_entries.iter().any(|&(id, _, _, _)| id == passive_id) {
                return Err(format!("ExEnchantSkillList erroneously included passive skill {passive_id}"));
            }
        }
        for toggle_id in [
            60, 221, 222, 226, 256, 196, 197, 288, 312, 1001, 1283, 296, 317, 318, 322, 1262,
            334, 335, 336, 337, 338, 339, 340,
        ] {
            if list_entries.iter().any(|&(id, _, _, _)| id == toggle_id) {
                return Err(format!("ExEnchantSkillList erroneously included toggle skill {toggle_id}"));
            }
        }

        // Invalid level jump (+2 from base max) must reject inside resolve_enchant_step.
        let jump_seq = m.next_seq();
        send_ex_enchant_req(&mut m, 0x07, 1230, 102)?;
        m.wait_packet(jump_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("level-jump 1230->102 must emit ActionFailed: {e}"))?;

        // 3. RequestExEnchantSkillInfo (0xd0:0x06) for 1230->101 at Lv 77 must require Secret Book 6622 & rate 92%.
        let info_seq = m.next_seq();
        send_ex_enchant_req(&mut m, 0x06, 1230, 101)?;
        let info_pkt = m
            .wait_packet(info_seq, timeout, |p| decode_ex_enchant_skill_info(&p.body).is_some())
            .map_err(|e| format!("wait ExEnchantSkillInfo 0xfe:0x18: {e}"))?;
        let (isid, ilv, isp, iexp, irate, ireqs) =
            decode_ex_enchant_skill_info(&info_pkt.body).ok_or("decode ExEnchantSkillInfo")?;
        if isid != 1230 || ilv != 101 || isp != 550_000 || iexp != 5_500_000 || irate != 92 || ireqs != vec![(4, 6622, 1, 0)] {
            return Err(format!("ExEnchantSkillInfo(1230,101) mismatch: ({isid},{ilv},{isp},{iexp},{irate},{ireqs:?})"));
        }

        // 4. Enchant 1230 -> 101 (Power +1) via 0xd0:0x07 from Lv 77 0% -> must atomically delevel to Lv 76.
        let mut saw_101 = false;
        let mut attempts_101 = 0i64;
        for _ in 0..8 {
            attempts_101 += 1;
            let eq = m.next_seq();
            send_ex_enchant_req(&mut m, 0x07, 1230, 101)?;
            let msg_pkt = m
                .wait_packet(eq, timeout, |p| {
                    p.opcode == Some(0x64)
                        && p.body.len() >= 5
                        && matches!(i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]), 1440 | 1441)
                })
                .map_err(|e| format!("wait SysMsg 1440/1441 for 1230->101: {e}"))?;
            let cap = i32::from_le_bytes([msg_pkt.body[1], msg_pkt.body[2], msg_pkt.body[3], msg_pkt.body[4]]);
            if cap == 1440 {
                saw_101 = true;
                break;
            }
        }
        if !saw_101 {
            return Err("1230->101 failed 8 times in a row at 92% rate".to_string());
        }
        let (sp1, exp1, db_char_lv1, db_lv1) = read_char_and_skill(&db_path, mid, 1230)?;
        if sp0 - sp1 != attempts_101 * 550_000 || exp0 - exp1 != attempts_101 * 5_500_000 || db_lv1 != 101 {
            return Err(format!("post-enchant delta mismatch: sp {sp0}->{sp1}, exp {exp0}->{exp1}, db_lv={db_lv1}, attempts={attempts_101}"));
        }
        if db_char_lv1 != 76 || exp1 < exp_at_76 || exp1 >= exp0 {
            return Err(format!("Lv 77 0% delevel invariant broken: db_char_lv={db_char_lv1}, exp1={exp1}, exp76={exp_at_76}, exp77={exp0}"));
        }
        let ui_after_101 = latest_user_info_for(&m, mid, 0)
            .ok_or("missing UserInfo after 1230->101")?;
        if ui_after_101.level != 76 {
            return Err(format!("UserInfo.level after delevel expected 76, got {}", ui_after_101.level));
        }
        let books_after = latest_item_amount_in_log(&m, 6622, 0).unwrap_or(6);
        if books_after != u32::try_from(6 - attempts_101).unwrap_or(0) {
            return Err(format!("Secret Book 6622 count mismatch: got {books_after}, expected {}", 6 - attempts_101));
        }

        // Continuation 1230->102 info requires NO book and reflects deleveled Lv 76 rate (80%, NOT 90%).
        let info2_seq = m.next_seq();
        send_ex_enchant_req(&mut m, 0x06, 1230, 102)?;
        let info2_pkt = m
            .wait_packet(info2_seq, timeout, |p| decode_ex_enchant_skill_info(&p.body).is_some())
            .map_err(|e| format!("wait ExEnchantSkillInfo(1230,102): {e}"))?;
        let (_, ilv2, _, _, irate2, ireqs2) =
            decode_ex_enchant_skill_info(&info2_pkt.body).ok_or("decode info2")?;
        if ilv2 != 102 || irate2 != 80 || !ireqs2.is_empty() {
            return Err(format!("continuation 1230->102 expected (lv=102, rate=80, reqs=[]), got lv={ilv2} rate={irate2} reqs={ireqs2:?}"));
        }
        let sw_seq = m.next_seq();
        send_ex_enchant_req(&mut m, 0x07, 1230, 142)?;
        m.wait_packet(sw_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("route switch 1230->142 must emit ActionFailed: {e}"))?;

        // 4b. Return to OPEN_SPOT and run live Power-route scaling check: 1230 lv 101 (+2% power) vs base 28 at identical Lv 76 m_atk.
        admin_teleport_and_appear(&mut m, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut m, tid, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        m.pump(Duration::from_millis(250));
        let m_101_matk = ui_after_101.m_atk;
        if m_101_matk != m_base_matk {
            return Err(format!("expected identical Lv 76 m_atk before/after Power enchant, got {m_base_matk} vs {m_101_matk}"));
        }
        let dmg_101 = measure_1230_damage(&mut m, 101, 108.0 * 1.02, "power 1230 lv101")?;
        let ratio = f64::from(dmg_101) / f64::from(dmg_base.max(1));
        if dmg_101 <= dmg_base || !(1.005..=1.05).contains(&ratio) {
            return Err(format!("Power-enchanted 1230 lv101 dmg {dmg_101} vs base {dmg_base} (ratio={ratio:.4}) outside expected +2% scaling band"));
        }

        // 5. Cost-route live scaling check (zero silent-regen false positives):
        // top MP to exact max_mp via GM fixture helper, then assert exact synchronous mpConsume1
        // deduction immediately after SkillStarted (0x48): 14 (base) vs 13 (Cost +1..+3: floor(14 * 0.98)).
        let measure_aura_flare_mp1 = |m: &mut C4WireClient, expected_lv: i32, label: &str| -> Result<u32, String> {
            let max_mp = latest_user_info_for(m, mid, 0)
                .map(|u| u32::try_from(u.max_mp.max(0)).unwrap_or(0))
                .ok_or("missing mystic max_mp")?;
            let last_cur = refill_mp_fixture(m, mid, timeout)?;
            if last_cur != max_mp {
                return Err(format!("{label}: failed to top MP to exact max_mp ({max_mp}) before cast (last={last_cur})"));
            }
            let mut seq = m.next_seq();
            let mut msu_pkt = None;
            let mut last_err = String::new();
            for retry in 0..8 {
                seq = m.next_seq();
                m.skill_use(1231, true, false)?;
                match m.wait_packet(seq, Duration::from_secs(2), |p| {
                    p.opcode == Some(0x48)
                        && decode_magic_skill_use(&p.body)
                            .is_ok_and(|msu| msu.actor_id == mid && msu.skill_id == 1231)
                }) {
                    Ok(pkt) => {
                        msu_pkt = Some(pkt);
                        break;
                    }
                    Err(e) => {
                        let seen: Vec<String> = m
                            .packets_from(seq)
                            .map(|p| {
                                if p.opcode == Some(0x64)
                                    && let Ok(sm) = decode_system_message(&p.body)
                                {
                                    format!("0x64(id={})", sm.message_id)
                                } else {
                                    format!("{:?}", p.opcode.map(|o| format!("0x{o:02x}")))
                                }
                            })
                            .collect();
                        last_err = format!("retry {retry}: {e}; seen={seen:?}");
                        m.pump(Duration::from_millis(800));
                    }
                }
            }
            let msu_pkt = msu_pkt.ok_or_else(|| format!("{label}: wait 1231 0x48 failed ({last_err})"))?;
            let msu = decode_magic_skill_use(&msu_pkt.body)
                .map_err(|e| format!("{label}: decode 1231 0x48: {e}"))?;
            if msu.skill_level != expected_lv {
                return Err(format!(
                    "{label}: SkillStarted (0x48) emitted skill_level={}, expected {expected_lv}",
                    msu.skill_level
                ));
            }
            // Read the StatusUpdate (0x0e) emitted synchronously right AFTER SkillStarted (0x48).
            let mut seen_48 = false;
            let mut mp1_after = None;
            for p in m.packets_from(seq) {
                if p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|msu| msu.actor_id == mid && msu.skill_id == 1231)
                {
                    seen_48 = true;
                    continue;
                }
                if seen_48
                    && p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == mid
                    && let Some(&(_, v)) = su.attrs.iter().find(|&&(a, _)| a == 11)
                {
                    mp1_after = Some(v);
                    break;
                }
            }
            let after_cur = match mp1_after {
                Some(v) => v,
                None => {
                    let su_pkt = m
                        .wait_packet(seq, Duration::from_secs(3), |p| {
                            p.opcode == Some(0x0e)
                                && decode_status_update(&p.body).is_ok_and(|su| {
                                    su.object_id == mid && su.attrs.iter().any(|&(a, _)| a == 11)
                                })
                        })
                        .map_err(|e| format!("{label}: wait 1231 mpConsume1 0x0e: {e}"))?;
                    decode_status_update(&su_pkt.body)
                        .ok()
                        .and_then(|su| su.attrs.iter().find(|&&(a, _)| a == 11).map(|&(_, v)| v))
                        .ok_or_else(|| format!("{label}: missing attr 11 in 0x0e"))?
                }
            };
            let _ = m.wait_packet(seq, Duration::from_secs(8), |p| p.opcode == Some(0x76));
            m.pump(Duration::from_millis(600));
            Ok(max_mp.saturating_sub(after_cur))
        };
        let flare_mp1_base = measure_aura_flare_mp1(&mut m, base_1231, "base 1231")?;
        if flare_mp1_base != 14 {
            return Err(format!("base Aura Flare 1231 expected exact mpConsume1=14, got {flare_mp1_base}"));
        }
        m.pump(Duration::from_millis(2600));
        open_bitz_dialog(&mut m)?;
        let c_list_seq = m.next_seq();
        m.bypass("enchant-skill-list")?;
        m.wait_packet(c_list_seq, timeout, |p| decode_ex_enchant_skill_list(&p.body).is_some())
            .map_err(|e| format!("wait ExEnchantSkillList for 1231 Cost: {e}"))?;
        let mut cur_1231 = base_1231;
        for _ in 0..8 {
            let target_lv = if cur_1231 == base_1231 { 141 } else { cur_1231 + 1 };
            let eq = m.next_seq();
            send_ex_enchant_req(&mut m, 0x07, 1231, target_lv)?;
            let msg_pkt = m
                .wait_packet(eq, timeout, |p| {
                    p.opcode == Some(0x64)
                        && p.body.len() >= 5
                        && matches!(i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]), 1440 | 1441)
                })
                .map_err(|e| format!("wait SysMsg for 1231->{target_lv}: {e}"))?;
            let cap = i32::from_le_bytes([msg_pkt.body[1], msg_pkt.body[2], msg_pkt.body[3], msg_pkt.body[4]]);
            cur_1231 = if cap == 1440 { target_lv } else { base_1231 };
            if cur_1231 >= 141 {
                break;
            }
        }
        if cur_1231 < 141 {
            return Err("1231->141 Cost enchant never succeeded".to_string());
        }
        admin_teleport_and_appear(&mut m, OPEN_SPOT.0, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        select_target(&mut m, tid, OPEN_SPOT.0 + 35, OPEN_SPOT.1, OPEN_SPOT.2, timeout)?;
        m.pump(Duration::from_millis(250));
        let flare_mp1_cost = measure_aura_flare_mp1(&mut m, cur_1231, "cost 1231")?;
        if flare_mp1_cost != 13 {
            return Err(format!("Cost-enchanted Aura Flare 1231 (lv {cur_1231}) expected exact mpConsume1=13 (floor(14*0.98)), got {flare_mp1_cost}"));
        }

        // 6. Relog persistence: logout & re-login, confirm SkillsList (0x58) retains 1230=101, 1231=cur_1231, and level=76.
        m.logout_graceful(Duration::from_secs(2));
        let mut m2 = login_or_create_char(port, ACCOUNT_1, CHAR_1, HUMAN_MYSTIC_CLASS_ID, timeout)?.0;
        let relog_skills = fetch_skill_level_map(&mut m2, timeout)?;
        if relog_skills.get(&1230) != Some(&101) || relog_skills.get(&1231) != Some(&cur_1231) {
            return Err(format!("enchanted skills lost on relog: 1230={:?} (exp 101), 1231={:?} (exp {cur_1231})", relog_skills.get(&1230), relog_skills.get(&1231)));
        }
        let (_, _, relog_char_lv, _) = read_char_and_skill(&db_path, mid, 1230)?;
        if relog_char_lv != 76 {
            return Err(format!("relog character level expected 76, got {relog_char_lv}"));
        }

        // 7. Failure reset verification: reset to Lv 77 for clean EXP buffer & 40% success / 60% fail at +7.
        admin_set_level(&mut m2, 77, timeout)?;
        let _ = admin_shop_buy(&mut m2, "enchant-skill-books", 6622, 15, timeout)?;
        open_bitz_dialog(&mut m2)?;
        let f_list_seq = m2.next_seq();
        m2.bypass("enchant-skill-list")?;
        m2.wait_packet(f_list_seq, timeout, |p| decode_ex_enchant_skill_list(&p.body).is_some())
            .map_err(|e| format!("wait ExEnchantSkillList for fail-reset loop: {e}"))?;
        let mut cur_1230 = 101;
        let mut saw_fail_reset = false;
        for _ in 0..35 {
            let next_lv = if cur_1230 == base_1230 { 101 } else { cur_1230 + 1 };
            let eq = m2.next_seq();
            send_ex_enchant_req(&mut m2, 0x07, 1230, next_lv)?;
            let msg_pkt = m2
                .wait_packet(eq, timeout, |p| {
                    p.opcode == Some(0x64)
                        && p.body.len() >= 5
                        && matches!(i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]), 1440 | 1441)
                })
                .map_err(|e| format!("wait SysMsg in fail-reset loop (cur={cur_1230}->{next_lv}): {e}"))?;
            let cap = i32::from_le_bytes([msg_pkt.body[1], msg_pkt.body[2], msg_pkt.body[3], msg_pkt.body[4]]);
            if cap == 1441 {
                let after = fetch_skill_level_map(&mut m2, timeout)?;
                if after.get(&1230) != Some(&base_1230) {
                    return Err(format!("fail SysMsg 1441 did not reset 1230 to base {base_1230}: got {:?}", after.get(&1230)));
                }
                saw_fail_reset = true;
                break;
            }
            cur_1230 = next_lv;
        }
        if !saw_fail_reset {
            return Err("never observed a skill enchant failure reset (1441) within 35 attempts".to_string());
        }

        // 7b. Out-of-range trainer guard: walk >250u away from Bitz (two open legs along y=242804,
        // hypot(400,160)=430u, nswe=15 in 17_25.l2j) keeping dialog/trainer state open.
        let (oor_sp0, oor_exp0, oor_lv0, oor_sk0) = read_char_and_skill(&db_path, mid, 1230)?;
        let oor_spd = latest_user_info_for(&m2, mid, 0)
            .map(|ui| (f64::from(ui.run_spd) * ui.move_speed_mul).max(60.0))
            .unwrap_or(115.0);
        let oor_p1 = (BITZ_SPOT.0, BITZ_SPOT.1 - 160, BITZ_SPOT.2);
        let oor_p2 = (BITZ_SPOT.0 + 400, BITZ_SPOT.1 - 160, BITZ_SPOT.2);
        let w1_seq = m2.next_seq();
        m2.walk(oor_p1.0, oor_p1.1, oor_p1.2, BITZ_SPOT.0, BITZ_SPOT.1, BITZ_SPOT.2)?;
        let _ = m2.wait_packet(w1_seq, timeout, |p| p.opcode == Some(0x01));
        m2.pump(Duration::from_secs_f64((160.0 / oor_spd) + 0.6));
        let w2_seq = m2.next_seq();
        m2.walk(oor_p2.0, oor_p2.1, oor_p2.2, oor_p1.0, oor_p1.1, oor_p1.2)?;
        let _ = m2.wait_packet(w2_seq, timeout, |p| p.opcode == Some(0x01));
        m2.pump(Duration::from_secs_f64((400.0 / oor_spd) + 1.2));
        let oor_info_seq = m2.next_seq();
        send_ex_enchant_req(&mut m2, 0x06, 1230, 101)?;
        m2.wait_packet(oor_info_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("out-of-range 0xd0:0x06 must emit ActionFailed: {e}"))?;
        let oor_req_seq = m2.next_seq();
        send_ex_enchant_req(&mut m2, 0x07, 1230, 101)?;
        m2.wait_packet(oor_req_seq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("out-of-range 0xd0:0x07 must emit ActionFailed: {e}"))?;
        let (oor_sp1, oor_exp1, oor_lv1, oor_sk1) = read_char_and_skill(&db_path, mid, 1230)?;
        if (oor_sp1, oor_exp1, oor_lv1, oor_sk1) != (oor_sp0, oor_exp0, oor_lv0, oor_sk0) {
            return Err(format!("out-of-range enchant mutated state: ({oor_sp0},{oor_exp0},{oor_lv0},{oor_sk0}) -> ({oor_sp1},{oor_exp1},{oor_lv1},{oor_sk1})"));
        }

        // 8. Live toggle exclusion on Phoenix Knight `t` (class 0->4->5->90), who provably owns
        // max-base-level toggles by Lv 76 (Relax 226, Holy Blade 196, Holy Armor 197, Aegis Stance
        // 318, Shield Fortress 322, Fortitude 335). Provide full SP, Lv 77 EXP buffer, and Book 6622.
        admin_set_level(&mut t, 77, timeout)?;
        send_admin_give_sp(&mut t, CHAR_2, 5_000_000, timeout)?;
        let _ = admin_shop_buy(&mut t, "enchant-skill-books", 6622, 1, timeout)?;
        let t_skills = fetch_skill_level_map(&mut t, timeout)?;
        for (toggle_id, expected_max) in [(226, 1), (196, 1), (197, 2), (318, 1), (322, 6), (335, 1)] {
            let owned_lv = t_skills
                .get(&toggle_id)
                .copied()
                .ok_or_else(|| format!("Phoenix Knight t missing expected toggle skill {toggle_id}"))?;
            if owned_lv != expected_max {
                return Err(format!(
                    "Phoenix Knight t toggle {toggle_id} level {owned_lv}, expected max base {expected_max}"
                ));
            }
        }
        open_bitz_dialog(&mut t)?;
        let t_list_seq = t.next_seq();
        t.bypass("enchant-skill-list")?;
        let t_list_pkt = t
            .wait_packet(t_list_seq, timeout, |p| decode_ex_enchant_skill_list(&p.body).is_some())
            .map_err(|e| format!("wait t ExEnchantSkillList 0xfe:0x17: {e}"))?;
        let t_list = decode_ex_enchant_skill_list(&t_list_pkt.body)
            .ok_or("decode t ExEnchantSkillList")?;
        // Positive control: `t` MUST see active enchantable skill(s) at route 101.
        if !t_list.iter().any(|&(_, lv, _, _)| lv == 101) {
            return Err(format!(
                "Phoenix Knight t ExEnchantSkillList positive control empty (len={})",
                t_list.len()
            ));
        }
        for toggle_id in [
            60, 221, 222, 226, 256, 196, 197, 288, 312, 1001, 1283, 296, 317, 318, 322, 1262,
            334, 335, 336, 337, 338, 339, 340,
        ] {
            if t_list.iter().any(|&(id, _, _, _)| id == toggle_id) {
                return Err(format!(
                    "Phoenix Knight t ExEnchantSkillList erroneously included toggle skill {toggle_id}"
                ));
            }
        }
        let (t_sp0, t_exp0, t_lv0, _) = read_char_and_skill(&db_path, tid, 322)?;
        for toggle_id in [322, 335] {
            let info_tog_seq = t.next_seq();
            send_ex_enchant_req(&mut t, 0x06, toggle_id, 101)?;
            t.wait_packet(info_tog_seq, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| format!("toggle {toggle_id} 0xd0:0x06 must emit ActionFailed: {e}"))?;
            let req_tog_seq = t.next_seq();
            send_ex_enchant_req(&mut t, 0x07, toggle_id, 101)?;
            t.wait_packet(req_tog_seq, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| format!("toggle {toggle_id} 0xd0:0x07 must emit ActionFailed: {e}"))?;
            let (t_sp1, t_exp1, t_lv1, tog_lv1) = read_char_and_skill(&db_path, tid, toggle_id)?;
            let expected_tog_lv = if toggle_id == 322 { 6 } else { 1 };
            if t_sp1 != t_sp0 || t_exp1 != t_exp0 || t_lv1 != t_lv0 || tog_lv1 != expected_tog_lv {
                return Err(format!(
                    "rejected toggle {toggle_id} mutated state: ({t_sp0},{t_exp0},{t_lv0}) -> ({t_sp1},{t_exp1},{t_lv1}, sk={tog_lv1})"
                ));
            }
        }
        let t_books_after = latest_item_amount_in_log(&t, 6622, 0).unwrap_or(0);
        if t_books_after != 1 {
            return Err(format!(
                "Phoenix Knight t Book 6622 expected intact (1) after rejected toggle enchants, got {t_books_after}"
            ));
        }

        m2.logout_graceful(Duration::from_secs(2));
        t.logout_graceful(Duration::from_secs(2));
        Ok(format!(
            "skill enchanting ok: floor guard, passives & toggles (PK 322/335 rejected 0xd0:0x06/0x07, 0 spent) excluded, 1230 base={base_1230}({dmg_base})->101({dmg_101}, ratio={ratio:.3}, lv 77->76 rate 80%, relog ok), 1231 Cost mp1 {flare_mp1_base}->{flare_mp1_cost}, fail reset 1441->{base_1230}"
        ))
    })();
    h.shutdown();
    res.map_err(|e| fail_ev("skill_enchanting failed", e))
}
