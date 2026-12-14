//! Pure-safe Rust kernels for `ColdEconomyDecision`, `ColdEconomyPlan`,
//! `ColdOccupationSources`, and `EconomyRestartDecision`.

use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_round};
use std::collections::{HashMap, HashSet};

pub const MAX_SAFE_INT: u64 = (1u64 << 53) - 1;
pub const MAX_SAFE_INT_F64: f64 = MAX_SAFE_INT as f64;

pub const DECISION_MAX_BYTES: usize = 800;
pub const DECISION_MAX_SHOT_BYTES: usize = 128;
pub const URGENCY_ONLY: u8 = 62;
pub const WEAPON_BRIDGE: u32 = 16384;
pub const SHOT: u32 = 32768;
pub const URGENCY_STAGE: u8 = 1;
pub const URGENCY_SHOTS: u8 = 2;
pub const URGENCY_POTIONS: u8 = 3;
pub const SHOT_RECIPE_WATCH: u8 = 128 | 3;

pub const RESTART_MAX_BYTES: usize = 1024;
pub const RESTART_MAX_PLAIN_BYTES: usize = 16384;
pub const RESTART_VERSION: u32 = 9;

// ---------------------------------------------------------------------------
// Shared JS / numeric / hashing / encoding helpers
// ---------------------------------------------------------------------------

