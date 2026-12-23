//! Pure-safe Rust domain logic for `ClanRosterDemand` and `ClanCandidateCapabilities`.
//!
//! Zero external dependencies, zero `napi` dependencies, `#![forbid(unsafe_code)]`.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_key, js_max, js_min, rules};

pub const MAX_CLAN_ROSTER_FOR_PREPARE: usize = 40;
pub const MAX_PREPARE_PROSPECTS: usize = 64;
pub const MAX_RETAINED_PROSPECTS: usize = 9;
pub const RAID_DESIRED_MEMBERS: usize = 9;
pub const RAID_MAX_LEVEL_BELOW_BOSS: f64 = 5.0;
pub const RAID_MAX_LEVEL_ABOVE_BOSS: f64 = 8.0;
pub const CREATE_ITEM_SKILL_ID: f64 = 172.0;
pub const SPOIL_SKILL_ID: f64 = 254.0;
pub const SWEEP_SKILL_ID: f64 = 42.0;

// ---------------------------------------------------------------------------
// Pure-Rust FIPS 180-4 SHA-256
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const SHA256_H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0_u32; 64];
    for (i, chunk) in block.chunks_exact(4).enumerate() {
        w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

pub fn sha256_digest(data: &[u8]) -> [u8; 32] {
    let mut state = SHA256_H0;
    let mut chunks = data.chunks_exact(64);
    for block in &mut chunks {
        let mut buf = [0_u8; 64];
        buf.copy_from_slice(block);
        sha256_compress(&mut state, &buf);
    }
    let rem = chunks.remainder();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut tail = [0_u8; 128];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    let total_tail = if rem.len() + 1 + 8 <= 64 { 64 } else { 128 };
    tail[total_tail - 8..total_tail].copy_from_slice(&bit_len.to_be_bytes());
    let mut b0 = [0_u8; 64];
    b0.copy_from_slice(&tail[..64]);
    sha256_compress(&mut state, &b0);
    if total_tail == 128 {
        let mut b1 = [0_u8; 64];
        b1.copy_from_slice(&tail[64..128]);
        sha256_compress(&mut state, &b1);
    }
    let mut out = [0_u8; 32];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn sha256_hex_16(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = sha256_digest(data);
    let mut out = String::with_capacity(16);
    for &b in &digest[..8] {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[inline]
pub fn hash_json_str(serialized: &str) -> String {
    sha256_hex_16(serialized.as_bytes())
}

// ---------------------------------------------------------------------------
// JS JSON.stringify & Array.prototype.toString / Sort Helpers
// ---------------------------------------------------------------------------

fn push_json_f64(out: &mut String, v: f64) {
    if !v.is_finite() {
        out.push_str("null");
    } else if v == 0.0 {
        out.push('0');
    } else {
        out.push_str(&v.to_string());
    }
}

fn push_json_opt_f64(out: &mut String, v: Option<f64>) {
    match v {
        Some(n) => push_json_f64(out, n),
        None => out.push_str("null"),
    }
}

fn push_json_opt_bool(out: &mut String, v: Option<bool>) {
    match v {
        Some(true) => out.push_str("true"),
        Some(false) => out.push_str("false"),
        None => out.push_str("null"),
    }
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_json_opt_str(out: &mut String, s: Option<&str>) {
    match s {
        Some(val) => push_json_str(out, val),
        None => out.push_str("null"),
    }
}

fn push_json_f64_slice(out: &mut String, vals: &[f64]) {
    out.push('[');
    for (i, &v) in vals.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_f64(out, v);
    }
    out.push(']');
}

fn push_js_to_string_f64(out: &mut String, v: f64) {
    if v.is_nan() {
        out.push_str("NaN");
    } else if v == f64::INFINITY {
        out.push_str("Infinity");
    } else if v == f64::NEG_INFINITY {
        out.push_str("-Infinity");
    } else if v == 0.0 {
        out.push('0');
    } else {
        out.push_str(&v.to_string());
    }
}

fn push_js_to_string_opt_f64(out: &mut String, v: Option<f64>) {
    if let Some(n) = v {
        push_js_to_string_f64(out, n);
    }
}

#[inline]
fn js_utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

fn locale_char_bucket(ch: char) -> (u8, u32) {
    if ch.is_ascii_digit() {
        (1, ch as u32)
    } else if ch.is_ascii_alphabetic() {
        let lower = ch.to_ascii_lowercase() as u32;
        (2, lower)
    } else if ch.is_alphabetic() {
        (2, ch.to_lowercase().next().unwrap_or(ch) as u32)
    } else {
        let weight = match ch {
            '_' => 1,
            '-' => 2,
            ':' => 3,
            _ => 10 + (ch as u32),
        };
        (0, weight)
    }
}

fn js_locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.chars();
    let mut ib = b.chars();
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => break,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ca), Some(cb)) => {
                let pa = locale_char_bucket(ca);
                let pb = locale_char_bucket(cb);
                if pa != pb {
                    return pa.cmp(&pb);
                }
            }
        }
    }
    // Secondary case comparison (lowercase before uppercase in en-US localeCompare)
    let mut ia2 = a.chars();
    let mut ib2 = b.chars();
    loop {
        match (ia2.next(), ib2.next()) {
            (None, None) => return js_utf16_cmp(a, b),
            (Some(ca), Some(cb)) => {
                if ca != cb {
                    let la = ca.is_lowercase();
                    let lb = cb.is_lowercase();
                    if la != lb {
                        return if la {
                            std::cmp::Ordering::Less
                        } else {
                            std::cmp::Ordering::Greater
                        };
                    }
                    return (ca as u32).cmp(&(cb as u32));
                }
            }
            _ => return js_utf16_cmp(a, b),
        }
    }
}

// ---------------------------------------------------------------------------
// Member & Clan Fingerprints
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ObjectiveSummary {
    pub reason: Option<String>,
    pub source_kind: Option<String>,
    pub raid_boss: Option<bool>,
    pub controlled_by: Option<String>,
    pub clan_id: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct EquippedInstance {
    pub slot: Option<f64>,
    pub enchant: f64,
}

#[derive(Debug, Clone)]
pub struct EquippedInventoryItem {
    pub self_id: Option<f64>,
    pub slot: Option<f64>,
    pub enchant: f64,
    pub equipped_count: f64,
    pub equipped_slots: Vec<f64>,
    pub instances: Vec<EquippedInstance>,
}

#[derive(Debug, Clone)]
pub struct CombatSkillEntry {
    pub self_id: Option<f64>,
    pub level: Option<f64>,
    pub passive: bool,
    pub power: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct MemberFingerprintInput {
    pub id: f64,
    pub class_id: f64,
    pub level: f64,
    pub clan_id: f64,
    pub phase: Option<String>,
    pub party_id: Option<String>,
    pub activity: Option<String>,
    pub spot_id: Option<String>,
    pub recruitment_reserved: bool,
    pub player_party_takeover: bool,
    pub clan_hunt_backoffs_json: String,
    pub objective: Option<ObjectiveSummary>,
    pub equipped_items: Vec<EquippedInventoryItem>,
    pub combat_class_id: Option<f64>,
    pub combat_base_json: String,
    pub combat_henna_json: String,
    pub combat_equipment_json: String,
    pub hennas_json: String,
    pub effects_json: String,
    pub skill_source: Option<String>,
    pub skills: Vec<CombatSkillEntry>,
    pub simulation_revision: f64,
}

fn equipped_item_sort_key(item: &EquippedInventoryItem) -> String {
    let mut s = String::new();
    push_js_to_string_opt_f64(&mut s, item.self_id);
    s.push(',');
    push_js_to_string_opt_f64(&mut s, item.slot);
    s.push(',');
    push_js_to_string_f64(&mut s, item.enchant);
    s.push(',');
    push_js_to_string_f64(&mut s, item.equipped_count);
    s.push(',');
    for (i, &slot) in item.equipped_slots.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        push_js_to_string_f64(&mut s, slot);
    }
    s.push(',');
    for (i, inst) in item.instances.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        push_js_to_string_opt_f64(&mut s, inst.slot);
        s.push(',');
        push_js_to_string_f64(&mut s, inst.enchant);
    }
    s
}