#[inline]
fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn norm_zero(v: f64) -> f64 {
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
pub fn js_to_uint32(v: f64) -> u32 {
    if !v.is_finite() || v == 0.0 {
        return 0;
    }
    v.trunc().rem_euclid(4_294_967_296.0) as u32
}

#[inline]
pub fn js_to_uint8(v: f64) -> u8 {
    (js_to_uint32(v) & 0xFF) as u8
}

#[inline]
pub fn is_safe_int(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v.abs() <= MAX_SAFE_INT_F64
}

#[inline]
pub fn is_safe_nonneg_int(v: f64) -> bool {
    is_safe_int(v) && v >= 0.0
}

#[inline]
pub fn is_safe_pos_int(v: f64) -> bool {
    is_safe_int(v) && v > 0.0
}

/// Exact JS `Fnv1a.fnv1a32(text, seed)` over UTF-16 code units.
pub fn fnv1a32_str(text: &str, seed: u32) -> u32 {
    let mut hash = seed;
    for unit in text.encode_utf16() {
        hash = (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193);
    }
    hash
}

#[inline]
fn fnv1a_utf16_first_units(mut h: u32, text: &str) -> u32 {
    for ch in text.chars() {
        let mut buf = [0u16; 2];
        let units = ch.encode_utf16(&mut buf);
        h = (h ^ u32::from(units[0])).wrapping_mul(16_777_619);
    }
    h
}

#[inline]
fn mulberry32(h: u32) -> f64 {
    let mut t = (h ^ (h >> 15)).wrapping_mul(1 | h);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
    f64::from(t ^ (t >> 14)) / 4_294_967_296.0
}

/// Exact `TendencyRoll.roll('usefulness', characterIdStr, itemIdStr)`.
/// Callers pass `""` when the JS value was `null` or `undefined`.
pub fn tendency_roll_usefulness(char_id_str: &str, item_id_str: &str) -> f64 {
    let mut h: u32 = 2_166_136_261;
    h = fnv1a_utf16_first_units(h, "usefulness");
    h = (h ^ 0x3A).wrapping_mul(16_777_619);
    h = fnv1a_utf16_first_units(h, char_id_str);
    h = (h ^ 0x3A).wrapping_mul(16_777_619);
    h = fnv1a_utf16_first_units(h, item_id_str);
    mulberry32(h.wrapping_add(0x6D2B_79F5))
}

/// Formats finite/non-finite `f64` matching V8 `Number.prototype.toString()`
/// (including `1e-6` / `1e+21` exponential thresholds).
pub fn format_js_f64(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v == f64::INFINITY {
        return "Infinity".to_string();
    }
    if v == f64::NEG_INFINITY {
        return "-Infinity".to_string();
    }
    if v == 0.0 {
        return "0".to_string();
    }
    let abs = v.abs();
    let sign = if v < 0.0 { "-" } else { "" };
    let fixed = abs.to_string();
    if (1e-6..1e21).contains(&abs) {
        return format!("{sign}{fixed}");
    }
    // Convert shortest decimal string `fixed` into scientific form `d(.ddd)?e+/-exp`.
    let mut digits = Vec::with_capacity(fixed.len());
    let mut dot_pos: Option<usize> = None;
    for b in fixed.bytes() {
        if b == b'.' {
            dot_pos = Some(digits.len());
        } else {
            digits.push(b);
        }
    }
    let int_len = dot_pos.unwrap_or(digits.len()) as isize;
    let first_nz = digits.iter().position(|&b| b != b'0').unwrap_or(0);
    let last_nz = digits
        .iter()
        .rposition(|&b| b != b'0')
        .unwrap_or(first_nz);
    let exp = int_len - (first_nz as isize) - 1;
    let mut out = String::with_capacity(digits.len() + 8);
    out.push_str(sign);
    out.push(digits[first_nz] as char);
    if last_nz > first_nz {
        out.push('.');
        for &b in &digits[first_nz + 1..=last_nz] {
            out.push(b as char);
        }
    }
    out.push('e');
    if exp >= 0 {
        out.push('+');
    }
    out.push_str(&exp.to_string());
    out
}

#[inline]
fn b64_val(ch: u8) -> Option<u8> {
    match ch {
        b'A'..=b'Z' => Some(ch - b'A'),
        b'a'..=b'z' => Some(ch - b'a' + 26),
        b'0'..=b'9' => Some(ch - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Canonical base64 decode enforcing exact length and zeroed trailing padding bits.
pub fn from_base64_canonical(text: &str, max_bytes: f64) -> Option<Vec<u8>> {
    if !(max_bytes >= 0.0) {
        return None;
    }
    let raw = text.as_bytes();
    if (raw.len() as f64) > (max_bytes / 3.0).ceil() * 4.0 {
        return None;
    }
    if raw.len() % 4 != 0 {
        return None;
    }
    if raw.is_empty() {
        return Some(Vec::new());
    }
    let chunks = raw.len() / 4;
    let mut out = Vec::with_capacity(chunks * 3);
    for (idx, chunk) in raw.chunks_exact(4).enumerate() {
        let is_last = idx + 1 == chunks;
        let v0 = b64_val(chunk[0])?;
        let v1 = b64_val(chunk[1])?;
        if chunk[2] == b'=' {
            if !is_last || chunk[3] != b'=' || (v1 & 0x0F) != 0 {
                return None;
            }
            out.push((v0 << 2) | (v1 >> 4));
        } else {
            let v2 = b64_val(chunk[2])?;
            if chunk[3] == b'=' {
                if !is_last || (v2 & 0x03) != 0 {
                    return None;
                }
                out.push((v0 << 2) | (v1 >> 4));
                out.push(((v1 & 0x0F) << 4) | (v2 >> 2));
            } else {
                let v3 = b64_val(chunk[3])?;
                out.push((v0 << 2) | (v1 >> 4));
                out.push(((v1 & 0x0F) << 4) | (v2 >> 2));
                out.push(((v2 & 0x03) << 6) | v3);
            }
        }
    }
    if (out.len() as f64) <= max_bytes {
        Some(out)
    } else {
        None
    }
}

#[inline]
fn hex_nibble_lower(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

pub fn parse_hex_32(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, chunk) in bytes.chunks_exact(2).enumerate() {
        let hi = hex_nibble_lower(chunk[0])?;
        let lo = hex_nibble_lower(chunk[1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// 1. ColdEconomyDecision (`cold_econ_dec_*`)
// ---------------------------------------------------------------------------

#[inline]
pub fn kind_code(kind: Option<&str>) -> u8 {
    match kind {
        None => 0,
        Some("improvement") => 1,
        Some("book") => 2,
        Some("resale") => 3,
        Some("shots") => 4,
        Some("potions") => 5,
        Some(_) => 255,
    }
}

#[inline]
pub fn kind_for(code: u8) -> Option<&'static str> {
    let c = if code == SHOT_RECIPE_WATCH { 3 } else { code };
    match c {
        1 => Some("improvement"),
        2 => Some("book"),
        3 => Some("resale"),
        4 => Some("shots"),
        5 => Some("potions"),
        _ => None,
    }
}

#[inline]
pub fn watch_count(counts: u32) -> usize {
    (((counts >> 6) & 3) | (((counts >> 17) & 3) << 2)) as usize
}

#[inline]
pub fn shot_offset(counts: u32) -> usize {
    28 + ((counts & 63) as usize) * 8
        + watch_count(counts) * 21
        + (((counts >> 8) & 15) as usize) * 12
        + if (counts & 4096) != 0 { 17 } else { 0 }
        + if (counts & 8192) != 0 { 32 } else { 0 }
}

#[inline]
pub fn card_wire_room(echo_json_len: usize) -> isize {
    (DECISION_MAX_BYTES as isize) - 48 - (echo_json_len as isize)
}

pub fn encode_shot(shot_json: Option<&str>, max_shot_payload_bytes: usize) -> Option<Vec<u8>> {
    let s = shot_json?;
    if s.len() > max_shot_payload_bytes {
        Some(br#"{"unknown":true}"#.to_vec())
    } else {
        Some(s.as_bytes().to_vec())
    }
}

#[derive(Debug, Clone)]
pub struct WatchRowIn {
    pub item_id: f64,
    pub amount: f64,
    pub worth: f64,
    pub kind_code: u8,
}

#[derive(Debug, Clone)]
pub struct MaterialRowIn {
    pub item_id: f64,
    pub amount: f64,
}

#[derive(Debug, Clone)]
pub struct WishRowIn {
    pub byte0: u8,
    pub amount: f64,
    pub price: f64,
}

#[derive(Debug, Clone)]
pub struct ClanRowIn {
    pub horizon_hours: f64,
    pub hunt_per_hour: f64,
    pub item_id: f64,
    pub value_hours: f64,
}

pub struct PackCardInput<'a> {
    pub echo_json_len: usize,
    pub updated_at: f64,
    pub risk_weight: f64,
    pub input_hash: u32,
    pub usefulness_pairs: &'a [f64],
    pub watch: &'a [WatchRowIn],
    pub materials: &'a [MaterialRowIn],
    pub wish: Option<&'a WishRowIn>,
    pub clan: Option<&'a ClanRowIn>,
    pub shot_json: Option<&'a str>,
    pub activity_bytes: &'a [u8],
    pub weapon_bridge: bool,
    pub max_shot_payload_bytes: usize,
}

pub fn pack_card(input: &PackCardInput<'_>) -> Vec<u8> {
    let w = input.watch.len().min(8);
    let m = input.materials.len().min(8);
    let shot = encode_shot(input.shot_json, input.max_shot_payload_bytes);
    let fixed = 28
        + w * 21
        + m * 12
        + if input.wish.is_some() { 17 } else { 0 }
        + if input.clan.is_some() { 32 } else { 0 }
        + shot.as_ref().map_or(0, |s| s.len() + 2)
        + input.activity_bytes.len();
    let wire_room = card_wire_room(input.echo_json_len);
    let avail_pairs = ((wire_room - (fixed as isize)).div_euclid(8)).max(0) as usize;
    let n = 40.min(input.usefulness_pairs.len() / 2).min(avail_pairs);

    let total = fixed + n * 8;
    let mut out = vec![0u8; total];

    let counts: u32 = (n as u32)
        | (((w as u32) & 3) << 6)
        | (((w as u32) >> 2) << 17)
        | ((m as u32) << 8)
        | if input.wish.is_some() { 4096 } else { 0 }
        | if input.clan.is_some() { 8192 } else { 0 }
        | if input.weapon_bridge { WEAPON_BRIDGE } else { 0 }
        | if shot.is_some() { SHOT } else { 0 };

    out[0..4].copy_from_slice(&counts.to_le_bytes());
    out[4..8].copy_from_slice(&input.input_hash.to_le_bytes());
    out[8..16].copy_from_slice(&input.updated_at.to_le_bytes());
    out[16..24].copy_from_slice(&input.risk_weight.to_le_bytes());
    // out[24..28] flags = 0

    let mut at = 28usize;
    for i in 0..(n * 2) {
        let f = input.usefulness_pairs[i] as f32;
        out[at..at + 4].copy_from_slice(&f.to_le_bytes());
        at += 4;
    }
    for row in input.watch.iter().take(w) {
        out[at..at + 4].copy_from_slice(&js_to_uint32(row.item_id).to_le_bytes());
        out[at + 4..at + 12].copy_from_slice(&row.amount.to_le_bytes());
        out[at + 12..at + 20].copy_from_slice(&row.worth.to_le_bytes());
        out[at + 20] = row.kind_code;
        at += 21;
    }
    for row in input.materials.iter().take(m) {
        out[at..at + 4].copy_from_slice(&js_to_uint32(row.item_id).to_le_bytes());
        out[at + 4..at + 12].copy_from_slice(&row.amount.to_le_bytes());
        at += 12;
    }
    if let Some(wish) = input.wish {
        out[at] = wish.byte0;
        out[at + 1..at + 9].copy_from_slice(&wish.amount.to_le_bytes());
        out[at + 9..at + 17].copy_from_slice(&wish.price.to_le_bytes());
        at += 17;
    }
    if let Some(clan) = input.clan {
        out[at..at + 8].copy_from_slice(&clan.horizon_hours.to_le_bytes());
        out[at + 8..at + 16].copy_from_slice(&clan.hunt_per_hour.to_le_bytes());
        out[at + 16..at + 24].copy_from_slice(&clan.item_id.to_le_bytes());
        out[at + 24..at + 32].copy_from_slice(&clan.value_hours.to_le_bytes());
        at += 32;
    }
    if let Some(ref s) = shot {
        let len_u16 = (s.len() & 0xFFFF) as u16;
        out[at..at + 2].copy_from_slice(&len_u16.to_le_bytes());
        out[at + 2..at + 2 + s.len()].copy_from_slice(s);
        at += 2 + s.len();
    }
    if !input.activity_bytes.is_empty() {
        out[at..at + input.activity_bytes.len()].copy_from_slice(input.activity_bytes);
    }
    out
}

#[derive(Debug, Clone)]
pub struct CaptureWatchIn {
    pub item_id: f64,
    pub amount: f64,
    pub worth: f64,
    pub value_hours: f64,
    pub kind_present: bool,
    pub kind: Option<String>,
    pub shot_recipe_investment: bool,
}

pub struct CapturePackInput<'a> {
    pub echo_json_len: usize,
    pub updated_at: f64,
    pub risk_weight: f64,
    pub input_key: &'a str,
    pub urgent_present: bool,
    pub urgent_key: Option<&'a str>,
    pub wish_present: bool,
    pub wish_kind_present: bool,
    pub wish_kind: Option<&'a str>,
    pub wish_amount: f64,
    pub wish_price: f64,
    pub projection_pairs: &'a [(f64, f64)],
    pub demand_pairs: &'a [(f64, f64)],
    pub watch_list: &'a [CaptureWatchIn],
    pub missing_pairs: &'a [(f64, f64)],
    pub filled_pairs: &'a [(f64, f64)],
    pub clan: Option<&'a ClanRowIn>,
    pub shot_json: Option<&'a str>,
    pub activity_bytes: &'a [u8],
    pub weapon_bridge: bool,
    pub max_shot_payload_bytes: usize,
}

pub fn capture_pack(input: &CapturePackInput<'_>) -> Vec<u8> {
    let urgency: u8 = if !input.urgent_present {
        0
    } else {
        match input.urgent_key {
            Some("stock:shots") => URGENCY_SHOTS,
            Some("stock:potions") => URGENCY_POTIONS,
            _ => URGENCY_STAGE,
        }
    };

    let wish = if input.wish_present {
        let kc = if input.wish_kind_present {
            kind_code(input.wish_kind)
        } else {
            0
        };
        Some(WishRowIn {
            byte0: (kc & 63) | (urgency << 6),
            amount: input.wish_amount,
            price: input.wish_price,
        })
    } else if urgency != 0 {
        Some(WishRowIn {
            byte0: URGENCY_ONLY | (urgency << 6),
            amount: 0.0,
            price: 0.0,
        })
    } else {
        None
    };

    // Map<id, value> preserving JS Map semantics + recipeValues Set.
    let mut useful_slots: Vec<(f64, f64)> = Vec::new();
    let mut useful_idx: HashMap<u64, usize> = HashMap::new();
    let mut set_useful = |id: f64, val: f64| {
        let k = f64_key(id);
        if let Some(&pos) = useful_idx.get(&k) {
            useful_slots[pos].1 = val;
        } else {
            let pos = useful_slots.len();
            useful_idx.insert(k, pos);
            useful_slots.push((id, val));
        }
    };

    for &(id, val) in input.projection_pairs {
        set_useful(id, val);
    }
    for &(id, val) in input.demand_pairs {
        if val > 0.0 {
            set_useful(id, val);
        }
    }
    let mut recipe_values: HashSet<u64> = HashSet::new();
    let mut watch_rows: Vec<WatchRowIn> = Vec::with_capacity(input.watch_list.len().min(8));
    for (idx, row) in input.watch_list.iter().enumerate() {
        if row.shot_recipe_investment {
            recipe_values.insert(f64_key(row.item_id));
            set_useful(row.item_id, row.value_hours / row.amount);
        }
        if idx < 8 {
            let kc = if row.shot_recipe_investment {
                SHOT_RECIPE_WATCH
            } else if row.kind_present {
                kind_code(row.kind.as_deref())
            } else {
                0
            };
            watch_rows.push(WatchRowIn {
                item_id: row.item_id,
                amount: row.amount,
                worth: row.worth,
                kind_code: kc,
            });
        }
    }

    #[derive(Clone, Copy)]
    struct UseSortItem {
        id: f64,
        value: f64,
        is_recipe: bool,
    }
    let mut sorted: Vec<UseSortItem> = useful_slots
        .into_iter()
        .filter(|&(id, value)| {
            id > 0.0 && (value > 0.0 || recipe_values.contains(&f64_key(id)))
        })
        .map(|(id, value)| UseSortItem {
            id,
            value,
            is_recipe: recipe_values.contains(&f64_key(id)),
        })
        .collect();

    sorted.sort_by(|a, b| {
        b.is_recipe
            .cmp(&a.is_recipe)
            .then_with(|| f64_cmp_desc(norm_zero(a.value), norm_zero(b.value)))
            .then_with(|| f64_cmp_asc(norm_zero(a.id), norm_zero(b.id)))
    });

    let mut usefulness_pairs: Vec<f64> = Vec::with_capacity(sorted.len().min(40) * 2);
    for item in sorted.into_iter().take(40) {
        usefulness_pairs.push(item.id);
        usefulness_pairs.push(item.value);
    }

    // Missing craft inputs minus filled, preserving JS Map insertion/delete order.
    let mut missing_slots: Vec<Option<(f64, f64)>> = Vec::new();
    let mut missing_idx: HashMap<u64, usize> = HashMap::new();
    for &(id, gap) in input.missing_pairs {
        if !(gap > 0.0) {
            continue;
        }
        let k = f64_key(id);
        if let Some(&pos) = missing_idx.get(&k) {
            if let Some(ref mut slot) = missing_slots[pos] {
                if gap > slot.1 {
                    slot.1 = gap;
                }
            }
        } else {
            let pos = missing_slots.len();
            missing_idx.insert(k, pos);
            missing_slots.push(Some((id, gap)));
        }
    }
    for &(id, bought) in input.filled_pairs {
        let k = f64_key(id);
        if let Some(&pos) = missing_idx.get(&k) {
            let cur = missing_slots[pos].map_or(0.0, |s| s.1);
            let left = cur - bought;
            if left > 0.0 {
                if let Some(ref mut slot) = missing_slots[pos] {
                    slot.1 = left;
                }
            } else {
                missing_slots[pos] = None;
                missing_idx.remove(&k);
            }
        }
    }
    let materials: Vec<MaterialRowIn> = missing_slots
        .into_iter()
        .flatten()
        .take(8)
        .map(|(item_id, amount)| MaterialRowIn { item_id, amount })
        .collect();

    let input_hash = fnv1a32_str(input.input_key, 0x811c_9dc5);

    pack_card(&PackCardInput {
        echo_json_len: input.echo_json_len,
        updated_at: input.updated_at,
        risk_weight: input.risk_weight,
        input_hash,
        usefulness_pairs: &usefulness_pairs,
        watch: &watch_rows,
        materials: &materials,
        wish: wish.as_ref(),
        clan: input.clan,
        shot_json: input.shot_json,
        activity_bytes: input.activity_bytes,
        weapon_bridge: input.weapon_bridge,
        max_shot_payload_bytes: input.max_shot_payload_bytes,
    })
}

pub fn card_with_shot(
    before: &[u8],
    echo_json_len: usize,
    shot_json: Option<&str>,
    max_shot_payload_bytes: usize,
) -> Option<Vec<u8>> {
    if before.len() < 4 {
        return None;
    }
    let counts = u32::from_le_bytes([before[0], before[1], before[2], before[3]]);
    let at = shot_offset(counts);
    let previous_shot_bytes = if (counts & SHOT) != 0 {
        if at + 2 > before.len() {
            return None;
        }
        2 + usize::from(u16::from_le_bytes([before[at], before[at + 1]]))
    } else {
        0
    };
    let previous_end = at.checked_add(previous_shot_bytes)?;
    if previous_end > before.len() {
        return None;
    }
    let encoded = encode_shot(shot_json, max_shot_payload_bytes);
    let added = encoded.as_ref().map_or(0, |s| s.len() + 2);
    let size = before.len() - (previous_end - at) + added;
    if (size as isize) > card_wire_room(echo_json_len) {
        return None;
    }
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&before[..at]);
    let next_counts = if encoded.is_some() {
        counts | SHOT
    } else {
        counts & !SHOT
    };
    out[0..4].copy_from_slice(&next_counts.to_le_bytes());
    if let Some(ref s) = encoded {
        let len_u16 = (s.len() & 0xFFFF) as u16;
        out.extend_from_slice(&len_u16.to_le_bytes());
        out.extend_from_slice(s);
    }
    out.extend_from_slice(&before[previous_end..]);
    Some(out)
}

/// Returns `None` when either card exceeds `DECISION_MAX_BYTES`.
pub fn same_economic_output(left: &[u8], right: &[u8]) -> Option<bool> {
    if left.len() > DECISION_MAX_BYTES || right.len() > DECISION_MAX_BYTES {
        return None;
    }
    if left.len() != right.len() || left.len() < 28 {
        return Some(false);
    }
    let lc = u32::from_le_bytes([left[0], left[1], left[2], left[3]]);
    let rc = u32::from_le_bytes([right[0], right[1], right[2], right[3]]);
    if lc != rc {
        return Some(false);
    }
    Some(left[16..24] == right[16..24] && left[28..] == right[28..])
}

#[derive(Debug, Clone)]
pub struct WatchEntryOut {
    pub item_id: u32,
    pub amount: f64,
    pub worth: f64,
    pub kind_code: u8,
}

#[derive(Debug, Clone)]
pub struct MaterialEntryOut {
    pub item_id: u32,
    pub amount: f64,
}

#[derive(Debug, Clone)]
pub struct WishEntryOut {
    pub kind: u8,
    pub amount: f64,
    pub price: f64,
}

#[derive(Debug, Clone)]
pub struct ClanPlanOut {
    pub item_id: f64,
    pub value_hours: f64,
}

#[derive(Debug, Clone)]
pub struct ClanOut {
    pub horizon_hours: f64,
    pub hunt_per_hour: f64,
    pub plan: Option<ClanPlanOut>,
}

#[inline]
fn read_f64_le(bytes: &[u8], at: usize) -> Option<f64> {
    let slice = bytes.get(at..at + 8)?;
    Some(f64::from_le_bytes(slice.try_into().ok()?))
}

#[inline]
fn read_u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes(slice.try_into().ok()?))
}

#[inline]
fn read_u16_le(bytes: &[u8], at: usize) -> Option<u16> {
    let slice = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes(slice.try_into().ok()?))
}

pub fn decode_watch(data: &[u8]) -> Option<Vec<WatchEntryOut>> {
    let counts = read_u32_le(data, 0)?;
    let n = (counts & 63) as usize;
    let w = watch_count(counts);
    let base = 28 + n * 8;
    if base + w * 21 > data.len() {
        return None;
    }
    let mut out = Vec::with_capacity(w);
    for i in 0..w {
        let at = base + i * 21;
        out.push(WatchEntryOut {
            item_id: read_u32_le(data, at)?,
            amount: read_f64_le(data, at + 4)?,
            worth: read_f64_le(data, at + 12)?,
            kind_code: data[at + 20],
        });
    }
    Some(out)
}

pub fn decode_materials(data: &[u8]) -> Option<Vec<MaterialEntryOut>> {
    let counts = read_u32_le(data, 0)?;
    let n = (counts & 63) as usize;
    let w = watch_count(counts);
    let m = ((counts >> 8) & 15) as usize;
    let base = 28 + n * 8 + w * 21;
    if base + m * 12 > data.len() {
        return None;
    }
    let mut out = Vec::with_capacity(m);
    for i in 0..m {
        let at = base + i * 12;
        out.push(MaterialEntryOut {
            item_id: read_u32_le(data, at)?,
            amount: read_f64_le(data, at + 4)?,
        });
    }
    Some(out)
}

pub fn decode_wish(data: &[u8]) -> Option<WishEntryOut> {
    let counts = read_u32_le(data, 0)?;
    if (counts & 4096) == 0 {
        return None;
    }
    let at = 28
        + ((counts & 63) as usize) * 8
        + watch_count(counts) * 21
        + (((counts >> 8) & 15) as usize) * 12;
    let raw_kind = *data.get(at)? & 63;
    if raw_kind == URGENCY_ONLY {
        return None;
    }
    Some(WishEntryOut {
        kind: if raw_kind == 63 { 255 } else { raw_kind },
        amount: read_f64_le(data, at + 1)?,
        price: read_f64_le(data, at + 9)?,
    })
}

pub fn decode_urgency(data: &[u8]) -> u32 {
    let Some(counts) = read_u32_le(data, 0) else {
        return 0;
    };
    if (counts & 4096) == 0 {
        return 0;
    }
    let at = 28
        + ((counts & 63) as usize) * 8
        + watch_count(counts) * 21
        + (((counts >> 8) & 15) as usize) * 12;
    data.get(at).map_or(0, |&b| u32::from(b >> 6))
}

pub fn decode_clan(data: &[u8]) -> Option<ClanOut> {
    let counts = read_u32_le(data, 0)?;
    if (counts & 8192) == 0 {
        return None;
    }
    let at = 28
        + ((counts & 63) as usize) * 8
        + watch_count(counts) * 21
        + (((counts >> 8) & 15) as usize) * 12
        + if (counts & 4096) != 0 { 17 } else { 0 };
    let horizon_hours = read_f64_le(data, at)?;
    let hunt_per_hour = read_f64_le(data, at + 8)?;
    let item_id = read_f64_le(data, at + 16)?;
    let value_hours = read_f64_le(data, at + 24)?;
    let plan = if item_id != 0.0 && !item_id.is_nan() {
        Some(ClanPlanOut {
            item_id,
            value_hours,
        })
    } else {
        None
    };
    Some(ClanOut {
        horizon_hours,
        hunt_per_hour,
        plan,
    })
}

pub fn decode_shot_json(data: &[u8], stale_or_held: bool) -> Result<Option<String>, String> {
    if stale_or_held {
        return Ok(None);
    }
    let counts = read_u32_le(data, 0).ok_or_else(|| "invalid compact card header".to_string())?;
    if (counts & SHOT) == 0 {
        return Ok(None);
    }
    let at = shot_offset(counts);
    let len = usize::from(
        read_u16_le(data, at).ok_or_else(|| "invalid compact card shot length".to_string())?,
    );
    let end = at
        .checked_add(2)
        .and_then(|v| v.checked_add(len))
        .ok_or_else(|| "invalid compact card shot range".to_string())?;
    let slice = data
        .get(at + 2..end)
        .ok_or_else(|| "invalid compact card shot range".to_string())?;
    let s = std::str::from_utf8(slice)
        .map_err(|_| "invalid compact card shot UTF-8".to_string())?;
    Ok(Some(s.to_string()))
}

#[derive(Debug, Clone)]
pub struct ActivityJsonOut {
    pub json: String,
    pub weapon_bridge: bool,
}

pub fn decode_activity_json(data: &[u8]) -> Result<Option<ActivityJsonOut>, String> {
    let counts = read_u32_le(data, 0).ok_or_else(|| "invalid compact card header".to_string())?;
    let mut at = shot_offset(counts);
    if (counts & SHOT) != 0 {
        let len = usize::from(
            read_u16_le(data, at).ok_or_else(|| "invalid compact card shot length".to_string())?,
        );
        at = at
            .checked_add(2 + len)
            .ok_or_else(|| "invalid compact card shot range".to_string())?;
    }
    if at > data.len() {
        return Err("invalid compact card activity offset".to_string());
    }
    if at == data.len() {
        return Ok(None);
    }
    let json = std::str::from_utf8(&data[at..])
        .map_err(|_| "invalid compact card activity UTF-8".to_string())?
        .to_string();
    Ok(Some(ActivityJsonOut {
        json,
        weapon_bridge: (counts & WEAPON_BRIDGE) != 0,
    }))
}

/// Validates binary header bits, flags, section ranges, and UTF-8 payloads of a card buffer.
pub fn validate_card_header_and_ranges(data: &[u8]) -> bool {
    if data.len() < 28 || data.len() > DECISION_MAX_BYTES {
        return false;
    }
    let Some(counts) = read_u32_le(data, 0) else {
        return false;
    };
    let Some(flags) = read_u32_le(data, 24) else {
        return false;
    };
    if (counts & !131_071) != 0 || (counts & 63) > 40 || ((counts >> 8) & 15) > 8 || flags != 0 {
        return false;
    }
    let mut at = shot_offset(counts);
    if at > data.len() {
        return false;
    }
    if (counts & SHOT) != 0 {
        let Some(len) = read_u16_le(data, at) else {
            return false;
        };
        let end = at + 2 + usize::from(len);
        if end > data.len() || std::str::from_utf8(&data[at + 2..end]).is_err() {
            return false;
        }
        at = end;
    }
    if at < data.len() && std::str::from_utf8(&data[at..]).is_err() {
        return false;
    }
    true
}

#[inline]
pub fn personal_usefulness(
    value: f64,
    char_id_str: &str,
    item_id_str: &str,
    understanding: f64,
    enabled: bool,
) -> f64 {
    if enabled {
        let r = tendency_roll_usefulness(char_id_str, item_id_str);
        value * (1.0 + (1.0 - understanding) * (2.0 * r - 1.0))
    } else {
        value
    }
}

pub fn prepared_card_worth(
    data: &[u8],
    id: f64,
    money_price: f64,
    char_id_str: &str,
    id_str: &str,
    understanding: f64,
    enabled: bool,
) -> f64 {
    if data.len() < 28 || data.len() > DECISION_MAX_BYTES || !(money_price > 0.0) {
        return f64::NAN;
    }
    let Some(flags) = read_u32_le(data, 24) else {
        return f64::NAN;
    };
    if (flags & 1) != 0 {
        return f64::NAN;
    }
    let Some(counts) = read_u32_le(data, 0) else {
        return f64::NAN;
    };
    let count = (counts & 63) as usize;
    let w = watch_count(counts);
    let watch_base = 28 + count * 8;
    if watch_base + w * 21 > data.len() {
        return f64::NAN;
    }
    for row in 0..w {
        let at = watch_base + row * 21;
        let row_id = f64::from(read_u32_le(data, at).unwrap_or(0));
        if row_id == id && data[at + 20] == SHOT_RECIPE_WATCH {
            return read_f64_le(data, at + 12).unwrap_or(f64::NAN);
        }
    }
    for n in 0..count {
        let at = 28 + n * 8;
        let pair_id = f64::from(f32::from_le_bytes([
            data[at],
            data[at + 1],
            data[at + 2],
            data[at + 3],
        ]));
        if pair_id == id {
            let pair_val = f64::from(f32::from_le_bytes([
                data[at + 4],
                data[at + 5],
                data[at + 6],
                data[at + 7],
            ]));
            return personal_usefulness(pair_val, char_id_str, id_str, understanding, enabled)
                / money_price;
        }
    }
    f64::NAN
}

#[derive(Debug, Clone, PartialEq)]
pub enum UsefulnessVersion {
    Null,
    None,
    Hash(f64),
}

pub fn usefulness_version(has_decision: bool, stale: bool, data: Option<&[u8]>) -> UsefulnessVersion {
    if !has_decision {
        return UsefulnessVersion::Null;
    }
    let Some(data) = data else {
        return UsefulnessVersion::None;
    };
    if stale || data.len() < 28 || data.len() > DECISION_MAX_BYTES {
        return UsefulnessVersion::None;
    }
    let counts = read_u32_le(data, 0).unwrap_or(0);
    let count = (counts & 63) as usize;
    let Some(watch) = decode_watch(data) else {
        return UsefulnessVersion::None;
    };
    let mut text = String::with_capacity(count * 16 + 64);
    for i in 0..(count * 2) {
        if i > 0 {
            text.push(',');
        }
        let at = 28 + i * 4;
        let v = f64::from(f32::from_le_bytes([
            data[at],
            data[at + 1],
            data[at + 2],
            data[at + 3],
        ]));
        text.push_str(&format_js_f64(v));
    }
    let mut first_cert = true;
    for row in watch {
        if row.kind_code == SHOT_RECIPE_WATCH {
            if first_cert {
                text.push('|');
                first_cert = false;
            } else {
                text.push(',');
            }
            text.push_str(&row.item_id.to_string());
            text.push(':');
            text.push_str(&format_js_f64(row.worth));
        }
    }
    let hi = f64::from(fnv1a32_str(&text, 0x811c_9dc5));
    let lo = f64::from(fnv1a32_str(&text, 0x9e37_79b9) & 0x001f_ffff);
    UsefulnessVersion::Hash(hi * 2_097_152.0 + lo)
}

// ---------------------------------------------------------------------------
// 2. ColdEconomyPlan (`cold_econ_plan_*`)
// ---------------------------------------------------------------------------

#[inline]
pub fn sell_sigma(known_sigma: f64, belief_sigma: f64) -> f64 {
    let sigma = if known_sigma > 0.0 {
        known_sigma
    } else {
        belief_sigma
    };
    if sigma.is_finite() && sigma > 0.0 {
        let scaled = js_round(sigma * 1e4);
        if scaled > 1.0 {
            scaled
        } else {
            1.0
        }
    } else {
        0.0
    }
}

#[derive(Debug, Clone)]
pub struct BuyBatchRowIn {
    pub survival_cost: f64,
    pub purchase_cap: f64,
}

#[derive(Debug, Clone)]
pub struct BuyBatchOut {
    pub limit: usize,
    pub buy_kit: Vec<f64>,
    pub has_buy_kit: bool,
    /// `f64::NAN` represents `null` in JS.
    pub buy_caps: Vec<f64>,
    pub has_buy_caps: bool,
}

pub fn buy_batch(buy_wants: f64, rows: &[BuyBatchRowIn]) -> BuyBatchOut {
    let cap = if buy_wants.is_nan() || buy_wants <= 0.0 {
        0
    } else if !buy_wants.is_finite() {
        rows.len()
    } else {
        (buy_wants.floor() as usize).min(rows.len())
    };
    let mut buy_kit = Vec::with_capacity(cap);
    let mut has_buy_kit = false;
    let mut buy_caps = Vec::with_capacity(cap);
    let mut has_buy_caps = false;
    for row in rows.iter().take(cap) {
        let kit = if row.survival_cost.is_nan() || row.survival_cost == 0.0 {
            0.0
        } else {
            has_buy_kit = true;
            row.survival_cost
        };
        buy_kit.push(kit);
        if row.purchase_cap.is_finite() {
            has_buy_caps = true;
            buy_caps.push(row.purchase_cap.floor());
        } else {
            buy_caps.push(f64::NAN);
        }
    }
    BuyBatchOut {
        limit: cap,
        buy_kit,
        has_buy_kit,
        buy_caps,
        has_buy_caps,
    }
}

#[derive(Debug, Clone)]
pub struct OwnBoardLineIn {
    pub store_type: f64,
    pub self_id: f64,
    pub enchant: f64,
    pub count: f64,
    pub price: f64,
    pub town: Option<String>,
    pub is_shop: bool,
}

#[derive(Debug, Clone)]
pub struct SellListingIn {
    pub self_id: f64,
    pub enchant: f64,
    pub count: f64,
    pub price: f64,
    pub chosen_town: Option<String>,
    pub sigma: f64,
}

#[derive(Debug, Clone)]
pub struct SellRowOut {
    pub listing_idx: u32,
    pub self_id: f64,
    pub count: f64,
    pub price: f64,
    pub town: String,
    pub enchant: f64,
    pub sigma: f64,
}

#[derive(Debug, Clone)]
pub struct SellWithdrawOut {
    pub sell: Vec<SellRowOut>,
    pub withdraw_indices: Vec<u32>,
    pub showcase_rows: u32,
    pub showcase_changed: bool,
    pub shop: Option<String>,
}

pub fn build_sell_and_withdraw(
    listings: &[SellListingIn],
    all_listing_keys: &[(f64, f64)],
    own_lines: &[OwnBoardLineIn],
    shop_town: Option<&str>,
    publish_shop: bool,
) -> SellWithdrawOut {
    let mut sell = Vec::new();
    let mut showcase_rows: u32 = 0;
    let mut pushed_showcase_rows: u32 = 0;
    let mut showcase_changed = false;
    let sell_type = 1.0;

    for (at, row) in listings.iter().take(8).enumerate() {
        let showcase = publish_shop && at < 3;
        let enchant = if row.enchant.is_nan() || row.enchant == 0.0 {
            0.0
        } else {
            row.enchant
        };
        let town_opt = if showcase {
            shop_town.map(str::to_string)
        } else {
            own_lines
                .iter()
                .find(|line| {
                    line.store_type == sell_type
                        && line.self_id == row.self_id
                        && norm_zero(line.enchant) == norm_zero(enchant)
                })
                .and_then(|line| line.town.clone())
                .or_else(|| {
                    if at < 3 {
                        shop_town.map(str::to_string)
                    } else {
                        row.chosen_town.clone()
                    }
                })
        };
        let unchanged = own_lines.iter().any(|line| {
            line.store_type == sell_type
                && line.self_id == row.self_id
                && norm_zero(line.enchant) == norm_zero(enchant)
                && line.count == row.count
                && line.price == row.price
                && line.town.as_deref() == town_opt.as_deref()
                && (!publish_shop || (if showcase { line.is_shop } else { !line.is_shop }))
        });
        if showcase {
            showcase_rows += 1;
            showcase_changed |= !unchanged;
        }
        if let Some(town) = town_opt.filter(|t| !t.is_empty()) {
            if showcase || !unchanged {
                if showcase {
                    pushed_showcase_rows += 1;
                }
                sell.push(SellRowOut {
                    listing_idx: at as u32,
                    self_id: row.self_id,
                    count: row.count,
                    price: row.price,
                    town,
                    enchant,
                    sigma: row.sigma,
                });
            }
        }
    }
    if !showcase_changed && pushed_showcase_rows > 0 {
        let drop_n = (pushed_showcase_rows as usize).min(sell.len());
        sell.drain(0..drop_n);
    }

    let listed: HashSet<(u64, u64)> = all_listing_keys
        .iter()
        .map(|&(id, enc)| (f64_key(id), f64_key(norm_zero(enc))))
        .collect();
    let withdraw_indices: Vec<u32> = own_lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            line.store_type == sell_type
                && !listed.contains(&(f64_key(line.self_id), f64_key(norm_zero(line.enchant))))
        })
        .take(8)
        .map(|(idx, _)| idx as u32)
        .collect();

    SellWithdrawOut {
        sell,
        withdraw_indices,
        showcase_rows,
        showcase_changed,
        shop: if showcase_changed {
            shop_town.map(str::to_string)
        } else {
            None
        },
    }
}

#[derive(Debug, Clone)]
pub struct BuyShopPolicyOut {
    pub buy_shop: u32,
    pub delete_shop: bool,
}

pub fn plan_buy_shop_policy(
    goal_type: Option<&str>,
    served: bool,
    own_has_active_buy: bool,
    lines_len: u32,
    own_has_buy_shop: bool,
) -> BuyShopPolicyOut {
    let buy_shop = match goal_type {
        Some("upgrade_gear" | "buy_craft_material") => 3,
        Some("sell_inventory") => 1,
        _ => 0,
    };
    let bidding = if served {
        own_has_active_buy
    } else {
        lines_len > 0
    };
    let delete_shop = (buy_shop == 3 && bidding) || (own_has_buy_shop && buy_shop != 1);
    BuyShopPolicyOut {
        buy_shop,
        delete_shop,
    }
}

#[derive(Debug, Clone)]
pub struct UnpreparedOut {
    pub defer_flag: bool,
    pub diag_reason: &'static str,
}

pub fn plan_unprepared(
    intent_pending: bool,
    has_null_buy_ad: bool,
    incoming_pending: bool,
) -> Option<UnpreparedOut> {
    if !intent_pending {
        if has_null_buy_ad {
            Some(UnpreparedOut {
                defer_flag: false,
                diag_reason: "buy_error",
            })
        } else {
            None
        }
    } else if incoming_pending {
        Some(UnpreparedOut {
            defer_flag: true,
            diag_reason: "intent_incoming",
        })
    } else {
        Some(UnpreparedOut {
            defer_flag: false,
            diag_reason: "intent_root",
        })
    }
}