fn combat_skill_sort_key(skill: &CombatSkillEntry) -> String {
    let mut s = String::new();
    push_js_to_string_opt_f64(&mut s, skill.self_id);
    s.push(',');
    push_js_to_string_opt_f64(&mut s, skill.level);
    s.push(',');
    s.push_str(if skill.passive { "true" } else { "false" });
    s.push(',');
    push_js_to_string_opt_f64(&mut s, skill.power);
    s
}

pub fn member_fingerprint(member: &MemberFingerprintInput) -> String {
    let mut buf = String::with_capacity(512);
    buf.push('[');
    push_json_f64(&mut buf, member.id);
    buf.push(',');
    push_json_f64(&mut buf, member.class_id);
    buf.push(',');
    push_json_f64(&mut buf, member.level);
    buf.push(',');
    push_json_f64(&mut buf, member.clan_id);
    buf.push(',');
    push_json_opt_str(&mut buf, member.phase.as_deref());
    buf.push(',');
    push_json_opt_str(&mut buf, member.party_id.as_deref());
    buf.push(',');
    push_json_opt_str(&mut buf, member.activity.as_deref());
    buf.push(',');
    push_json_opt_str(&mut buf, member.spot_id.as_deref());
    buf.push(',');
    buf.push_str(if member.recruitment_reserved {
        "true"
    } else {
        "false"
    });
    buf.push(',');
    buf.push_str(if member.player_party_takeover {
        "true"
    } else {
        "false"
    });
    buf.push(',');
    buf.push_str(if member.clan_hunt_backoffs_json.is_empty() {
        "[]"
    } else {
        &member.clan_hunt_backoffs_json
    });
    buf.push(',');
    match &member.objective {
        Some(obj) => {
            buf.push('[');
            push_json_opt_str(&mut buf, obj.reason.as_deref());
            buf.push(',');
            push_json_opt_str(&mut buf, obj.source_kind.as_deref());
            buf.push(',');
            push_json_opt_bool(&mut buf, obj.raid_boss);
            buf.push(',');
            push_json_opt_str(&mut buf, obj.controlled_by.as_deref());
            buf.push(',');
            push_json_opt_f64(&mut buf, obj.clan_id);
            buf.push(']');
        }
        None => buf.push_str("null"),
    }
    buf.push(',');

    // Equipped inventory items sorted by JS Array.prototype.toString() order
    let mut items_with_keys: Vec<(String, &EquippedInventoryItem)> = member
        .equipped_items
        .iter()
        .map(|item| (equipped_item_sort_key(item), item))
        .collect();
    items_with_keys.sort_by(|a, b| js_utf16_cmp(&a.0, &b.0));

    buf.push('[');
    for (idx, (_, item)) in items_with_keys.iter().enumerate() {
        if idx > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_opt_f64(&mut buf, item.self_id);
        buf.push(',');
        push_json_opt_f64(&mut buf, item.slot);
        buf.push(',');
        push_json_f64(&mut buf, item.enchant);
        buf.push(',');
        push_json_f64(&mut buf, item.equipped_count);
        buf.push(',');
        push_json_f64_slice(&mut buf, &item.equipped_slots);
        buf.push(',');
        buf.push('[');
        for (j, inst) in item.instances.iter().enumerate() {
            if j > 0 {
                buf.push(',');
            }
            buf.push('[');
            push_json_opt_f64(&mut buf, inst.slot);
            buf.push(',');
            push_json_f64(&mut buf, inst.enchant);
            buf.push(']');
        }
        buf.push(']');
        buf.push(']');
    }
    buf.push(']');
    buf.push(',');

    push_json_opt_f64(&mut buf, member.combat_class_id);
    buf.push(',');
    buf.push_str(if member.combat_base_json.is_empty() {
        "null"
    } else {
        &member.combat_base_json
    });
    buf.push(',');
    buf.push_str(if member.combat_henna_json.is_empty() {
        "null"
    } else {
        &member.combat_henna_json
    });
    buf.push(',');
    buf.push_str(if member.combat_equipment_json.is_empty() {
        "null"
    } else {
        &member.combat_equipment_json
    });
    buf.push(',');
    buf.push_str(if member.hennas_json.is_empty() {
        "[]"
    } else {
        &member.hennas_json
    });
    buf.push(',');
    buf.push_str(if member.effects_json.is_empty() {
        "[]"
    } else {
        &member.effects_json
    });
    buf.push(',');

    let skip_skills = matches!(
        member.skill_source.as_deref(),
        Some("tree") | Some("unresolved")
    );
    if skip_skills {
        buf.push_str("[]");
    } else {
        let mut skills_with_keys: Vec<(String, &CombatSkillEntry)> = member
            .skills
            .iter()
            .map(|skill| (combat_skill_sort_key(skill), skill))
            .collect();
        skills_with_keys.sort_by(|a, b| js_utf16_cmp(&a.0, &b.0));

        buf.push('[');
        for (idx, (_, skill)) in skills_with_keys.iter().enumerate() {
            if idx > 0 {
                buf.push(',');
            }
            buf.push('[');
            push_json_opt_f64(&mut buf, skill.self_id);
            buf.push(',');
            push_json_opt_f64(&mut buf, skill.level);
            buf.push(',');
            buf.push_str(if skill.passive { "true" } else { "false" });
            buf.push(',');
            push_json_opt_f64(&mut buf, skill.power);
            buf.push(']');
        }
        buf.push(']');
    }
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

#[derive(Debug, Clone)]
pub struct ProofRow {
    pub member_id: f64,
    pub revision: f64,
    pub class_id: f64,
    pub level: f64,
    pub fingerprint: String,
}

pub fn proof_row(member: &MemberFingerprintInput) -> ProofRow {
    ProofRow {
        member_id: member.id,
        revision: member.simulation_revision,
        class_id: member.class_id,
        level: member.level,
        fingerprint: member_fingerprint(member),
    }
}

#[derive(Debug, Clone)]
pub struct ClanFingerprintInput {
    pub id: f64,
    pub level: f64,
    pub mode: Option<String>,
    pub physical_member_count: f64,
    pub members: Vec<MemberFingerprintInput>,
}

pub fn own_fingerprint(clan: &ClanFingerprintInput) -> String {
    let mut pairs: Vec<(f64, String)> = clan
        .members
        .iter()
        .map(|m| (m.id, member_fingerprint(m)))
        .collect();
    pairs.sort_by(|a, b| f64_cmp_asc(a.0, b.0));

    let mut buf = String::with_capacity(256);
    buf.push('[');
    push_json_f64(&mut buf, clan.id);
    buf.push(',');
    push_json_f64(&mut buf, clan.level);
    buf.push(',');
    push_json_opt_str(&mut buf, clan.mode.as_deref());
    buf.push(',');
    push_json_f64(&mut buf, clan.physical_member_count);
    buf.push(',');
    buf.push('[');
    for (i, (mid, fp)) in pairs.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_f64(&mut buf, *mid);
        buf.push(',');
        push_json_str(&mut buf, fp);
        buf.push(']');
    }
    buf.push(']');
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

pub fn own_join_fingerprint(clan: &ClanFingerprintInput) -> String {
    let mut pairs: Vec<(f64, String)> = clan
        .members
        .iter()
        .map(|m| {
            let mut normalized = m.clone();
            let same_clan_objective = m
                .objective
                .as_ref()
                .and_then(|o| o.clan_id)
                .map(|cid| cid == clan.id)
                .unwrap_or(false);
            if same_clan_objective {
                normalized.party_id = None;
            }
            normalized.activity = match m.activity.as_deref() {
                Some("dead") => Some("dead".to_string()),
                Some("respawning") => Some("respawning".to_string()),
                _ => None,
            };
            normalized.objective = None;
            (normalized.id, member_fingerprint(&normalized))
        })
        .collect();
    pairs.sort_by(|a, b| f64_cmp_asc(a.0, b.0));

    let mut buf = String::with_capacity(256);
    buf.push('[');
    push_json_f64(&mut buf, clan.id);
    buf.push(',');
    push_json_f64(&mut buf, clan.level);
    buf.push(',');
    push_json_f64(&mut buf, clan.physical_member_count);
    buf.push(',');
    buf.push('[');
    for (i, (mid, fp)) in pairs.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_f64(&mut buf, *mid);
        buf.push(',');
        push_json_str(&mut buf, fp);
        buf.push(']');
    }
    buf.push(']');
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

// ---------------------------------------------------------------------------
// Section, Source, Goal, Scan Fingerprints
// ---------------------------------------------------------------------------

pub fn owner_section(
    requested: Option<&str>,
    has_goal: bool,
    goal_type: Option<&str>,
    goal_status: Option<&str>,
) -> &'static str {
    if requested == Some("productionGoal") {
        return "productionGoal";
    }
    if has_goal && goal_type != Some("equipment") && goal_status != Some("completed") {
        "productionGoal"
    } else {
        "goal"
    }
}