#[inline]
pub fn plan_can_act_state(
    intent_pending: bool,
    activity: Option<&str>,
    trade_meeting: bool,
    incoming_pending: bool,
) -> bool {
    !intent_pending
        && !matches!(
            activity,
            Some("dead" | "resting" | "traveling" | "crafting")
        )
        && !trade_meeting
        && !incoming_pending
}

// ---------------------------------------------------------------------------
// 3. ColdOccupationSources (`occ_src_*`)
// ---------------------------------------------------------------------------

pub fn validate_prepare_inputs(
    has_board: bool,
    has_money: bool,
    hour_adena: f64,
    money_price: f64,
) -> Option<&'static str> {
    if !has_board {
        Some("no_board")
    } else if !has_money {
        Some("no_money_packet")
    } else if !(hour_adena > 0.0) {
        Some("no_hour_value")
    } else if !(money_price > 0.0) {
        Some("no_money_price")
    } else {
        None
    }
}

#[inline]
pub fn is_unknown_clan_craft_plan(
    status: Option<&str>,
    strategy: Option<&str>,
    clan_id: f64,
    recipe_id: f64,
) -> bool {
    matches!(
        status,
        Some("active" | "component_ready" | "ready_to_craft")
    ) && strategy == Some("craft")
        && clan_id != 0.0
        && !clan_id.is_nan()
        && recipe_id != 0.0
        && !recipe_id.is_nan()
}

#[derive(Debug, Clone)]
pub struct OwnerSellLineIn {
    pub store_type: f64,
    pub custody_policy: f64,
    pub self_id: f64,
    pub count: f64,
}

#[derive(Debug, Clone)]
pub struct ExitStockSummaryOut {
    pub reserve: f64,
    pub existing: f64,
}

pub fn exit_stock_summary(
    stock_item_id: f64,
    product_id: f64,
    stock_target: f64,
    inv_amount: f64,
    incoming_amount: f64,
    own_count: f64,
    owner_lines: &[OwnerSellLineIn],
) -> ExitStockSummaryOut {
    let inv = if inv_amount.is_nan() || inv_amount == 0.0 {
        0.0
    } else {
        inv_amount
    };
    let inc = if incoming_amount.is_nan() || incoming_amount == 0.0 {
        0.0
    } else {
        incoming_amount
    };
    let reserve = if stock_item_id == product_id {
        let tgt = if stock_target.is_nan() || stock_target == 0.0 {
            0.0
        } else {
            stock_target
        };
        js_max(0.0, tgt - inv - inc)
    } else {
        0.0
    };
    let own = if own_count.is_nan() || own_count == 0.0 {
        0.0
    } else {
        own_count
    };
    let mut owner_sum = 0.0;
    for line in owner_lines {
        if line.store_type == 1.0 && line.custody_policy != 1.0 && line.self_id == product_id {
            owner_sum += line.count;
        }
    }
    ExitStockSummaryOut {
        reserve,
        existing: own + inc + owner_sum,
    }
}