#[derive(Debug, Clone)]
pub struct SourceSpotInput {
    pub id: Option<String>,
    pub avg_level: Option<f64>,
    pub raid_boss_template_id: Option<f64>,
    pub raid_instance_id: Option<String>,
    pub raid_authority_revision: f64,
    pub raid_world_available: bool,
}

pub fn source_fingerprint(spot: &SourceSpotInput) -> String {
    let mut buf = String::with_capacity(128);
    buf.push('[');
    push_json_opt_str(&mut buf, spot.id.as_deref());
    buf.push(',');
    push_json_opt_f64(&mut buf, spot.avg_level);
    buf.push(',');
    push_json_opt_f64(&mut buf, spot.raid_boss_template_id);
    buf.push(',');
    push_json_opt_str(&mut buf, spot.raid_instance_id.as_deref());
    buf.push(',');
    push_json_f64(&mut buf, spot.raid_authority_revision);
    buf.push(',');
    buf.push_str(if spot.raid_world_available {
        "true"
    } else {
        "false"
    });
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

#[derive(Debug, Clone)]
pub struct GoalFingerprintInput {
    pub goal_key: Option<String>,
    pub goal_type: Option<String>,
    pub status: Option<String>,
    pub controlled_by: Option<String>,
    pub target_json: String,
    pub plan_kind: Option<String>,
    pub plan_source_id: Option<String>,
    pub economic_requirements_json: String,
    pub assigned_member_ids: Vec<f64>,
}

pub fn goal_fingerprint(goal: Option<&GoalFingerprintInput>) -> String {
    let Some(g) = goal else {
        return sha256_hex_16(b"null");
    };
    let mut buf = String::with_capacity(256);
    buf.push('[');
    push_json_opt_str(&mut buf, g.goal_key.as_deref());
    buf.push(',');
    push_json_opt_str(&mut buf, g.goal_type.as_deref());
    buf.push(',');
    push_json_opt_str(&mut buf, g.status.as_deref());
    buf.push(',');
    push_json_opt_str(&mut buf, g.controlled_by.as_deref());
    buf.push(',');
    buf.push_str(if g.target_json.is_empty() {
        "null"
    } else {
        &g.target_json
    });
    buf.push(',');
    push_json_opt_str(&mut buf, g.plan_kind.as_deref());
    buf.push(',');
    buf.push_str(if g.plan_source_id.as_deref().unwrap_or("").is_empty() {
        "null"
    } else {
        g.plan_source_id.as_deref().unwrap_or("null")
    });
    buf.push(',');
    buf.push_str(if g.economic_requirements_json.is_empty() {
        "null"
    } else {
        &g.economic_requirements_json
    });
    buf.push(',');
    push_json_f64_slice(&mut buf, &g.assigned_member_ids);
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

#[derive(Debug, Clone)]
pub struct ScanSpotInput {
    pub id: Option<String>,
    pub avg_level: Option<f64>,
    pub raid_boss_template_id: Option<f64>,
}

pub fn scan_sources_ordered(spots: &[ScanSpotInput]) -> String {
    let mut buf = String::with_capacity(128);
    buf.push('[');
    for (i, spot) in spots.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_opt_str(&mut buf, spot.id.as_deref());
        buf.push(',');
        push_json_opt_f64(&mut buf, spot.avg_level);
        buf.push(',');
        push_json_opt_f64(&mut buf, spot.raid_boss_template_id);
        buf.push(']');
    }
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

pub fn scan_sources(spots: &[ScanSpotInput]) -> String {
    let mut sorted: Vec<&ScanSpotInput> = spots.iter().collect();
    sorted.sort_by(|a, b| {
        js_locale_cmp(
            a.id.as_deref().unwrap_or("undefined"),
            b.id.as_deref().unwrap_or("undefined"),
        )
    });
    let owned: Vec<ScanSpotInput> = sorted.into_iter().cloned().collect();
    scan_sources_ordered(&owned)
}

#[derive(Debug, Clone)]
pub struct ScanClanMemberInput {
    pub id: f64,
    pub class_id: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn scan_key_for_sources(
    clan_id: f64,
    clan_level: f64,
    mode: Option<&str>,
    physical_member_count: f64,
    members: &[ScanClanMemberInput],
    section: Option<&str>,
    prev_target_member_id: Option<f64>,
    prev_target_item_id: Option<f64>,
    sources: Option<&str>,
) -> String {
    let mut sorted_members: Vec<(f64, f64)> = members.iter().map(|m| (m.id, m.class_id)).collect();
    sorted_members.sort_by(|a, b| f64_cmp_asc(a.0, b.0));

    let mut buf = String::with_capacity(256);
    buf.push('[');
    push_json_f64(&mut buf, clan_id);
    buf.push(',');
    push_json_f64(&mut buf, clan_level);
    buf.push(',');
    push_json_opt_str(&mut buf, mode);
    buf.push(',');
    push_json_f64(&mut buf, physical_member_count);
    buf.push(',');
    buf.push('[');
    for (i, (mid, cid)) in sorted_members.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_f64(&mut buf, *mid);
        buf.push(',');
        push_json_f64(&mut buf, *cid);
        buf.push(']');
    }
    buf.push(']');
    buf.push(',');
    push_json_opt_str(&mut buf, section);
    buf.push(',');
    push_json_opt_f64(&mut buf, prev_target_member_id);
    buf.push(',');
    push_json_opt_f64(&mut buf, prev_target_item_id);
    buf.push(',');
    push_json_opt_str(&mut buf, sources);
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

// ---------------------------------------------------------------------------
// Needed Kinds
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct NeededKindsInput {
    pub has_healing: bool,
    pub has_main_buffers: bool,
    pub has_tanks: bool,
    pub has_damage_fallback: bool,
    pub reason: Option<String>,
}

pub fn needed_kinds(input: &NeededKindsInput) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    if input.has_healing {
        kinds.push("healer");
        kinds.push("healingBuffer");
    }
    if input.has_main_buffers {
        kinds.push("mainBuffer");
    }
    let reason = input.reason.as_deref().unwrap_or("");
    if input.has_tanks || reason == "raid_tank_power_low" {
        kinds.push("tank");
    }
    if matches!(
        reason,
        "raid_tank_survival" | "raid_tank_body" | "raid_tank_shield"
    ) {
        kinds.push("tank");
    }
    if matches!(reason, "raid_healing_mana" | "raid_preparation_mana") {
        kinds.push("healer");
        kinds.push("healingBuffer");
    }
    if kinds.is_empty() && input.has_damage_fallback {
        kinds.push("damage");
    }
    kinds
}

// ---------------------------------------------------------------------------
// Economic Requirements, Requests, Sources, Teams, Retained Prospects
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CraftRecipeCandidate {
    pub recipe_id: f64,
    pub is_dwarven: bool,
}

#[derive(Debug, Clone)]
pub struct EconomicRequirement {
    pub kind: String,
    pub recipe_id: Option<f64>,
    pub item_id: Option<f64>,
    pub npc_id: Option<f64>,
    pub spot_id: Option<String>,
    pub spot_level: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
pub fn build_economic_requirements(
    strategy: Option<&str>,
    craft_candidates: &[CraftRecipeCandidate],
    allowed_recipe_ids: &[f64],
    next_kind: Option<&str>,
    spoil_capable: bool,
    next_item_id: f64,
    next_npc_id: f64,
    next_spot_id: String,
    next_spot_level: f64,
) -> Vec<EconomicRequirement> {
    let mut reqs = Vec::new();
    if strategy == Some("craft") {
        for cand in craft_candidates {
            if cand.is_dwarven && !allowed_recipe_ids.contains(&cand.recipe_id) {
                reqs.push(EconomicRequirement {
                    kind: "craft".to_string(),
                    recipe_id: Some(cand.recipe_id),
                    item_id: None,
                    npc_id: None,
                    spot_id: None,
                    spot_level: None,
                });
            }
        }
    }
    if next_kind == Some("spoil") && !spoil_capable {
        reqs.push(EconomicRequirement {
            kind: "spoil".to_string(),
            recipe_id: None,
            item_id: Some(next_item_id),
            npc_id: Some(next_npc_id),
            spot_id: Some(next_spot_id),
            spot_level: Some(next_spot_level),
        });
    }
    reqs
}

pub fn economic_request_bounds(
    kind: &str,
    craft_start_levels: &[f64],
    npc_level: f64,
    operation_max_target_level_gap: f64,
    requirement_json: &str,
) -> (f64, f64, String) {
    let min_level = if kind == "craft" {
        let mut min_l = 100.0;
        for &l in craft_start_levels {
            min_l = js_min(min_l, l);
        }
        min_l
    } else {
        js_max(1.0, npc_level - operation_max_target_level_gap)
    };
    (min_level, 100.0, hash_json_str(requirement_json))
}

#[derive(Debug, Clone)]
pub struct SpoilRequirementFilterRow {
    pub kind: String,
    pub npc_id: f64,
    pub item_id: f64,
    pub spot_id: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn owned_spoil_candidate_indices(
    member_eligible: bool,
    has_plan: bool,
    plan_next_npc_id: f64,
    plan_next_item_id: f64,
    plan_next_spot_id: Option<&str>,
    requirements: &[SpoilRequirementFilterRow],
) -> Vec<u32> {
    if !member_eligible {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (idx, row) in requirements.iter().enumerate() {
        if row.kind != "spoil" {
            continue;
        }
        if has_plan {
            let spot_matches = row.spot_id.is_some()
                && plan_next_spot_id == row.spot_id.as_deref();
            if !(plan_next_npc_id == row.npc_id
                && plan_next_item_id == row.item_id
                && spot_matches)
            {
                continue;
            }
        }
        if let Ok(u) = u32::try_from(idx) {
            out.push(u);
        }
    }
    out
}

pub fn select_crafter_index(
    eligible_ids: &[f64],
    known_pairs: &[(f64, f64)],
    recipe_id: f64,
) -> Option<(u32, bool)> {
    if eligible_ids.is_empty() {
        return None;
    }
    let recipe_key = f64_key(recipe_id);
    let known_ids: HashSet<u64> = known_pairs
        .iter()
        .filter(|(_, rid)| f64_key(*rid) == recipe_key)
        .map(|(cid, _)| f64_key(*cid))
        .collect();
    for (idx, &cid) in eligible_ids.iter().enumerate() {
        if known_ids.contains(&f64_key(cid)) {
            return u32::try_from(idx).ok().map(|i| (i, true));
        }
    }
    Some((0, known_ids.contains(&f64_key(eligible_ids[0]))))
}

pub fn economic_knowledge_hash(entries: &[(f64, f64, bool)]) -> String {
    let mut buf = String::with_capacity(64);
    buf.push('[');
    for (i, &(provider, recipe, known)) in entries.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_f64(&mut buf, provider);
        buf.push(',');
        push_json_f64(&mut buf, recipe);
        buf.push(',');
        buf.push_str(if known { "true" } else { "false" });
        buf.push(']');
    }
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

#[derive(Debug, Clone)]
pub struct SpoilFingerprintRow {
    pub spot_id: Option<String>,
    pub spot_level: Option<f64>,
    pub npc_id: Option<f64>,
    pub npc_level: Option<f64>,
    pub item_id: Option<f64>,
    pub spoils_json: String,
}

pub fn economic_fingerprint(recipes_json: &[String], spoil_rows: &[SpoilFingerprintRow]) -> String {
    let mut buf = String::with_capacity(256);
    buf.push('[');
    buf.push('[');
    for (i, r) in recipes_json.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push_str(if r.is_empty() { "null" } else { r });
    }
    buf.push(']');
    buf.push(',');
    buf.push('[');
    for (i, row) in spoil_rows.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_opt_str(&mut buf, row.spot_id.as_deref());
        buf.push(',');
        push_json_opt_f64(&mut buf, row.spot_level);
        buf.push(',');
        push_json_opt_f64(&mut buf, row.npc_id);
        buf.push(',');
        push_json_opt_f64(&mut buf, row.npc_level);
        buf.push(',');
        push_json_opt_f64(&mut buf, row.item_id);
        buf.push(',');
        buf.push_str(if row.spoils_json.is_empty() {
            "null"
        } else {
            &row.spoils_json
        });
        buf.push(']');
    }
    buf.push(']');
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

#[derive(Debug, Clone)]
pub struct EconomicSourceRowCheck {
    pub kind: String,
    pub recipe_exists: bool,
    pub spot_level: f64,
    pub current_spot_avg_level: f64,
    pub reward_selected_at_spot: bool,
    pub drop_yield_chance: f64,
}

pub fn is_economic_source_current(
    expected_fingerprint: Option<&str>,
    computed_fingerprint: &str,
    checks: &[EconomicSourceRowCheck],
) -> bool {
    if expected_fingerprint != Some(computed_fingerprint) {
        return false;
    }
    checks.iter().all(|c| {
        if c.kind == "craft" {
            c.recipe_exists
        } else {
            (!c.spot_level.is_finite() || c.current_spot_avg_level == c.spot_level)
                && c.reward_selected_at_spot
                && c.drop_yield_chance > 0.0
        }
    })
}

#[derive(Debug, Clone)]
pub struct OwnAvailabilityInput {
    pub phase: Option<String>,
    pub recruitment_reserved: bool,
    pub trade_meeting: bool,
    pub player_party_takeover: bool,
    pub party_id: Option<String>,
    pub objective_clan_id: Option<f64>,
}

pub fn own_available_indices(clan_id: f64, members: &[OwnAvailabilityInput]) -> Vec<u32> {
    let mut out = Vec::new();
    for (idx, m) in members.iter().enumerate() {
        let party_ok = match &m.party_id {
            None => true,
            Some(pid) if pid.is_empty() => true,
            Some(_) => m.objective_clan_id == Some(clan_id),
        };
        if m.phase.as_deref() == Some("cold")
            && !m.recruitment_reserved
            && !m.trade_meeting
            && !m.player_party_takeover
            && party_ok
        {
            if let Ok(u) = u32::try_from(idx) {
                out.push(u);
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct EconomicTeamResult {
    pub prospective_ids: Vec<f64>,
    pub retained_prospects: Vec<f64>,
    pub row_indices: Vec<usize>, // indices into combined [raid_rows..., prospect_rows...]
    pub own_fingerprint: String,
    pub own_join_fingerprint: String,
    pub needed_kinds: Vec<String>,
    pub deficit_count: u32,
}

#[allow(clippy::too_many_arguments)]
pub fn build_economic_team(
    clan: &ClanFingerprintInput,
    own_ids: &[f64],
    provider_ids: &[f64],
    has_spoil_req: bool,
    own_has_spoil_capable: bool,
    first_capable_spoil_prospect_id: Option<f64>,
    raid_prospective_ids: &[f64],
    raid_row_ids: &[f64],
    prospect_ids: &[f64],
    prospect_any_req_capable: &[bool],
    raid_needed_kinds: &[String],
    selected_req_kinds: &[String],
) -> Option<EconomicTeamResult> {
    let own_set: HashSet<u64> = own_ids.iter().map(|&id| f64_key(id)).collect();
    let mut prospective: Vec<f64> = provider_ids
        .iter()
        .copied()
        .filter(|id| !own_set.contains(&f64_key(*id)))
        .collect();

    if has_spoil_req && !own_has_spoil_capable {
        let cand = first_capable_spoil_prospect_id?;
        prospective.push(cand);
    }

    let mut needed = Vec::new();
    let mut needed_seen = HashSet::new();
    for &id in raid_prospective_ids.iter().chain(prospective.iter()) {
        let k = f64_key(id);
        if needed_seen.insert(k) {
            needed.push(id);
        }
    }

    let limit = rules::member_limit(clan.level) as f64;
    let free_slots = limit - clan.physical_member_count;
    if needed.is_empty()
        || needed.len() > MAX_RETAINED_PROSPECTS
        || (needed.len() as f64) > free_slots
    {
        return None;
    }

    // Combined rows: [raid_rows (not in own)..., prospect_rows (in needed)...]
    // Deduplicated by row_id preserving first-seen key order and keeping last value (JS Map).
    let mut ordered_indices: Vec<usize> = Vec::new();
    let mut key_to_idx: HashMap<u64, usize> = HashMap::new();
    let total_raid = raid_row_ids.len();
    for (i, &rid) in raid_row_ids.iter().enumerate() {
        let k = f64_key(rid);
        if own_set.contains(&k) {
            continue;
        }
        if let Some(&pos) = key_to_idx.get(&k) {
            ordered_indices[pos] = i;
        } else {
            key_to_idx.insert(k, ordered_indices.len());
            ordered_indices.push(i);
        }
    }
    for (j, &pid) in prospect_ids.iter().enumerate() {
        let k = f64_key(pid);
        if !needed_seen.contains(&k) {
            continue;
        }
        let combined_idx = total_raid + j;
        if let Some(&pos) = key_to_idx.get(&k) {
            ordered_indices[pos] = combined_idx;
        } else {
            key_to_idx.insert(k, ordered_indices.len());
            ordered_indices.push(combined_idx);
        }
    }
    let row_indices = ordered_indices;

    let mut retained = Vec::new();
    let mut retained_seen = HashSet::new();
    for &id in &needed {
        if retained_seen.insert(f64_key(id)) {
            retained.push(id);
        }
    }
    for (i, &pid) in prospect_ids.iter().enumerate() {
        if *prospect_any_req_capable.get(i).unwrap_or(&false) && retained_seen.insert(f64_key(pid)) {
            retained.push(pid);
        }
    }
    retained.truncate(MAX_RETAINED_PROSPECTS);

    let mut kinds = Vec::new();
    let mut kind_seen = HashSet::new();
    for k in raid_needed_kinds.iter().chain(selected_req_kinds.iter()) {
        if kind_seen.insert(k.as_str()) {
            kinds.push(k.clone());
        }
    }

    let deficit_count = u32::try_from(needed.len()).unwrap_or(u32::MAX);
    Some(EconomicTeamResult {
        prospective_ids: needed,
        retained_prospects: retained,
        row_indices,
        own_fingerprint: own_fingerprint(clan),
        own_join_fingerprint: own_join_fingerprint(clan),
        needed_kinds: kinds,
        deficit_count,
    })
}

pub fn retained_economic_prospects(
    prospect_ids: &[f64],
    capable_flat: &[bool],
    req_count: usize,
    raid_ids: &[f64],
) -> Vec<f64> {
    let mut retained: Vec<f64> = Vec::new();
    let mut seen: HashSet<u64> = HashSet::new();
    for &rid in raid_ids {
        if seen.insert(f64_key(rid)) {
            retained.push(rid);
        }
    }
    let n_prospects = prospect_ids.len();
    let effective_reqs = if n_prospects == 0 {
        0
    } else {
        req_count.min(capable_flat.len() / n_prospects)
    };
    for r in 0..effective_reqs {
        let base = r.saturating_mul(n_prospects);
        let row_slice = capable_flat.get(base..base + n_prospects).unwrap_or(&[]);
        let already_covered = retained.iter().any(|&id| {
            let k = f64_key(id);
            prospect_ids
                .iter()
                .enumerate()
                .any(|(p, &pid)| f64_key(pid) == k && *row_slice.get(p).unwrap_or(&false))
        });
        if already_covered {
            continue;
        }
        if retained.len() < MAX_RETAINED_PROSPECTS {
            if let Some((p_idx, _)) = row_slice.iter().enumerate().find(|&(_, &ok)| ok) {
                let pid = prospect_ids[p_idx];
                if seen.insert(f64_key(pid)) {
                    retained.push(pid);
                }
            }
        }
    }
    retained.truncate(MAX_RETAINED_PROSPECTS);
    retained
}

// ---------------------------------------------------------------------------
// Prepare, BuildDemand, FullRoster, ActiveDemand, IntakeContext
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct PrepareMemberMeta {
    pub id: f64,
    pub recruitment_reserved: bool,
    pub trade_meeting: bool,
    pub player_party_takeover: bool,
}

#[derive(Debug, Clone)]
pub struct PrepareProspectMeta {
    pub id: f64,
    pub clan_id: f64,
    pub capable: bool,
}

#[derive(Debug, Clone)]
pub struct PrepareSpotMeta {
    pub raid_boss: bool,
    pub raid_world_available: bool,
}

#[derive(Debug, Clone)]
pub struct PreparePreflightResult {
    pub bail_early: bool,
    pub free_slots: u32,
    pub available_member_indices: Vec<u32>,
    pub pool_prospect_indices: Vec<u32>,
    pub eligible_spot_indices: Vec<u32>,
}

pub fn prepare_preflight(
    clan_level: f64,
    physical_member_count: f64,
    members: &[PrepareMemberMeta],
    prospects: &[PrepareProspectMeta],
    spots: &[PrepareSpotMeta],
) -> PreparePreflightResult {
    if members.len() > MAX_CLAN_ROSTER_FOR_PREPARE {
        return PreparePreflightResult {
            bail_early: true,
            free_slots: 0,
            available_member_indices: Vec::new(),
            pool_prospect_indices: Vec::new(),
            eligible_spot_indices: Vec::new(),
        };
    }
    let limit = rules::member_limit(clan_level) as f64;
    let free_f = js_max(0.0, limit - physical_member_count);
    let free_slots = if free_f.is_finite() && free_f >= 0.0 {
        free_f.min(u32::MAX as f64) as u32
    } else {
        0
    };

    let available_member_indices: Vec<u32> = members
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.recruitment_reserved && !m.trade_meeting && !m.player_party_takeover)
        .filter_map(|(i, _)| u32::try_from(i).ok())
        .collect();

    // prospects.slice(0, 64).filter(clanId == 0/NaN && capable), deduplicated by id (JS Map overwrites)
    let mut pool_order: Vec<u32> = Vec::new();
    let mut id_to_pos: HashMap<u64, usize> = HashMap::new();
    for (i, p) in prospects.iter().take(MAX_PREPARE_PROSPECTS).enumerate() {
        if (!p.clan_id.is_nan() && p.clan_id != 0.0) || !p.capable {
            continue;
        }
        let Ok(idx) = u32::try_from(i) else { continue };
        let k = f64_key(p.id);
        if let Some(&pos) = id_to_pos.get(&k) {
            pool_order[pos] = idx;
        } else {
            id_to_pos.insert(k, pool_order.len());
            pool_order.push(idx);
        }
    }

    let eligible_spot_indices: Vec<u32> = spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.raid_boss && s.raid_world_available)
        .filter_map(|(i, _)| u32::try_from(i).ok())
        .collect();

    PreparePreflightResult {
        bail_early: false,
        free_slots,
        available_member_indices,
        pool_prospect_indices: pool_order,
        eligible_spot_indices,
    }
}

pub fn prepare_select_prospect_indices(
    own_ids: &[f64],
    eligible_ids: &[f64],
    free_slots: u32,
) -> (Vec<u32>, bool) {
    let own_set: HashSet<u64> = own_ids.iter().map(|&id| f64_key(id)).collect();
    let mut selected = Vec::new();
    let mut any_non_own = false;
    let limit = free_slots as usize;
    for (i, &eid) in eligible_ids.iter().enumerate() {
        if !own_set.contains(&f64_key(eid)) {
            any_non_own = true;
            if selected.len() < limit {
                if let Ok(u) = u32::try_from(i) {
                    selected.push(u);
                }
            }
        }
    }
    (selected, any_non_own)
}

#[derive(Debug, Clone)]
pub struct PrepareRequestSpotInput {
    pub avg_level: f64,
    pub max_level: f64,
    pub needed_kinds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedRequest {
    pub kind: String,
    pub kinds: Vec<String>,
    pub min_level: f64,
    pub max_level: f64,
}

pub fn prepare_aggregate_requests(spots: &[PrepareRequestSpotInput]) -> Vec<PreparedRequest> {
    let mut map: HashMap<&'static str, PreparedRequest> = HashMap::new();
    for spot in spots {
        let kind: &'static str = if spot.needed_kinds.iter().any(|k| k == "healer") {
            "healing"
        } else if spot.needed_kinds.iter().any(|k| k == "mainBuffer") {
            "mainBuffer"
        } else if spot.needed_kinds.iter().any(|k| k == "tank") {
            "tank"
        } else {
            "damage"
        };
        let min_bound = js_max(1.0, spot.avg_level - RAID_MAX_LEVEL_BELOW_BOSS);
        let entry = map.entry(kind).or_insert_with(|| PreparedRequest {
            kind: kind.to_string(),
            kinds: spot.needed_kinds.clone(),
            min_level: f64::INFINITY,
            max_level: 0.0,
        });
        entry.min_level = js_min(entry.min_level, min_bound);
        entry.max_level = js_max(entry.max_level, spot.max_level);
    }
    let mut out = Vec::new();
    for key in ["healing", "mainBuffer", "tank", "damage"] {
        if let Some(req) = map.remove(key) {
            out.push(req);
        }
    }
    out
}

pub fn expedition_groups(member_ids: &[f64], core_member_ids: Option<&[f64]>) -> Vec<Vec<f64>> {
    let Some(core) = core_member_ids else {
        return vec![member_ids.to_vec()];
    };
    let core_set: HashSet<u64> = core.iter().map(|&id| f64_key(id)).collect();
    let helpers: Vec<f64> = member_ids
        .iter()
        .copied()
        .filter(|id| !core_set.contains(&f64_key(*id)))
        .collect();
    let mut groups = Vec::with_capacity(1 + helpers.len().div_ceil(RAID_DESIRED_MEMBERS));
    groups.push(core.to_vec());
    for chunk in helpers.chunks(RAID_DESIRED_MEMBERS) {
        groups.push(chunk.to_vec());
    }
    groups
}

#[derive(Debug, Clone)]
pub struct DemandProofRowInput {
    pub id: f64,
    pub class_id: f64,
    pub level: f64,
    pub fingerprint: Option<String>,
}

pub fn build_demand_economic_generation(
    clan_id: f64,
    section: Option<&str>,
    goal_key: Option<&str>,
    source_json: &str,
    rows: &[DemandProofRowInput],
) -> String {
    let mut buf = String::with_capacity(256);
    buf.push('[');
    push_json_f64(&mut buf, clan_id);
    buf.push(',');
    push_json_opt_str(&mut buf, section);
    buf.push(',');
    push_json_opt_str(&mut buf, goal_key);
    buf.push(',');
    buf.push_str(if source_json.is_empty() {
        "null"
    } else {
        source_json
    });
    buf.push(',');
    buf.push('[');
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_f64(&mut buf, row.id);
        buf.push(',');
        push_json_f64(&mut buf, row.class_id);
        buf.push(',');
        push_json_f64(&mut buf, row.level);
        buf.push(',');
        push_json_opt_str(&mut buf, row.fingerprint.as_deref());
        buf.push(']');
    }
    buf.push(']');
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

#[allow(clippy::too_many_arguments)]
pub fn build_demand_raid_generation(
    clan_id: f64,
    section: Option<&str>,
    goal_key: Option<&str>,
    source_fingerprint: Option<&str>,
    rows: &[DemandProofRowInput],
    requirements_json: &str,
    member_ids: &[f64],
    core_member_ids: Option<&[f64]>,
    uncharged_helper_ids: Option<&[f64]>,
) -> String {
    let mut sorted_rows: Vec<&DemandProofRowInput> = rows.iter().collect();
    sorted_rows.sort_by(|a, b| f64_cmp_asc(a.id, b.id));

    let mut buf = String::with_capacity(256);
    buf.push('[');
    push_json_f64(&mut buf, clan_id);
    buf.push(',');
    push_json_opt_str(&mut buf, section);
    buf.push(',');
    push_json_opt_str(&mut buf, goal_key);
    buf.push(',');
    push_json_opt_str(&mut buf, source_fingerprint);
    buf.push(',');
    buf.push('[');
    for (i, row) in sorted_rows.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        buf.push('[');
        push_json_f64(&mut buf, row.id);
        buf.push(',');
        push_json_f64(&mut buf, row.class_id);
        buf.push(',');
        push_json_f64(&mut buf, row.level);
        buf.push(',');
        push_json_opt_str(&mut buf, row.fingerprint.as_deref());
        buf.push(']');
    }
    buf.push(']');
    buf.push(',');
    buf.push_str(if requirements_json.is_empty() {
        "null"
    } else {
        requirements_json
    });
    buf.push(',');
    match core_member_ids {
        Some(core) if !core.is_empty() => push_json_f64_slice(&mut buf, core),
        _ => buf.push_str("null"),
    }
    buf.push(',');
    match uncharged_helper_ids {
        Some(helpers) => push_json_f64_slice(&mut buf, helpers),
        None => buf.push_str("null"),
    }
    buf.push(',');
    match core_member_ids {
        Some(core) if !core.is_empty() => {
            let groups = expedition_groups(member_ids, Some(core));
            buf.push('[');
            for (i, g) in groups.iter().enumerate() {
                if i > 0 {
                    buf.push(',');
                }
                push_json_f64_slice(&mut buf, g);
            }
            buf.push(']');
        }
        _ => buf.push_str("null"),
    }
    buf.push(']');
    sha256_hex_16(buf.as_bytes())
}

pub fn build_demand_raid_kinds(
    needed_kinds: &[String],
    prospective_roles: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for k in needed_kinds {
        if seen.insert(k.clone()) {
            out.push(k.clone());
        }
    }
    for role in prospective_roles {
        let mapped = if role == "buffer" {
            "mainBuffer".to_string()
        } else {
            role.clone()
        };
        if seen.insert(mapped.clone()) {
            out.push(mapped);
        }
    }
    out
}

pub fn build_demand_raid_min_level(source_avg_level: f64) -> f64 {
    js_max(1.0, source_avg_level - RAID_MAX_LEVEL_BELOW_BOSS)
}

pub fn build_demand_economic_bounds(
    row_levels: &[f64],
    req_min_levels: &[f64],
    row_class_ids: &[f64],
    req_class_ids: &[f64],
) -> (f64, Vec<f64>) {
    let mut min_level = f64::INFINITY;
    for &lvl in row_levels.iter().chain(req_min_levels.iter()) {
        min_level = js_min(min_level, lvl);
    }
    let mut class_ids = Vec::new();
    let mut seen = HashSet::new();
    for &cid in row_class_ids.iter().chain(req_class_ids.iter()) {
        if seen.insert(f64_key(cid)) {
            class_ids.push(cid);
        }
    }
    (min_level, class_ids)
}

pub fn is_active_demand(
    has_demand: bool,
    demand_goal_key: Option<&str>,
    has_goal: bool,
    goal_key: Option<&str>,
    goal_status: Option<&str>,
    goal_controlled_by: Option<&str>,
) -> bool {
    has_demand
        && has_goal
        && demand_goal_key.is_some()
        && demand_goal_key == goal_key
        && goal_status != Some("completed")
        && goal_controlled_by != Some("player")
}

#[derive(Debug, Clone, PartialEq)]
pub struct IntakeContextResult {
    pub contextual_allowed: bool,
    pub role_need: Option<bool>,
    pub growth_need: Option<bool>,
    pub target_member_count: Option<u32>,
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_intake_context(
    mode: Option<&str>,
    has_active_demand: bool,
    clan_level: f64,
    physical_member_count: f64,
    member_count: usize,
    own_member_ids: &[f64],
    strategy_capability: bool,
    candidate_id: f64,
    candidate_level: f64,
    demand_new_member_ids: &[f64],
    demand_min_level: f64,
    demand_max_level: f64,
    candidate_capable: bool,
) -> Option<IntakeContextResult> {
    if mode != Some("autonomous") {
        return None;
    }
    let limit = rules::member_limit(clan_level);
    if !has_active_demand {
        return Some(IntakeContextResult {
            contextual_allowed: physical_member_count < (limit as f64),
            role_need: if strategy_capability { Some(true) } else { None },
            growth_need: None,
            target_member_count: Some(limit),
        });
    }

    let own_set: HashSet<u64> = own_member_ids.iter().map(|&id| f64_key(id)).collect();
    let mut remaining = Vec::new();
    let mut rem_seen = HashSet::new();
    for &nid in demand_new_member_ids {
        let k = f64_key(nid);
        if !own_set.contains(&k) && rem_seen.insert(k) {
            remaining.push(nid);
        }
    }

    if !rem_seen.contains(&f64_key(candidate_id)) {
        return Some(IntakeContextResult {
            contextual_allowed: ((limit as f64) - physical_member_count) > (remaining.len() as f64),
            role_need: None,
            growth_need: None,
            target_member_count: None,
        });
    }

    let allowed = candidate_level >= demand_min_level
        && candidate_level <= demand_max_level
        && candidate_capable;
    let growth_need = allowed && !remaining.is_empty();
    let sum_members = member_count.saturating_add(remaining.len());
    let target_member_count = limit.min(u32::try_from(sum_members).unwrap_or(u32::MAX));

    Some(IntakeContextResult {
        contextual_allowed: allowed,
        role_need: Some(allowed),
        growth_need: Some(growth_need),
        target_member_count: Some(target_member_count),
    })
}

// ---------------------------------------------------------------------------
// Candidate Capabilities
// ---------------------------------------------------------------------------

pub fn is_healing_skill(
    passive: bool,
    skill_type: Option<&str>,
    target: Option<&str>,
    source_target: Option<&str>,
) -> bool {
    !passive
        && matches!(
            skill_type,
            Some("heal") | Some("healHot") | Some("hot") | Some("healPercent")
        )
        && (matches!(target, Some("friendly") | Some("party") | Some("ally"))
            || matches!(source_target, Some("party") | Some("clan")))
}

pub fn is_main_buff_skill(
    passive: bool,
    effect_type: Option<&str>,
    target: Option<&str>,
    source_target: Option<&str>,
) -> bool {
    !passive
        && effect_type == Some("buff")
        && (matches!(target, Some("friendly") | Some("party") | Some("ally"))
            || matches!(source_target, Some("party") | Some("clan")))
}

#[derive(Debug, Clone)]
pub struct CapabilitySkillInput {
    pub self_id: f64,
    pub level: f64,
}

pub fn learned_craft_level(skills: &[CapabilitySkillInput]) -> f64 {
    let mut best = 0.0;
    for s in skills {
        if s.self_id == CREATE_ITEM_SKILL_ID {
            let lvl = if s.level.is_finite() { s.level } else { 0.0 };
            best = js_max(best, lvl);
        }
    }
    best
}

pub fn has_spoil_skills(skills: &[CapabilitySkillInput]) -> bool {
    let has_spoil = skills
        .iter()
        .any(|s| s.self_id == SPOIL_SKILL_ID && s.level > 0.0);
    let has_sweep = skills
        .iter()
        .any(|s| s.self_id == SWEEP_SKILL_ID && s.level > 0.0);
    has_spoil && has_sweep
}

#[inline]
pub fn eval_spoil_capability(has_skills: bool, item_id: f64, drop_yield_chance: f64) -> bool {
    has_skills && item_id > 0.0 && drop_yield_chance > 0.0
}

#[derive(Debug, Clone)]
pub struct ClassFamilyInput {
    pub class_id: f64,
    pub role: String,
    pub is_healing_buffer: bool,
    pub craft_tree_level: f64,
    pub spoil_tree_level: f64,
    pub sweep_tree_level: f64,
}

#[derive(Debug, Clone, Default)]
pub struct ClassFamilies {
    pub tank: Vec<f64>,
    pub damage: Vec<f64>,
    pub healer: Vec<f64>,
    pub main_buffer: Vec<f64>,
    pub healing_buffer: Vec<f64>,
    pub craft: Vec<f64>,
    pub spoil: Vec<f64>,
}

pub fn build_class_families(entries: &[ClassFamilyInput]) -> ClassFamilies {
    let mut out = ClassFamilies::default();
    for e in entries {
        match e.role.as_str() {
            "tank" => out.tank.push(e.class_id),
            "damage" => out.damage.push(e.class_id),
            "healer" => out.healer.push(e.class_id),
            "buffer" => {
                out.main_buffer.push(e.class_id);
                if e.is_healing_buffer {
                    out.healing_buffer.push(e.class_id);
                }
            }
            _ => {}
        }
        if e.craft_tree_level > 0.0 {
            out.craft.push(e.class_id);
        }
        if e.spoil_tree_level > 0.0 && e.sweep_tree_level > 0.0 {
            out.spoil.push(e.class_id);
        }
    }
    out
}

pub fn select_class_ids(families: &ClassFamilies, kinds: &[String]) -> Vec<f64> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for kind in kinds {
        let bucket: &[f64] = match kind.as_str() {
            "tank" => &families.tank,
            "damage" => &families.damage,
            "healer" => &families.healer,
            "mainBuffer" => &families.main_buffer,
            "healingBuffer" => &families.healing_buffer,
            "craft" => &families.craft,
            "spoil" => &families.spoil,
            _ => &[],
        };
        for &cid in bucket {
            if seen.insert(f64_key(cid)) {
                out.push(cid);
            }
        }
    }
    out.sort_by(|&a, &b| f64_cmp_asc(a, b));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_full(data: &[u8]) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let d = sha256_digest(data);
        let mut s = String::with_capacity(64);
        for b in d {
            s.push(HEX[(b >> 4) as usize] as char);
            s.push(HEX[(b & 0x0f) as usize] as char);
        }
        s
    }

    #[test]
    fn sha256_matches_node_crypto_golden_vectors() {
        assert_eq!(
            hex_full(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex_full(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hash_json_str("null"), "74234e98afe7498f");
        assert_eq!(
            hash_json_str("{\"kind\":\"craft\",\"recipeId\":209}"),
            "f9d3ae557ebfd122"
        );
        assert_eq!(
            economic_knowledge_hash(&[(100.0, 209.0, true), (101.0, 210.0, false)]),
            "04ebfd2e6f4b2a7e"
        );
    }

    #[test]
    fn source_and_member_fingerprints_match_js_golden_vectors() {
        let spot = SourceSpotInput {
            id: Some("raid:recruitment".to_string()),
            avg_level: Some(50.0),
            raid_boss_template_id: Some(9900139.0),
            raid_instance_id: Some("fixture-boss".to_string()),
            raid_authority_revision: 1.0,
            raid_world_available: true,
        };
        assert_eq!(source_fingerprint(&spot), "61c93ba919b803c9");

        let empty_member = MemberFingerprintInput {
            id: f64::NAN,
            class_id: 0.0,
            level: f64::NAN,
            clan_id: 0.0,
            phase: None,
            party_id: None,
            activity: None,
            spot_id: None,
            recruitment_reserved: false,
            player_party_takeover: false,
            clan_hunt_backoffs_json: "[]".to_string(),
            objective: None,
            equipped_items: Vec::new(),
            combat_class_id: None,
            combat_base_json: "null".to_string(),
            combat_henna_json: "null".to_string(),
            combat_equipment_json: "null".to_string(),
            hennas_json: "[]".to_string(),
            effects_json: "[]".to_string(),
            skill_source: None,
            skills: Vec::new(),
            simulation_revision: 0.0,
        };
        assert_eq!(member_fingerprint(&empty_member), "251bac16969ecd7f");
    }

    #[test]
    fn own_join_fingerprint_normalizes_same_clan_objective_and_dead_activity() {
        let m1 = MemberFingerprintInput {
            id: 10.0,
            class_id: 4.0,
            level: 50.0,
            clan_id: 7.0,
            phase: Some("cold".to_string()),
            party_id: Some("p1".to_string()),
            activity: Some("hunting".to_string()),
            spot_id: Some("s1".to_string()),
            recruitment_reserved: false,
            player_party_takeover: false,
            clan_hunt_backoffs_json: "[]".to_string(),
            objective: Some(ObjectiveSummary {
                reason: Some("clan_equipment".to_string()),
                source_kind: Some("ordinary".to_string()),
                raid_boss: Some(false),
                controlled_by: None,
                clan_id: Some(7.0),
            }),
            equipped_items: Vec::new(),
            combat_class_id: Some(4.0),
            combat_base_json: "null".to_string(),
            combat_henna_json: "null".to_string(),
            combat_equipment_json: "null".to_string(),
            hennas_json: "[]".to_string(),
            effects_json: "[]".to_string(),
            skill_source: Some("database".to_string()),
            skills: Vec::new(),
            simulation_revision: 1.0,
        };
        let mut m2 = m1.clone();
        m2.party_id = None;
        m2.activity = None;
        m2.objective = None;
        let clan1 = ClanFingerprintInput {
            id: 7.0,
            level: 1.0,
            mode: Some("autonomous".to_string()),
            physical_member_count: 1.0,
            members: vec![m1],
        };
        let clan2 = ClanFingerprintInput {
            id: 7.0,
            level: 1.0,
            mode: Some("other".to_string()),
            physical_member_count: 1.0,
            members: vec![m2],
        };
        assert_eq!(own_join_fingerprint(&clan1), own_join_fingerprint(&clan2));
    }

    #[test]
    fn needed_kinds_preserves_duplicates_and_fallback() {
        let both = NeededKindsInput {
            has_healing: true,
            has_main_buffers: true,
            has_tanks: true,
            has_damage_fallback: true,
            reason: Some("raid_tank_body".to_string()),
        };
        assert_eq!(
            needed_kinds(&both),
            vec!["healer", "healingBuffer", "mainBuffer", "tank", "tank"]
        );

        let fallback = NeededKindsInput {
            has_healing: false,
            has_main_buffers: false,
            has_tanks: false,
            has_damage_fallback: true,
            reason: None,
        };
        assert_eq!(needed_kinds(&fallback), vec!["damage"]);
    }

    #[test]
    fn prepare_and_intake_and_capabilities_work_as_expected() {
        let fams = build_class_families(&[
            ClassFamilyInput {
                class_id: 17.0,
                role: "buffer".to_string(),
                is_healing_buffer: true,
                craft_tree_level: 0.0,
                spoil_tree_level: 0.0,
                sweep_tree_level: 0.0,
            },
            ClassFamilyInput {
                class_id: 21.0,
                role: "damage".to_string(),
                is_healing_buffer: false,
                craft_tree_level: 0.0,
                spoil_tree_level: 0.0,
                sweep_tree_level: 0.0,
            },
            ClassFamilyInput {
                class_id: 57.0,
                role: "damage".to_string(),
                is_healing_buffer: false,
                craft_tree_level: 8.0,
                spoil_tree_level: 1.0,
                sweep_tree_level: 0.0,
            },
        ]);
        assert_eq!(
            select_class_ids(&fams, &["healingBuffer".to_string(), "craft".to_string()]),
            vec![17.0, 57.0]
        );
        assert!(is_healing_skill(false, Some("heal"), Some("party"), None));
        assert!(!is_healing_skill(true, Some("heal"), Some("party"), None));
        assert!(is_main_buff_skill(
            false,
            Some("buff"),
            Some("friendly"),
            None
        ));
        assert!(has_spoil_skills(&[
            CapabilitySkillInput {
                self_id: 254.0,
                level: 1.0
            },
            CapabilitySkillInput {
                self_id: 42.0,
                level: 1.0
            }
        ]));
        assert_eq!(
            learned_craft_level(&[CapabilitySkillInput {
                self_id: 172.0,
                level: 6.0
            }]),
            6.0
        );

        let intake = evaluate_intake_context(
            Some("autonomous"),
            true,
            0.0,
            7.0,
            7,
            &[1.0, 2.0],
            false,
            10.0,
            50.0,
            &[10.0, 11.0],
            45.0,
            55.0,
            true,
        );
        assert_eq!(
            intake,
            Some(IntakeContextResult {
                contextual_allowed: true,
                role_need: Some(true),
                growth_need: Some(true),
                target_member_count: Some(9),
            })
        );
    }

    #[test]
    fn expedition_groups_chunks_helpers_by_nine() {
        let all: Vec<f64> = (1..=20).map(|n| n as f64).collect();
        let core: Vec<f64> = (1..=9).map(|n| n as f64).collect();
        let groups = expedition_groups(&all, Some(&core));
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].len(), 9);
        assert_eq!(groups[1].len(), 9);
        assert_eq!(groups[2].len(), 2);
    }

    #[test]
    fn scan_sources_and_prepare_requests_ordering() {
        let s1 = ScanSpotInput {
            id: Some("raid:b".to_string()),
            avg_level: Some(50.0),
            raid_boss_template_id: Some(2.0),
        };
        let s2 = ScanSpotInput {
            id: Some("raid:a".to_string()),
            avg_level: Some(40.0),
            raid_boss_template_id: Some(1.0),
        };
        assert_eq!(scan_sources(&[s1.clone(), s2.clone()]), scan_sources(&[s2, s1]));

        let reqs = prepare_aggregate_requests(&[
            PrepareRequestSpotInput {
                avg_level: 50.0,
                max_level: 58.0,
                needed_kinds: vec!["tank".to_string()],
            },
            PrepareRequestSpotInput {
                avg_level: 60.0,
                max_level: 68.0,
                needed_kinds: vec!["healer".to_string(), "healingBuffer".to_string()],
            },
        ]);
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].kind, "healing");
        assert_eq!(reqs[1].kind, "tank");
    }
}