pub fn collect_other_towns(
    here: Option<&str>,
    board_towns: &[(f64, Option<String>)],
    npc_towns: &[Option<String>],
) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for (custody_policy, town_opt) in board_towns {
        if *custody_policy != 1.0 {
            if let Some(town) = town_opt.as_deref() {
                if !town.is_empty() && Some(town) != here && seen.insert(town.to_string()) {
                    out.push(town.to_string());
                }
            }
        }
    }
    for town_opt in npc_towns {
        if let Some(town) = town_opt.as_deref() {
            if !town.is_empty() && Some(town) != here && seen.insert(town.to_string()) {
                out.push(town.to_string());
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 4. EconomyRestartDecision (`econ_restart_*`)
// ---------------------------------------------------------------------------

pub fn restart_card_data(value: &str, max_bytes: f64) -> Option<Vec<u8>> {
    let bytes = from_base64_canonical(value, max_bytes)?;
    if bytes.len() >= 28 && (bytes.len() as f64) <= max_bytes {
        Some(bytes)
    } else {
        None
    }
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str(r#"\""#),
            '\\' => out.push_str(r#"\\"#),
            '\x08' => out.push_str(r#"\b"#),
            '\x0c' => out.push_str(r#"\f"#),
            '\n' => out.push_str(r#"\n"#),
            '\r' => out.push_str(r#"\r"#),
            '\t' => out.push_str(r#"\t"#),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_json_f64_or_null(out: &mut String, v: f64) {
    if v.is_finite() {
        out.push_str(&format_js_f64(v));
    } else {
        out.push_str("null");
    }
}

#[allow(clippy::too_many_arguments)]
pub fn restart_pack_plain(
    decision_seq: f64,
    activity_leaf: f64,
    focus: Option<&str>,
    activity: Option<&str>,
    mp: f64,
    character_id: f64,
    card_data: &[u8],
    event_proof: &[u8],
    baseline_identity: &str,
) -> Option<Vec<u8>> {
    let id_bytes = parse_hex_32(baseline_identity)?;
    if event_proof.is_empty() || card_data.len() > 65535 {
        return None;
    }
    let mut meta = String::with_capacity(96);
    meta.push('[');
    push_json_f64_or_null(&mut meta, decision_seq);
    meta.push(',');
    push_json_f64_or_null(&mut meta, activity_leaf);
    meta.push(',');
    match focus {
        Some(s) => push_json_str(&mut meta, s),
        None => meta.push_str("null"),
    }
    meta.push(',');
    match activity {
        Some(s) => push_json_str(&mut meta, s),
        None => meta.push_str("null"),
    }
    meta.push(',');
    push_json_f64_or_null(&mut meta, mp);
    meta.push(',');
    push_json_f64_or_null(&mut meta, character_id);
    meta.push(']');

    let meta_bytes = meta.as_bytes();
    if meta_bytes.len() > 65535 {
        return None;
    }
    let size = 36 + meta_bytes.len() + card_data.len() + event_proof.len();
    if size > RESTART_MAX_PLAIN_BYTES {
        return None;
    }
    let mut plain = Vec::with_capacity(size);
    plain.extend_from_slice(&(meta_bytes.len() as u16).to_le_bytes());
    plain.extend_from_slice(&(card_data.len() as u16).to_le_bytes());
    plain.extend_from_slice(&id_bytes);
    plain.extend_from_slice(meta_bytes);
    plain.extend_from_slice(card_data);
    plain.extend_from_slice(event_proof);
    Some(plain)
}

#[inline]
const fn decimal_digits(mut n: u32) -> usize {
    let mut d = 1;
    while n >= 10 {
        n /= 10;
        d += 1;
    }
    d
}

/// Checks byte length of `{"wishAdvisory":[<RESTART_VERSION>,"<b64>"]}` <= `RESTART_MAX_BYTES`.
#[inline]
pub fn restart_wire_fits(b64: &str) -> bool {
    const OVERHEAD: usize = br#"{"wishAdvisory":[,""]}"#.len() + decimal_digits(RESTART_VERSION);
    OVERHEAD + b64.len() <= RESTART_MAX_BYTES
}

pub fn restart_decode_b64(version: f64, b64: &str) -> Option<Vec<u8>> {
    if version != f64::from(RESTART_VERSION)
        || b64.len() > RESTART_MAX_BYTES
        || !restart_wire_fits(b64)
    {
        return None;
    }
    from_base64_canonical(b64, RESTART_MAX_BYTES as f64)
}

#[derive(Debug, Clone)]
pub struct RestartUnpacked {
    pub data: Vec<u8>,
    pub decision_seq: f64,
    pub activity_leaf: f64,
    pub focus: Option<String>,
    pub activity: String,
    pub mp: f64,
    pub event_proof: Vec<u8>,
    pub character_id: f64,
}

struct JsonCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonCursor<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Option<()> {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&expected) {
            self.pos += 1;
            Some(())
        } else {
            None
        }
    }

    fn parse_null(&mut self) -> Option<()> {
        self.skip_ws();
        if self.bytes.get(self.pos..self.pos + 4) == Some(b"null") {
            self.pos += 4;
            Some(())
        } else {
            None
        }
    }

    fn parse_f64(&mut self) -> Option<f64> {
        self.skip_ws();
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        match self.bytes.get(self.pos)? {
            b'0' => {
                self.pos += 1;
                if matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    return None;
                }
            }
            b'1'..=b'9' => {
                self.pos += 1;
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        let val = s.parse::<f64>().ok()?;
        if val.is_finite() {
            Some(val)
        } else {
            None
        }
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        let slice = self.bytes.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        let mut acc = 0u16;
        for &b in slice {
            let v = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return None,
            };
            acc = (acc << 4) | u16::from(v);
        }
        Some(acc)
    }

    fn parse_string(&mut self) -> Option<String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Some(out);
            }
            if b < 0x20 {
                return None;
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self.bytes.get(self.pos)?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let u1 = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&u1) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(br"\u") {
                                return None;
                            }
                            self.pos += 2;
                            let u2 = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&u2) {
                                return None;
                            }
                            let cp = 0x10000
                                + ((u32::from(u1) - 0xD800) << 10)
                                + (u32::from(u2) - 0xDC00);
                            out.push(char::from_u32(cp)?);
                        } else if (0xDC00..=0xDFFF).contains(&u1) {
                            return None;
                        } else {
                            out.push(char::from_u32(u32::from(u1))?);
                        }
                    }
                    _ => return None,
                }
            } else {
                let s = std::str::from_utf8(&self.bytes[self.pos..]).ok()?;
                let ch = s.chars().next()?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        None
    }
}

fn parse_restart_metadata(raw: &[u8]) -> Option<(f64, f64, Option<String>, String, f64, f64)> {
    let text = std::str::from_utf8(raw).ok()?;
    let mut cur = JsonCursor {
        bytes: text.as_bytes(),
        pos: 0,
    };
    cur.expect_byte(b'[')?;
    let seq = cur.parse_f64()?;
    cur.expect_byte(b',')?;
    let leaf = cur.parse_f64()?;
    cur.expect_byte(b',')?;
    cur.skip_ws();
    let focus = if cur.bytes.get(cur.pos) == Some(&b'n') {
        cur.parse_null()?;
        None
    } else {
        Some(cur.parse_string()?)
    };
    cur.expect_byte(b',')?;
    let activity = cur.parse_string()?;
    cur.expect_byte(b',')?;
    let mp = cur.parse_f64()?;
    cur.expect_byte(b',')?;
    let char_id = cur.parse_f64()?;
    cur.expect_byte(b']')?;
    cur.skip_ws();
    if cur.pos != cur.bytes.len() {
        return None;
    }
    Some((seq, leaf, focus, activity, mp, char_id))
}

pub fn restart_unpack_plain(
    plain: &[u8],
    timestamp: f64,
    max_card_bytes: f64,
    character_id: f64,
    baseline_at: f64,
    baseline_identity: &str,
) -> Option<RestartUnpacked> {
    let expected_id = parse_hex_32(baseline_identity)?;
    if plain.len() < 36 || plain[4..36] != expected_id {
        return None;
    }
    let metadata_size = usize::from(u16::from_le_bytes([plain[0], plain[1]]));
    let card_size = usize::from(u16::from_le_bytes([plain[2], plain[3]]));
    let card_at = 36 + metadata_size;
    if card_size < 28
        || (card_size as f64) > max_card_bytes
        || card_at + card_size >= plain.len()
    {
        return None;
    }
    let (seq, leaf, focus, activity, mp, row_char_id) =
        parse_restart_metadata(&plain[36..card_at])?;
    if !is_safe_nonneg_int(seq)
        || !is_safe_nonneg_int(leaf)
        || leaf > f64::from(u32::MAX)
        || focus
            .as_deref()
            .is_some_and(|s| s.encode_utf16().count() > 128)
        || !mp.is_finite()
        || !is_safe_pos_int(row_char_id)
        || row_char_id != character_id
    {
        return None;
    }
    if !baseline_at.is_finite() || !timestamp.is_finite() || timestamp < baseline_at {
        return None;
    }
    Some(RestartUnpacked {
        data: plain[card_at..card_at + card_size].to_vec(),
        decision_seq: seq,
        activity_leaf: leaf,
        focus,
        activity,
        mp,
        event_proof: plain[card_at + card_size..].to_vec(),
        character_id: row_char_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_code_and_kind_for_roundtrip() {
        assert_eq!(kind_code(None), 0);
        assert_eq!(kind_code(Some("improvement")), 1);
        assert_eq!(kind_code(Some("book")), 2);
        assert_eq!(kind_code(Some("resale")), 3);
        assert_eq!(kind_code(Some("shots")), 4);
        assert_eq!(kind_code(Some("potions")), 5);
        assert_eq!(kind_code(Some("other")), 255);

        assert_eq!(kind_for(0), None);
        assert_eq!(kind_for(1), Some("improvement"));
        assert_eq!(kind_for(3), Some("resale"));
        assert_eq!(kind_for(SHOT_RECIPE_WATCH), Some("resale"));
        assert_eq!(kind_for(255), None);
    }

    #[test]
    fn fnv1a_and_tendency_roll_deterministic() {
        assert_eq!(fnv1a32_str("", 0x811c_9dc5), 0x811c_9dc5);
        assert_eq!(fnv1a32_str("abc", 0x811c_9dc5), 0x1a47_e90b);
        let r1 = tendency_roll_usefulness("900001", "1835");
        let r2 = tendency_roll_usefulness("900001", "1835");
        assert_eq!(r1, r2);
        assert!((0.0..1.0).contains(&r1));
        assert_ne!(r1, tendency_roll_usefulness("900001", "1864"));
    }

    #[test]
    fn js_number_formatting_and_uint32() {
        assert_eq!(format_js_f64(0.0), "0");
        assert_eq!(format_js_f64(-0.0), "0");
        assert_eq!(format_js_f64(f64::NAN), "NaN");
        assert_eq!(format_js_f64(f64::INFINITY), "Infinity");
        assert_eq!(format_js_f64(1e-6), "0.000001");
        assert_eq!(format_js_f64(1e-7), "1e-7");
        assert_eq!(format_js_f64(1e20), "100000000000000000000");
        assert_eq!(format_js_f64(1e21), "1e+21");
        assert_eq!(js_to_uint32(-1.0), u32::MAX);
        assert_eq!(js_to_uint32(f64::NAN), 0);
        assert_eq!(js_to_uint32(42.9), 42);
    }

    #[test]
    fn capture_pack_decode_and_card_with_shot_roundtrip() {
        let activity = br#"["hunting","spot_1",null,null,"spot_1",0,0,0]"#;
        let data = capture_pack(&CapturePackInput {
            echo_json_len: 12,
            updated_at: 12345.0,
            risk_weight: 0.25,
            input_key: "key_1",
            urgent_present: true,
            urgent_key: Some("stock:shots"),
            wish_present: true,
            wish_kind_present: true,
            wish_kind: Some("shots"),
            wish_amount: 500.0,
            wish_price: 5000.0,
            projection_pairs: &[(1864.0, 2.0), (1865.0, 5.0), (f64::NAN, 10.0)],
            demand_pairs: &[(1864.0, 9.0)],
            watch_list: &[CaptureWatchIn {
                item_id: 1835.0,
                amount: 10.0,
                worth: 12.0,
                value_hours: 20.0,
                kind_present: true,
                kind: Some("resale".to_string()),
                shot_recipe_investment: true,
            }],
            missing_pairs: &[(1864.0, 4.0), (1864.0, 7.0), (1866.0, 3.0)],
            filled_pairs: &[(1866.0, 5.0)],
            clan: Some(&ClanRowIn {
                horizon_hours: 12.0,
                hunt_per_hour: 1000.0,
                item_id: 79.0,
                value_hours: 4.5,
            }),
            shot_json: None,
            activity_bytes: activity,
            weapon_bridge: true,
            max_shot_payload_bytes: 80,
        });
        assert!(validate_card_header_and_ranges(&data));
        assert_eq!(decode_urgency(&data), u32::from(URGENCY_SHOTS));
        let wish = decode_wish(&data).unwrap();
        assert_eq!(wish.kind, 4);
        assert_eq!(wish.amount, 500.0);
        let mats = decode_materials(&data).unwrap();
        assert_eq!(mats.len(), 1);
        assert_eq!(mats[0].item_id, 1864);
        assert_eq!(mats[0].amount, 7.0);
        let clan = decode_clan(&data).unwrap();
        assert_eq!(clan.plan.unwrap().item_id, 79.0);
        let act = decode_activity_json(&data).unwrap().unwrap();
        assert!(act.weapon_bridge);
        assert_eq!(act.json.as_bytes(), activity);

        // Prepared card worth hits certified SHOT_RECIPE_WATCH first
        let cert_worth = prepared_card_worth(&data, 1835.0, 0.001, "1", "1835", 0.3, true);
        assert_eq!(cert_worth, 12.0);
        // Demand entry 1864 has usefulness 9.0
        let u_worth = prepared_card_worth(&data, 1864.0, 0.5, "1", "1864", 0.3, false);
        assert_eq!(u_worth, 18.0);
        assert!(prepared_card_worth(&data, 99999.0, 0.5, "1", "99999", 0.3, false).is_nan());

        // Add shot and then strip shot, preserving WEAPON_BRIDGE bit
        let with_shot = card_with_shot(&data, 12, Some(r#"{"craft":1}"#), 80).unwrap();
        assert_eq!(
            decode_shot_json(&with_shot, false).unwrap().as_deref(),
            Some(r#"{"craft":1}"#)
        );
        assert_eq!(decode_shot_json(&with_shot, true), Ok(None));
        assert!(decode_activity_json(&with_shot).unwrap().unwrap().weapon_bridge);

        let stripped = card_with_shot(&with_shot, 12, None, 80).unwrap();
        assert_eq!(same_economic_output(&data, &stripped), Some(true));
        assert_eq!(same_economic_output(&data, &with_shot), Some(false));
        assert_eq!(decode_shot_json(&stripped, false), Ok(None));

        // Corrupt UTF-8 in activity and shot slices is rejected by decoders and validator
        let mut bad_act = stripped.clone();
        *bad_act.last_mut().unwrap() = 0xFF;
        assert!(!validate_card_header_and_ranges(&bad_act));
        assert!(decode_activity_json(&bad_act).is_err());

        let mut bad_shot = with_shot.clone();
        let shot_at = shot_offset(u32::from_le_bytes([
            bad_shot[0],
            bad_shot[1],
            bad_shot[2],
            bad_shot[3],
        ]));
        bad_shot[shot_at + 2] = 0xFF;
        assert!(!validate_card_header_and_ranges(&bad_shot));
        assert!(decode_shot_json(&bad_shot, false).is_err());

        // Truncated/out-of-bounds card throws Err rather than Ok(None); absent activity returns Ok(None)
        let trunc = &with_shot[..shot_at + 3];
        assert!(decode_shot_json(trunc, false).is_err());
        assert!(decode_activity_json(trunc).is_err());
        let empty_act = capture_pack(&CapturePackInput {
            echo_json_len: 12,
            updated_at: 12345.0,
            risk_weight: 0.0,
            input_key: "key_empty",
            urgent_present: true,
            urgent_key: None,
            wish_present: false,
            wish_kind_present: false,
            wish_kind: None,
            wish_amount: 0.0,
            wish_price: 0.0,
            projection_pairs: &[],
            demand_pairs: &[],
            watch_list: &[],
            missing_pairs: &[],
            filled_pairs: &[],
            clan: None,
            shot_json: None,
            activity_bytes: &[],
            weapon_bridge: false,
            max_shot_payload_bytes: 80,
        });
        assert_eq!(decode_urgency(&empty_act), u32::from(URGENCY_STAGE));
        assert!(decode_activity_json(&empty_act).unwrap().is_none());

        // Usefulness version is deterministic and returns None/Null appropriately
        assert_eq!(usefulness_version(false, false, None), UsefulnessVersion::Null);
        assert_eq!(usefulness_version(true, true, Some(&data)), UsefulnessVersion::None);
        match usefulness_version(true, false, Some(&data)) {
            UsefulnessVersion::Hash(h) => assert!(h > 0.0),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn sell_and_withdraw_showcase_rollback_and_buy_batch() {
        let listings = vec![
            SellListingIn {
                self_id: 1864.0,
                enchant: 0.0,
                count: 5.0,
                price: 100.0,
                chosen_town: Some("Giran".to_string()),
                sigma: 12.0,
            },
            SellListingIn {
                self_id: 1865.0,
                enchant: 0.0,
                count: 2.0,
                price: 200.0,
                chosen_town: Some("Giran".to_string()),
                sigma: 0.0,
            },
        ];
        // Unchanged existing shop lines for both showcase items
        let own = vec![
            OwnBoardLineIn {
                store_type: 1.0,
                self_id: 1864.0,
                enchant: 0.0,
                count: 5.0,
                price: 100.0,
                town: Some("Giran".to_string()),
                is_shop: true,
            },
            OwnBoardLineIn {
                store_type: 1.0,
                self_id: 1865.0,
                enchant: 0.0,
                count: 2.0,
                price: 200.0,
                town: Some("Giran".to_string()),
                is_shop: true,
            },
            OwnBoardLineIn {
                store_type: 1.0,
                self_id: 9999.0,
                enchant: 0.0,
                count: 1.0,
                price: 50.0,
                town: Some("Giran".to_string()),
                is_shop: false,
            },
        ];
        let res = build_sell_and_withdraw(
            &listings,
            &[(1864.0, 0.0), (1865.0, 0.0)],
            &own,
            Some("Giran"),
            true,
        );
        assert!(!res.showcase_changed);
        assert_eq!(res.showcase_rows, 2);
        assert!(res.sell.is_empty());
        assert_eq!(res.shop, None);
        assert_eq!(res.withdraw_indices, vec![2]);

        // Showcase with no shop_town (town_opt = None) never drains non-showcase rows
        let no_town_listings = vec![
            SellListingIn {
                self_id: 1864.0,
                enchant: 0.0,
                count: 5.0,
                price: 100.0,
                chosen_town: None,
                sigma: 0.0,
            },
            SellListingIn {
                self_id: 1865.0,
                enchant: 0.0,
                count: 2.0,
                price: 200.0,
                chosen_town: None,
                sigma: 0.0,
            },
            SellListingIn {
                self_id: 1866.0,
                enchant: 0.0,
                count: 1.0,
                price: 300.0,
                chosen_town: None,
                sigma: 0.0,
            },
            SellListingIn {
                self_id: 1867.0,
                enchant: 0.0,
                count: 3.0,
                price: 400.0,
                chosen_town: Some("Dion".to_string()),
                sigma: 0.0,
            },
        ];
        let no_town_own = vec![
            OwnBoardLineIn {
                store_type: 1.0,
                self_id: 1864.0,
                enchant: 0.0,
                count: 5.0,
                price: 100.0,
                town: None,
                is_shop: true,
            },
            OwnBoardLineIn {
                store_type: 1.0,
                self_id: 1865.0,
                enchant: 0.0,
                count: 2.0,
                price: 200.0,
                town: None,
                is_shop: true,
            },
            OwnBoardLineIn {
                store_type: 1.0,
                self_id: 1866.0,
                enchant: 0.0,
                count: 1.0,
                price: 300.0,
                town: None,
                is_shop: true,
            },
        ];
        let no_town_res = build_sell_and_withdraw(
            &no_town_listings,
            &[(1864.0, 0.0), (1865.0, 0.0), (1866.0, 0.0), (1867.0, 0.0)],
            &no_town_own,
            None,
            true,
        );
        assert!(!no_town_res.showcase_changed);
        assert_eq!(no_town_res.showcase_rows, 3);
        assert_eq!(no_town_res.sell.len(), 1);
        assert_eq!(no_town_res.sell[0].listing_idx, 3);
        assert_eq!(no_town_res.sell[0].town, "Dion");

        let batch = buy_batch(
            2.0,
            &[
                BuyBatchRowIn {
                    survival_cost: 0.0,
                    purchase_cap: 74000.9,
                },
                BuyBatchRowIn {
                    survival_cost: 50.0,
                    purchase_cap: f64::NAN,
                },
                BuyBatchRowIn {
                    survival_cost: 10.0,
                    purchase_cap: 10.0,
                },
            ],
        );
        assert_eq!(batch.limit, 2);
        assert!(batch.has_buy_kit);
        assert!(batch.has_buy_caps);
        assert_eq!(batch.buy_caps[0], 74000.0);
        assert!(batch.buy_caps[1].is_nan());
    }

    #[test]
    fn occupation_sources_and_restart_roundtrip() {
        assert_eq!(
            collect_other_towns(
                Some("Giran"),
                &[
                    (1.0, Some("Dion".to_string())),
                    (0.0, Some("Giran".to_string())),
                    (0.0, Some("Dion".to_string())),
                    (0.0, Some("Gludio".to_string())),
                ],
                &[Some("Dion".to_string()), Some("Oren".to_string())],
            ),
            vec!["Dion", "Gludio", "Oren"]
        );

        let identity = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let card = vec![0u8; 32];
        let proof = vec![1u8, 2, 3, 4];
        let plain = restart_pack_plain(
            5.0,
            12.0,
            Some("item:\"1835\""),
            Some("hunting"),
            100.5,
            900001.0,
            &card,
            &proof,
            identity,
        )
        .unwrap();
        let unpacked =
            restart_unpack_plain(&plain, 2000.0, 800.0, 900001.0, 1000.0, identity).unwrap();
        assert_eq!(unpacked.decision_seq, 5.0);
        assert_eq!(unpacked.activity_leaf, 12.0);
        assert_eq!(unpacked.focus.as_deref(), Some("item:\"1835\""));
        assert_eq!(unpacked.activity, "hunting");
        assert_eq!(unpacked.mp, 100.5);
        assert_eq!(unpacked.data, card);
        assert_eq!(unpacked.event_proof, proof);
        // Wrong characterId or timestamp < baseline_at is rejected
        assert!(restart_unpack_plain(&plain, 2000.0, 800.0, 900002.0, 1000.0, identity).is_none());
        assert!(restart_unpack_plain(&plain, 999.0, 800.0, 900001.0, 1000.0, identity).is_none());
        assert!(restart_wire_fits(&"A".repeat(RESTART_MAX_BYTES - 23)));
        assert!(!restart_wire_fits(&"A".repeat(RESTART_MAX_BYTES - 22)));
    }
}
