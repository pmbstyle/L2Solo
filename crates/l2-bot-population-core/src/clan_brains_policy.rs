//! Pure-safe Rust domain kernels for clan goal candidate generation/ranking,
//! clan brain decision caching/validation, clan title brain state, clan review
//! event indexing/matching, and clan crest Tessera/Monogram generation.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max, js_min, js_round};

// ============================================================================
// Shared JS-parity helpers
// ============================================================================

#[inline]
pub fn f64_key(v: f64) -> u64 {
    if v.is_nan() {
        f64::NAN.to_bits()
    } else if v == 0.0 {
        0.0f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn is_safe_pos_int(v: f64) -> bool {
    v.is_finite() && v > 0.0 && v.fract() == 0.0 && v <= 9_007_199_254_740_991.0
}

#[inline]
fn is_safe_nonneg_int(v: f64) -> bool {
    v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= 9_007_199_254_740_991.0
}

#[inline]
fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[inline]
fn finite_nonzero_or_zero(a: f64, b: f64, c: f64) -> f64 {
    for v in [a, b, c] {
        if v.is_finite() && v != 0.0 {
            return v;
        }
    }
    0.0
}

#[inline]
fn nonneg_ceil(v: f64) -> f64 {
    let c = v.ceil();
    let res = js_max(0.0, c);
    if res == 0.0 {
        0.0
    } else {
        res
    }
}

pub fn js_number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    if x.is_infinite() {
        return if x.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        return format!("{}", x as i64);
    }
    format!("{}", x)
}

#[inline]
fn utf16_cmp(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

const B64_CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(((bytes.len() + 2) / 3) * 4);
    let mut i = 0usize;
    while i + 3 <= bytes.len() {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | (bytes[i + 2] as u32);
        out.push(B64_CHARS[((n >> 18) & 63) as usize] as char);
        out.push(B64_CHARS[((n >> 12) & 63) as usize] as char);
        out.push(B64_CHARS[((n >> 6) & 63) as usize] as char);
        out.push(B64_CHARS[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = bytes.len() - i;
    if rem == 1 {
        let n = (bytes[i] as u32) << 16;
        out.push(B64_CHARS[((n >> 18) & 63) as usize] as char);
        out.push(B64_CHARS[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8);
        out.push(B64_CHARS[((n >> 18) & 63) as usize] as char);
        out.push(B64_CHARS[((n >> 12) & 63) as usize] as char);
        out.push(B64_CHARS[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

// ============================================================================
// 1. CrestGeneration: Monogram & TesseraSampler
// ============================================================================

pub const MONOGRAM_COLORS: &[(&str, [i32; 3])] = &[
    ("gold", [253, 217, 112]),
    ("silver", [222, 232, 244]),
    ("red", [252, 122, 118]),
    ("green", [136, 229, 126]),
    ("blue", [124, 186, 253]),
    ("violet", [209, 157, 246]),
];

const OUTLINE_COLOR: [i32; 3] = [25, 12, 21];

fn lookup_glyph(letter: &str) -> Option<&'static str> {
    match letter {
        "A" => Some("..##.. .####. ##..## ##..## ###### ##..## ##..## ##..##"),
        "B" => Some("#####. ##..## ##..## #####. #####. ##..## ##..## #####."),
        "C" => Some(".##### ##.... ##.... ##.... ##.... ##.... ##.... .#####"),
        "D" => Some("#####. ##..## ##..## ##..## ##..## ##..## ##..## #####."),
        "E" => Some("###### ##.... ##.... #####. #####. ##.... ##.... ######"),
        "F" => Some("###### ##.... ##.... #####. #####. ##.... ##.... ##...."),
        "G" => Some(".##### ##.... ##.... ##.... ##.### ##..## ##..## .#####"),
        "H" => Some("##..## ##..## ##..## ###### ###### ##..## ##..## ##..##"),
        "I" => Some("###### ..##.. ..##.. ..##.. ..##.. ..##.. ..##.. ######"),
        "J" => Some("..#### ....## ....## ....## ....## ##..## ##..## .####."),
        "K" => Some("##..## ##..## ##.##. ####.. ####.. ##.##. ##..## ##..##"),
        "L" => Some("####.... .##..... .##..... .##..... .##..... .##....# .####### ########"),
        "M" => Some("##....## ###..### ######## ##.##.## ##....## ##....## ##....## ##....##"),
        "N" => Some("##...## ###..## ###..## ####.## ##.#### ##..### ##..### ##...##"),
        "O" => Some(".####. ##..## ##..## ##..## ##..## ##..## ##..## .####."),
        "P" => Some("#####. ##..## ##..## #####. #####. ##.... ##.... ##...."),
        "Q" => Some(".#####. ##...## ##...## ##...## ##...## ##.#.## .#####. .....##"),
        "R" => Some("#####. ##..## ##..## #####. ####.. ##.##. ##..## ##..##"),
        "S" => Some(".##### ##.... ##.... .####. .####. ....## ....## #####."),
        "T" => Some("###### ###### ..##.. ..##.. ..##.. ..##.. ..##.. ..##.."),
        "U" => Some("##..## ##..## ##..## ##..## ##..## ##..## ##..## .####."),
        "V" => Some("##....## ##....## ##....## .##..##. .##..##. ..####.. ..####.. ...##..."),
        "W" => Some("##....## ##....## ##....## ##.##.## ##.##.## ######## .##..##. .##..##."),
        "X" => Some("##....## .##..##. ..####.. ...##... ...##... ..####.. .##..##. ##....##"),
        "Y" => Some("##....## .##..##. ..####.. ...##... ...##... ...##... ...##... ...##..."),
        "Z" => Some("###### ###### ...##. ..##.. .##... ##.... ###### ######"),
        _ => None,
    }
}

pub fn monogram_color_names() -> Vec<String> {
    MONOGRAM_COLORS
        .iter()
        .map(|(name, _)| (*name).to_string())
        .collect()
}

pub fn normalize_monogram(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Some(String::new());
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() {
        Some((bytes[0].to_ascii_uppercase() as char).to_string())
    } else {
        None
    }
}

pub fn normalize_monogram_color(value: &str) -> Option<String> {
    if value.is_empty() {
        return Some("gold".to_string());
    }
    if MONOGRAM_COLORS.iter().any(|(name, _)| *name == value) {
        Some(value.to_string())
    } else {
        None
    }
}

fn nearest_token(palette_rgb: &[i32], color: [i32; 3]) -> u32 {
    let mut token = 0u32;
    let mut nearest = f64::INFINITY;
    let entries = palette_rgb.len() / 3;
    for index in 0..entries {
        let base = index * 3;
        let dr = (palette_rgb[base] - color[0]) as f64;
        let dg = (palette_rgb[base + 1] - color[1]) as f64;
        let db = (palette_rgb[base + 2] - color[2]) as f64;
        let distance = dr * dr + dg * dg + db * db;
        if distance < nearest {
            token = index as u32;
            nearest = distance;
        }
    }
    token
}

pub fn monogram_tokens(
    letter: &str,
    palette_rgb: &[i32],
    width: i32,
    height: i32,
    color: &str,
) -> Vec<(i32, u32)> {
    if letter.is_empty() || width <= 0 || height <= 0 {
        return Vec::new();
    }
    let Some(glyph_str) = lookup_glyph(letter) else {
        return Vec::new();
    };
    let color_rgb = MONOGRAM_COLORS
        .iter()
        .find(|(name, _)| *name == color)
        .map(|(_, rgb)| *rgb)
        .unwrap_or(MONOGRAM_COLORS[0].1);

    let rows: Vec<&str> = glyph_str.split(' ').collect();
    let row_width = rows.first().map(|r| r.len() as i32).unwrap_or(0);
    let left = (width - row_width).div_euclid(2);
    let top = (height - rows.len() as i32).div_euclid(2);
    let fill = nearest_token(palette_rgb, color_rgb);
    let dark = nearest_token(palette_rgb, OUTLINE_COLOR);

    let mut glyph_pixels: Vec<i32> = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                glyph_pixels.push((top + y as i32) * width + left + x as i32);
            }
        }
    }

    let mut order: Vec<i32> = Vec::new();
    let mut map: HashMap<i32, u32> = HashMap::new();
    for &pixel in &glyph_pixels {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let p = pixel + dy * width + dx;
                if !map.contains_key(&p) {
                    order.push(p);
                }
                map.insert(p, dark);
            }
        }
    }
    for &pixel in &glyph_pixels {
        if !map.contains_key(&pixel) {
            order.push(pixel);
        }
        map.insert(pixel, fill);
    }

    order
        .into_iter()
        .filter_map(|p| map.get(&p).map(|&tok| (p, tok)))
        .collect()
}

pub const TESSERA_SIZE: usize = 16;
pub const TESSERA_HEIGHT: usize = 12;
pub const TESSERA_PADDING: usize = (TESSERA_SIZE - TESSERA_HEIGHT) / 2;
pub const TESSERA_PIXELS: usize = TESSERA_SIZE * TESSERA_SIZE;
pub const TESSERA_COLORS: usize = 512;
pub const TESSERA_MASK: i64 = TESSERA_COLORS as i64;
pub const TESSERA_VARIANTS: usize = 4;
pub const TESSERA_BATCH: usize = 2 * TESSERA_VARIANTS;
pub const TESSERA_STEPS: usize = 16;
pub const TESSERA_GUIDANCE: f64 = 3.0;

#[allow(clippy::too_many_arguments)]
pub fn tessera_init(
    palette_rgb: &[i32],
    monogram: &str,
    monogram_color: &str,
    text: &[f32],
    pooled: &[f32],
    tokens_out: &mut [i64],
    text_batch_out: &mut [f32],
    pooled_batch_out: &mut [f32],
    remaining_out: &mut [f32],
    unconditional_out: &mut [u8],
) -> u32 {
    let locked = monogram_tokens(
        monogram,
        palette_rgb,
        TESSERA_SIZE as i32,
        TESSERA_HEIGHT as i32,
        monogram_color,
    );
    let editable_pixels = (TESSERA_SIZE * TESSERA_HEIGHT).saturating_sub(locked.len()) as u32;
    let ratio = (editable_pixels as f32) / (TESSERA_PIXELS as f32);

    tokens_out.fill(0);
    remaining_out.fill(ratio);
    unconditional_out.fill(0);
    for slot in unconditional_out.iter_mut().skip(TESSERA_VARIANTS) {
        *slot = 1;
    }

    let text_len = text.len();
    let pooled_len = pooled.len();
    for row in 0..TESSERA_BATCH {
        let start = row * TESSERA_PIXELS + TESSERA_PADDING * TESSERA_SIZE;
        let end = start + TESSERA_SIZE * TESSERA_HEIGHT;
        if end <= tokens_out.len() {
            tokens_out[start..end].fill(TESSERA_MASK);
        }
        for &(pixel, token) in &locked {
            if pixel >= 0 {
                let idx = start + pixel as usize;
                if idx < tokens_out.len() {
                    tokens_out[idx] = token as i64;
                }
            }
        }
        if text_len > 0 && (row + 1) * text_len <= text_batch_out.len() {
            text_batch_out[row * text_len..(row + 1) * text_len].copy_from_slice(text);
        }
        if pooled_len > 0 && (row + 1) * pooled_len <= pooled_batch_out.len() {
            pooled_batch_out[row * pooled_len..(row + 1) * pooled_len].copy_from_slice(pooled);
        }
    }
    editable_pixels
}

fn tessera_distribution(
    logits: &[f32],
    conditional: usize,
    unconditional: usize,
    target: &mut [f32],
    base: usize,
    random_draw: f64,
) -> usize {
    let mut highest = f64::NEG_INFINITY;
    for color in 0..TESSERA_COLORS {
        let background = logits[unconditional + color] as f64;
        let guided = background + TESSERA_GUIDANCE * ((logits[conditional + color] as f64) - background);
        target[base + color] = guided as f32;
        highest = js_max(highest, guided);
    }
    let mut total = 0.0f64;
    for color in 0..TESSERA_COLORS {
        let weight = ((target[base + color] as f64) - highest).exp();
        target[base + color] = weight as f32;
        total += weight;
    }
    let mut draw = 1.0 - random_draw;
    let mut chosen: isize = -1;
    for color in 0..TESSERA_COLORS {
        let probability = (target[base + color] as f64) / total;
        target[base + color] = probability as f32;
        if draw > 0.0 && probability > 0.0 {
            chosen = color as isize;
        }
        draw -= probability;
    }
    if chosen < 0 {
        0
    } else {
        chosen as usize
    }
}

struct TesseraCandidate {
    pixel: usize,
    color: usize,
    probability: f64,
    score: f64,
    priority: f64,
}

fn select_tessera_pixels(
    candidates: &mut Vec<TesseraCandidate>,
    fraction: f64,
    remaining: usize,
    randoms: &[f64],
    rng_cursor: &mut usize,
) {
    let noise_scale = 2.0 * (1.0 - fraction);
    let mut uncertain = [f64::NEG_INFINITY; TESSERA_PIXELS];
    for candidate in candidates.iter_mut() {
        let raw_rng = randoms.get(*rng_cursor).copied().unwrap_or(0.5);
        *rng_cursor += 1;
        let r = js_max(1e-10, raw_rng);
        let prob = js_max(candidate.probability, 1e-12);
        candidate.score = prob.ln() - noise_scale * (-r.ln()).ln();
        if candidate.probability < 0.9 {
            uncertain[candidate.pixel] = candidate.score;
        }
    }
    for candidate in candidates.iter_mut() {
        let x = candidate.pixel % TESSERA_SIZE;
        let y = candidate.pixel / TESSERA_SIZE;
        let mut best_neighbor = f64::NEG_INFINITY;
        let y_lo = y.saturating_sub(1);
        let y_hi = (y + 1).min(TESSERA_SIZE - 1);
        let x_lo = x.saturating_sub(1);
        let x_hi = (x + 1).min(TESSERA_SIZE - 1);
        for dy in y_lo..=y_hi {
            for dx in x_lo..=x_hi {
                best_neighbor = js_max(best_neighbor, uncertain[dy * TESSERA_SIZE + dx]);
            }
        }
        candidate.priority = if candidate.probability >= 0.9 || candidate.score >= best_neighbor {
            candidate.score + 1e4
        } else {
            candidate.score
        };
    }
    candidates.sort_by(|left, right| f64_cmp_desc(left.priority, right.priority));
    let keep = candidates.len().saturating_sub(remaining).max(1);
    candidates.truncate(keep);
}

pub fn tessera_step(
    step: u32,
    editable_pixels: u32,
    logits: &[f32],
    tokens: &mut [i64],
    remaining: &mut [f32],
    probabilities: &mut [f32],
    randoms: &[f64],
) {
    let fraction = (step as f64) / (TESSERA_STEPS as f64);
    let target = ((editable_pixels as f64) * (std::f64::consts::FRAC_PI_2 * fraction).cos()).floor().max(0.0) as usize;
    let mut rng_cursor = 0usize;

    let pixel_start = TESSERA_PADDING * TESSERA_SIZE;
    let pixel_end = (TESSERA_SIZE - TESSERA_PADDING) * TESSERA_SIZE;

    for row in 0..TESSERA_VARIANTS {
        let offset = row * TESSERA_PIXELS;
        let other = (row + TESSERA_VARIANTS) * TESSERA_PIXELS;
        let mut candidates: Vec<TesseraCandidate> = Vec::with_capacity(TESSERA_SIZE * TESSERA_HEIGHT);
        for pixel in pixel_start..pixel_end {
            if tokens[offset + pixel] != TESSERA_MASK {
                continue;
            }
            let base = (offset + pixel) * TESSERA_COLORS;
            let mirror = (other + pixel) * TESSERA_COLORS;
            let draw = randoms.get(rng_cursor).copied().unwrap_or(0.5);
            rng_cursor += 1;
            let color = tessera_distribution(logits, base, mirror, probabilities, base, draw);
            probabilities.copy_within(base..base + TESSERA_COLORS, mirror);
            candidates.push(TesseraCandidate {
                pixel,
                color,
                probability: probabilities[base + color] as f64,
                score: 0.0,
                priority: 0.0,
            });
        }
        let total_candidates = candidates.len();
        select_tessera_pixels(&mut candidates, fraction, target, randoms, &mut rng_cursor);
        let committed_len = candidates.len();
        for c in &candidates {
            tokens[offset + c.pixel] = c.color as i64;
            tokens[other + c.pixel] = c.color as i64;
        }
        let rem_ratio = ((total_candidates.saturating_sub(committed_len)) as f32) / (TESSERA_PIXELS as f32);
        remaining[row] = rem_ratio;
        remaining[row + TESSERA_VARIANTS] = rem_ratio;
    }
}

pub fn tessera_to_base64(tokens: &[i64], palette_rgb: &[i32]) -> Vec<String> {
    let mut out = Vec::with_capacity(TESSERA_VARIANTS);
    let area = TESSERA_SIZE * TESSERA_HEIGHT;
    let palette_entries = palette_rgb.len() / 3;
    for row in 0..TESSERA_VARIANTS {
        let mut rgba = vec![255u8; area * 4];
        for pixel in 0..area {
            let tok = tokens[row * TESSERA_PIXELS + TESSERA_PADDING * TESSERA_SIZE + pixel];
            let idx = if tok >= 0 && (tok as usize) < palette_entries {
                (tok as usize) * 3
            } else {
                0
            };
            rgba[pixel * 4] = palette_rgb.get(idx).copied().unwrap_or(0) as u8;
            rgba[pixel * 4 + 1] = palette_rgb.get(idx + 1).copied().unwrap_or(0) as u8;
            rgba[pixel * 4 + 2] = palette_rgb.get(idx + 2).copied().unwrap_or(0) as u8;
        }
        out.push(base64_encode(&rgba));
    }
    out
}

// ============================================================================
// 2. ClanGoalCandidateService
// ============================================================================

#[derive(Clone, Debug)]
pub struct FpEquippedItem {
    pub self_id: f64,
    pub slot: f64,
    pub rank: String,
}

#[derive(Clone, Debug)]
pub struct FpMember {
    pub member_id: f64,
    pub level: f64,
    pub simulation_revision: f64,
    pub phase: String,
    pub party_id: String,
    pub equipped: Vec<FpEquippedItem>,
}

#[derive(Clone, Debug)]
pub struct CandidateFingerprintInput {
    pub clan_id: f64,
    pub clan_level: f64,
    pub state_updated_at: f64,
    pub warehouse_revision: f64,
    pub prev_goal_key: String,
    pub prev_goal_status: String,
    pub prev_goal_updated_at: f64,
    pub members: Vec<FpMember>,
}

pub fn candidate_fingerprint(input: &CandidateFingerprintInput) -> String {
    let mut member_parts = Vec::with_capacity(input.members.len());
    for member in &input.members {
        let mut eq_parts: Vec<String> = member
            .equipped
            .iter()
            .map(|item| {
                format!(
                    "{}.{}.{}",
                    js_number_to_string(finite_or(item.self_id, 0.0)),
                    js_number_to_string(finite_or(item.slot, 0.0)),
                    item.rank
                )
            })
            .collect();
        eq_parts.sort_by(|a, b| utf16_cmp(a, b));
        member_parts.push(format!(
            "{}.{}.{}.{}.{}.{}",
            js_number_to_string(finite_or(member.member_id, 0.0)),
            js_number_to_string(finite_or(member.level, 0.0)),
            js_number_to_string(finite_or(member.simulation_revision, 0.0)),
            member.phase,
            member.party_id,
            eq_parts.join(",")
        ));
    }
    format!(
        "{}:{}:{}:{}:{}:{}:{}:{}",
        js_number_to_string(finite_or(input.clan_id, 0.0)),
        js_number_to_string(finite_or(input.clan_level, 0.0)),
        js_number_to_string(finite_or(input.state_updated_at, 0.0)),
        js_number_to_string(finite_or(input.warehouse_revision, 0.0)),
        input.prev_goal_key,
        input.prev_goal_status,
        js_number_to_string(finite_or(input.prev_goal_updated_at, 0.0)),
        member_parts.join(",")
    )
}

#[derive(Clone, Debug)]
pub struct StallMemberIn {
    pub member_id: f64,
    pub party_id: String,
    pub spot_id: String,
    pub has_objective: bool,
    pub has_objective_goal_key: bool,
    pub objective_goal_key: String,
    pub objective_priority: String,
    pub objective_status: String,
    pub objective_last_matched_at: f64,
}

#[derive(Clone, Debug)]
pub struct StallCurrentCandidateIn {
    pub route_available: bool,
    pub party_need: String,
    pub source_spot_id: String,
}

#[derive(Clone, Debug)]
pub struct GoalStallInput {
    pub has_prev_goal: bool,
    pub prev_goal_type: String,
    pub prev_goal_status: String,
    pub prev_goal_key: String,
    pub prev_goal_progress_at: f64,
    pub prev_goal_created_at: f64,
    pub prev_goal_updated_at: f64,
    pub prev_goal_assigned_member_ids: Vec<f64>,
    pub now: f64,
    pub hard_stall_ms: f64,
    pub party_stall_ms: f64,
    pub members: Vec<StallMemberIn>,
    pub current_candidate: Option<StallCurrentCandidateIn>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoalStallOutput {
    pub stalled: bool,
    pub reason: Option<String>,
    pub age_ms: Option<f64>,
    pub hard_stall_ms: Option<f64>,
    pub party_stall_ms: Option<f64>,
    pub active_at_objective: Option<bool>,
    pub recent_match_at: Option<f64>,
    pub assigned_members: Option<f64>,
    pub open_objectives: Option<f64>,
    pub conflicting_party_count: Option<f64>,
    pub source_spot_id: Option<String>,
    pub has_source_spot_id: bool,
}

pub fn goal_stall_assessment(input: &GoalStallInput) -> GoalStallOutput {
    if !input.has_prev_goal
        || input.prev_goal_type != "equipment"
        || input.prev_goal_status != "executing"
    {
        return GoalStallOutput {
            stalled: false,
            reason: None,
            ..Default::default()
        };
    }

    let now = input.now;
    let goal_updated_at = finite_nonzero_or_zero(
        input.prev_goal_progress_at,
        input.prev_goal_created_at,
        input.prev_goal_updated_at,
    );
    let age_ms = if goal_updated_at > 0.0 {
        js_max(0.0, now - goal_updated_at)
    } else {
        0.0
    };

    if let Some(ref cur) = input.current_candidate {
        if !cur.route_available {
            return GoalStallOutput {
                stalled: true,
                reason: Some("goal_route_unavailable".to_string()),
                age_ms: Some(age_ms),
                ..Default::default()
            };
        }
    }

    let hard_stall_ms = js_max(1000.0, input.hard_stall_ms);
    if age_ms >= hard_stall_ms {
        return GoalStallOutput {
            stalled: true,
            reason: Some("goal_hard_stalled".to_string()),
            age_ms: Some(age_ms),
            hard_stall_ms: Some(hard_stall_ms),
            ..Default::default()
        };
    }

    let assigned_ids: HashSet<u64> = input
        .prev_goal_assigned_member_ids
        .iter()
        .copied()
        .filter(|id| id.is_finite() && *id != 0.0)
        .map(f64_key)
        .collect();

    let assigned: Vec<&StallMemberIn> = input
        .members
        .iter()
        .filter(|m| m.member_id.is_finite() && assigned_ids.contains(&f64_key(m.member_id)))
        .collect();

    let clan_required = assigned.iter().any(|m| {
        m.has_objective
            && m.has_objective_goal_key
            && m.objective_goal_key == input.prev_goal_key
            && m.objective_priority == "required"
    });

    let Some(ref cur) = input.current_candidate else {
        return GoalStallOutput {
            stalled: false,
            reason: None,
            age_ms: Some(age_ms),
            ..Default::default()
        };
    };

    if cur.party_need != "required" && !clan_required {
        return GoalStallOutput {
            stalled: false,
            reason: None,
            age_ms: Some(age_ms),
            ..Default::default()
        };
    }

    let party_stall_ms = js_max(1000.0, input.party_stall_ms);
    if age_ms < party_stall_ms {
        return GoalStallOutput {
            stalled: false,
            reason: None,
            age_ms: Some(age_ms),
            party_stall_ms: Some(party_stall_ms),
            ..Default::default()
        };
    }

    let source_spot_id = &cur.source_spot_id;
    let active_at_objective = assigned.iter().any(|m| {
        !m.party_id.is_empty() && !source_spot_id.is_empty() && m.spot_id == *source_spot_id
    });
    if active_at_objective {
        return GoalStallOutput {
            stalled: false,
            reason: None,
            age_ms: Some(age_ms),
            party_stall_ms: Some(party_stall_ms),
            active_at_objective: Some(true),
            ..Default::default()
        };
    }

    let objectives: Vec<&StallMemberIn> = assigned
        .iter()
        .copied()
        .filter(|m| m.has_objective && m.objective_goal_key == input.prev_goal_key)
        .collect();
    let recent_match_at = objectives
        .iter()
        .fold(0.0f64, |latest, obj| js_max(latest, finite_or(obj.objective_last_matched_at, 0.0)));
    if recent_match_at > 0.0 && now - recent_match_at < party_stall_ms {
        return GoalStallOutput {
            stalled: false,
            reason: None,
            age_ms: Some(age_ms),
            party_stall_ms: Some(party_stall_ms),
            recent_match_at: Some(recent_match_at),
            ..Default::default()
        };
    }

    let conflicting_party_count = assigned
        .iter()
        .filter(|m| {
            !m.party_id.is_empty() && (source_spot_id.is_empty() || m.spot_id != *source_spot_id)
        })
        .count() as f64;
    let open_objectives = objectives
        .iter()
        .filter(|obj| obj.objective_status == "open")
        .count() as f64;

    GoalStallOutput {
        stalled: true,
        reason: Some("goal_party_stalled".to_string()),
        age_ms: Some(age_ms),
        party_stall_ms: Some(party_stall_ms),
        assigned_members: Some(assigned.len() as f64),
        open_objectives: Some(open_objectives),
        conflicting_party_count: Some(conflicting_party_count),
        source_spot_id: if source_spot_id.is_empty() {
            None
        } else {
            Some(source_spot_id.clone())
        },
        has_source_spot_id: true,
        ..Default::default()
    }
}

#[derive(Clone, Debug)]
pub struct CandidateSourceIn {
    pub spot_id: String,
    pub npc_id: f64,
    pub npc_name: String,
    pub source_kind: String,
    pub raid_boss: bool,
    pub raid_roster_size: f64,
}

#[derive(Clone, Debug)]
pub struct CandidateMarketIn {
    pub town: String,
    pub price: f64,
    pub source_type: String,
}

#[derive(Clone, Debug)]
pub struct MemberPlanIn {
    pub member_id: f64,
    pub member_name: String,
    pub level: f64,
    pub has_level: bool,
    pub phase: String,
    pub role: String,
    pub has_plan: bool,
    pub is_acquisition: bool,
    pub priority: f64,
    pub plan_priority: f64,
    pub route_kind: String,
    pub target_self_id: f64,
    pub target_name: String,
    pub target_slot: f64,
    pub grade: String,
    pub plan_status: String,
    pub expected_kills: f64,
    pub expected_effort: Option<f64>,
    pub party_need: String,
    pub reason: String,
    pub party_need_reason: String,
    pub source: Option<CandidateSourceIn>,
    pub market: Option<CandidateMarketIn>,
}

#[derive(Clone, Debug)]
pub struct NetworkWishIn {
    pub kind: String,
    pub member_id: f64,
    pub item_id: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidateSourceOut {
    pub spot_id: Option<String>,
    pub npc_id: Option<f64>,
    pub npc_name: Option<String>,
    pub source_kind: Option<String>,
    pub raid_boss: bool,
    pub raid_roster_size: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidateMarketOut {
    pub town: Option<String>,
    pub price: f64,
    pub source_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidateRouteOut {
    pub kind: String,
    pub available: bool,
    pub status: String,
    pub expected_kills: f64,
    pub expected_effort: f64,
    pub party_need: String,
    pub source: Option<CandidateSourceOut>,
    pub market: Option<CandidateMarketOut>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidateBeneficiaryOut {
    pub id: f64,
    pub name: String,
    pub level: f64,
    pub role: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidateItemOut {
    pub id: f64,
    pub name: String,
    pub grade: String,
    pub slot: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidateAssessmentOut {
    pub server_rank: u32,
    pub priority: f64,
    pub current: bool,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidateOut {
    pub id: String,
    pub r#type: String,
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
    pub beneficiary: CandidateBeneficiaryOut,
    pub item: CandidateItemOut,
    pub assessment: CandidateAssessmentOut,
    pub route: CandidateRouteOut,
    pub blockers: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PrevGoalRef {
    pub is_equipment: bool,
    pub status: String,
    pub key: String,
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
    pub progress_at: f64,
    pub created_at: f64,
    pub updated_at: f64,
    pub assigned_member_ids: Vec<f64>,
}

fn build_candidate(
    clan_id: f64,
    entry: &MemberPlanIn,
    prev: &PrevGoalRef,
    rank: u32,
) -> CandidateOut {
    let id = finite_or(entry.member_id, 0.0);
    let target_id = finite_or(entry.target_self_id, 0.0);
    let slot = finite_or(entry.target_slot, 0.0);
    let current = prev.is_equipment
        && finite_or(prev.member_id, 0.0) == id
        && finite_or(prev.item_id, 0.0) == target_id
        && finite_or(prev.slot, 0.0) == slot;

    let expected_kills = nonneg_ceil(finite_or(entry.expected_kills, 0.0));
    let raw_effort = entry
        .expected_effort
        .filter(|v| v.is_finite())
        .unwrap_or(finite_or(entry.expected_kills, 0.0));
    let expected_effort = nonneg_ceil(raw_effort);
    let available = entry.route_kind != "prepare" && entry.plan_status != "blocked";
    let route = CandidateRouteOut {
        kind: entry.route_kind.clone(),
        available,
        status: entry.plan_status.clone(),
        expected_kills,
        expected_effort,
        party_need: entry.party_need.clone(),
        source: entry.source.as_ref().map(|s| {
            let npc = finite_or(s.npc_id, 0.0);
            CandidateSourceOut {
                spot_id: if s.spot_id.is_empty() {
                    None
                } else {
                    Some(s.spot_id.clone())
                },
                npc_id: if npc == 0.0 { None } else { Some(npc) },
                npc_name: if s.npc_name.is_empty() {
                    None
                } else {
                    Some(s.npc_name.clone())
                },
                source_kind: if s.source_kind.is_empty() {
                    None
                } else {
                    Some(s.source_kind.clone())
                },
                raid_boss: s.raid_boss,
                raid_roster_size: js_max(0.0, finite_or(s.raid_roster_size, 0.0)),
            }
        }),
        market: entry.market.as_ref().map(|m| CandidateMarketOut {
            town: if m.town.is_empty() {
                None
            } else {
                Some(m.town.clone())
            },
            price: js_max(0.0, finite_or(m.price, 0.0)),
            source_type: if m.source_type.is_empty() {
                None
            } else {
                Some(m.source_type.clone())
            },
        }),
    };

    let member_name = if entry.member_name.is_empty() {
        format!("Member {}", js_number_to_string(id))
    } else {
        entry.member_name.clone()
    };
    let item_name = if entry.target_name.is_empty() {
        format!("Item {}", js_number_to_string(target_id))
    } else {
        entry.target_name.clone()
    };
    let beneficiary_level = if entry.has_level {
        js_max(1.0, finite_or(entry.level, 1.0))
    } else {
        1.0
    };
    let assessment_reason = if !entry.reason.is_empty() {
        entry.reason.clone()
    } else if !entry.party_need_reason.is_empty() {
        entry.party_need_reason.clone()
    } else {
        entry.plan_status.clone()
    };
    let blockers = if available {
        Vec::new()
    } else if !entry.reason.is_empty() {
        vec![entry.reason.clone()]
    } else if !entry.party_need_reason.is_empty() {
        vec![entry.party_need_reason.clone()]
    } else {
        vec!["no_executable_route".to_string()]
    };

    CandidateOut {
        id: format!(
            "equipment:{}:{}:{}:{}",
            js_number_to_string(finite_or(clan_id, 0.0)),
            js_number_to_string(id),
            js_number_to_string(target_id),
            js_number_to_string(slot)
        ),
        r#type: "equipment".to_string(),
        member_id: id,
        item_id: target_id,
        slot,
        beneficiary: CandidateBeneficiaryOut {
            id,
            name: member_name,
            level: beneficiary_level,
            role: entry.role.clone(),
        },
        item: CandidateItemOut {
            id: target_id,
            name: item_name,
            grade: if entry.grade.is_empty() {
                "none".to_string()
            } else {
                entry.grade.clone()
            },
            slot,
        },
        assessment: CandidateAssessmentOut {
            server_rank: rank,
            priority: js_round(entry.priority),
            current,
            reason: assessment_reason,
        },
        route,
        blockers,
    }
}

pub fn ranked_candidates(
    clan_id: f64,
    entries: &[MemberPlanIn],
    prev: &PrevGoalRef,
    limit: f64,
) -> Vec<CandidateOut> {
    let mut eligible: Vec<&MemberPlanIn> = entries
        .iter()
        .filter(|e| e.phase == "cold" && e.has_plan && e.is_acquisition)
        .collect();
    eligible.sort_by(|left, right| {
        f64_cmp_desc(left.priority, right.priority)
            .then_with(|| f64_cmp_desc(left.plan_priority, right.plan_priority))
            .then_with(|| {
                f64_cmp_asc(
                    if left.has_level { finite_or(left.level, 0.0) } else { 0.0 },
                    if right.has_level { finite_or(right.level, 0.0) } else { 0.0 },
                )
            })
            .then_with(|| {
                f64_cmp_asc(finite_or(left.member_id, 0.0), finite_or(right.member_id, 0.0))
            })
    });

    let safe_limit = clamp(finite_or(limit, 8.0).floor(), 1.0, 12.0) as usize;
    eligible
        .into_iter()
        .take(safe_limit)
        .enumerate()
        .map(|(index, entry)| build_candidate(clan_id, entry, prev, (index + 1) as u32))
        .collect()
}

pub fn network_candidates(
    clan_id: f64,
    entries: &[MemberPlanIn],
    wishes: &[NetworkWishIn],
    prev: &PrevGoalRef,
) -> Vec<CandidateOut> {
    let mut by_member: HashMap<u64, &MemberPlanIn> = HashMap::with_capacity(entries.len());
    for entry in entries {
        by_member.insert(f64_key(finite_or(entry.member_id, 0.0)), entry);
    }
    let mut candidates = Vec::new();
    for wish in wishes {
        if wish.kind != "equipment" {
            continue;
        }
        let id = finite_or(wish.member_id, 0.0);
        let Some(entry) = by_member.get(&f64_key(id)) else {
            continue;
        };
        if !entry.has_plan || !entry.is_acquisition {
            continue;
        }
        if finite_or(entry.target_self_id, 0.0) != finite_or(wish.item_id, 0.0) {
            continue;
        }
        let rank = (candidates.len() + 1) as u32;
        candidates.push(build_candidate(clan_id, entry, prev, rank));
        if candidates.len() == 5 {
            break;
        }
    }
    candidates
}

#[derive(Clone, Debug)]
pub struct SnapshotAssembleInput {
    pub clan_id: f64,
    pub has_economy: bool,
    pub previous_fulfilled: bool,
    pub limit: f64,
    pub now: f64,
    pub hard_stall_ms: f64,
    pub party_stall_ms: f64,
    pub prev: PrevGoalRef,
    pub entries: Vec<MemberPlanIn>,
    pub wishes: Vec<NetworkWishIn>,
    pub selection: Option<MemberPlanIn>,
    pub stall_members: Vec<StallMemberIn>,
}

#[derive(Clone, Debug)]
pub struct SnapshotAssembleOutput {
    pub candidates: Vec<CandidateOut>,
    pub deterministic_candidate_id: Option<String>,
    pub stall: GoalStallOutput,
    pub decision_reason: String,
    pub decision_needed: bool,
}

pub fn assemble_snapshot(input: &SnapshotAssembleInput) -> SnapshotAssembleOutput {
    let mut candidates = if input.has_economy {
        network_candidates(input.clan_id, &input.entries, &input.wishes, &input.prev)
    } else {
        ranked_candidates(input.clan_id, &input.entries, &input.prev, input.limit)
    };

    if let Some(ref sel) = input.selection {
        if sel.has_plan && sel.is_acquisition {
            let sel_member_id = finite_or(sel.member_id, 0.0);
            let sel_item_id = finite_or(sel.target_self_id, 0.0);
            let sel_slot = finite_or(sel.target_slot, 0.0);
            let present = candidates.iter().any(|c| {
                c.member_id == sel_member_id && c.item_id == sel_item_id && c.slot == sel_slot
            });
            if !present {
                let selected_candidate = build_candidate(
                    input.clan_id,
                    sel,
                    &input.prev,
                    (candidates.len() + 1) as u32,
                );
                let safe_limit = clamp(finite_or(input.limit, 8.0).floor(), 1.0, 12.0) as usize;
                if candidates.len() < safe_limit {
                    candidates.push(selected_candidate);
                } else if safe_limit > 0 {
                    candidates.truncate(safe_limit - 1);
                    candidates.push(selected_candidate);
                }
            }
        }
    }

    let current_cand = candidates.iter().find(|c| c.assessment.current).map(|c| {
        StallCurrentCandidateIn {
            route_available: c.route.available,
            party_need: c.route.party_need.clone(),
            source_spot_id: c
                .route
                .source
                .as_ref()
                .and_then(|s| s.spot_id.clone())
                .unwrap_or_default(),
        }
    });

    let stall = goal_stall_assessment(&GoalStallInput {
        has_prev_goal: !input.prev.status.is_empty() || input.prev.is_equipment || !input.prev.key.is_empty(),
        prev_goal_type: if input.prev.is_equipment {
            "equipment".to_string()
        } else {
            String::new()
        },
        prev_goal_status: input.prev.status.clone(),
        prev_goal_key: input.prev.key.clone(),
        prev_goal_progress_at: input.prev.progress_at,
        prev_goal_created_at: input.prev.created_at,
        prev_goal_updated_at: input.prev.updated_at,
        prev_goal_assigned_member_ids: input.prev.assigned_member_ids.clone(),
        now: input.now,
        hard_stall_ms: input.hard_stall_ms,
        party_stall_ms: input.party_stall_ms,
        members: input.stall_members.clone(),
        current_candidate: current_cand,
    });

    if stall.stalled {
        let alternatives: Vec<CandidateOut> = candidates
            .iter()
            .filter(|c| !c.assessment.current)
            .cloned()
            .collect();
        if !alternatives.is_empty() {
            candidates = alternatives;
        }
    }

    let decision_reason = if !input.prev.is_equipment {
        "no_equipment_goal".to_string()
    } else if input.previous_fulfilled {
        "goal_fulfilled".to_string()
    } else if input.prev.status == "blocked" {
        "goal_blocked".to_string()
    } else if stall.stalled {
        stall
            .reason
            .clone()
            .unwrap_or_else(|| "goal_stalled".to_string())
    } else if !candidates.iter().any(|c| c.assessment.current) {
        "current_candidate_missing".to_string()
    } else {
        "goal_progressing".to_string()
    };

    let deterministic = if let Some(ref sel) = input.selection {
        let sel_member_id = finite_or(sel.member_id, 0.0);
        let sel_item_id = finite_or(sel.target_self_id, 0.0);
        let sel_slot = finite_or(sel.target_slot, 0.0);
        candidates
            .iter()
            .find(|c| {
                c.member_id == sel_member_id && c.item_id == sel_item_id && c.slot == sel_slot
            })
            .or_else(|| candidates.first())
    } else {
        candidates.first()
    };
    let deterministic_candidate_id = deterministic.map(|c| c.id.clone());

    let decision_needed = if stall.stalled {
        !candidates.is_empty()
    } else {
        candidates.len() > 1 && decision_reason != "goal_progressing"
    };

    SnapshotAssembleOutput {
        candidates,
        deterministic_candidate_id,
        stall,
        decision_reason,
        decision_needed,
    }
}

// ============================================================================
// 3. ClanBrain
// ============================================================================

pub const CLAN_BRAIN_MAX_COMPLETION_TOKENS: u32 = 120;
pub const CLAN_BRAIN_PENDING_TTL_MS: f64 = 30_000.0;
pub const CLAN_BRAIN_RESOLVED_TTL_MS: f64 = 300_000.0;

pub const CLAN_BRAIN_REASON_CODES: &[&str] = &[
    "mandatory_progression",
    "goal_fulfilled",
    "goal_blocked",
    "better_clan_readiness",
    "better_value",
    "fair_distribution",
    "keep_current",
    "deterministic_fallback",
];

pub fn clan_brain_system_prompt() -> &'static str {
    "You manage one Lineage 2 clan and choose exactly one supplied goal candidate. \
Use only candidate and route values present in the JSON. \
Never invent items, members, NPCs, prices, routes, or goals. \
Current state is more authoritative than history. \
Keep a progressing goal; replace a blocked or completed goal with an executable useful candidate. \
Do not repeat a historically failed route unless its blocker changed. \
The server validates and executes the choice. \
Return JSON only."
}

#[derive(Clone, Debug)]
pub struct BrainCandidateStub {
    pub id: String,
    pub route_kind: String,
}

#[derive(Clone, Debug)]
struct ClanBrainEntry {
    created_at: f64,
    pending: bool,
    source: String,
    candidate_id: Option<String>,
    route: Option<String>,
    reason_code: String,
}

#[derive(Clone, Debug, Default)]
pub struct ClanBrainMetrics {
    pub requested: f64,
    pub pending: f64,
    pub selected: f64,
    pub fallback: f64,
    pub disabled: f64,
    pub budget_denied: f64,
    pub invalid: f64,
    pub failed: f64,
    pub prompt_tokens_estimated: f64,
    pub prompt_tokens_actual: f64,
    pub completion_tokens: f64,
    pub cost: f64,
    pub latency_ms: f64,
    pub latency_max_ms: f64,
}

#[derive(Clone, Debug)]
pub struct BrainPreflightOut {
    pub action: String,
    pub key: String,
    pub pending: bool,
    pub source: Option<String>,
    pub candidate_id: Option<String>,
    pub route: Option<String>,
    pub reason_code: String,
    pub reused_decision_key: Option<String>,
    pub evicted_keys: Vec<String>,
}

#[derive(Default)]
pub struct ClanBrainStore {
    order: VecDeque<String>,
    entries: HashMap<String, ClanBrainEntry>,
    pub metrics: ClanBrainMetrics,
}

impl ClanBrainStore {
    pub fn prune(&mut self, now: f64) -> Vec<String> {
        let mut evicted = Vec::new();
        let mut kept = VecDeque::with_capacity(self.order.len());
        while let Some(key) = self.order.pop_front() {
            let expired = if let Some(entry) = self.entries.get(&key) {
                let ttl = if entry.pending {
                    CLAN_BRAIN_PENDING_TTL_MS
                } else {
                    CLAN_BRAIN_RESOLVED_TTL_MS
                };
                now - entry.created_at > ttl
            } else {
                true
            };
            if expired {
                self.entries.remove(&key);
                evicted.push(key);
            } else {
                kept.push_back(key);
            }
        }
        self.order = kept;
        evicted
    }

    pub fn decision_key(snapshot_key: &str, action_id: f64) -> String {
        if action_id.is_finite() && action_id > 0.0 {
            format!("clan-action:{}", js_number_to_string(action_id))
        } else {
            snapshot_key.to_string()
        }
    }

    fn pick_fallback_candidate<'a>(
        candidates: &'a [BrainCandidateStub],
        deterministic_id: Option<&str>,
    ) -> Option<&'a BrainCandidateStub> {
        if let Some(det_id) = deterministic_id {
            if let Some(found) = candidates.iter().find(|c| c.id == det_id) {
                return Some(found);
            }
        }
        candidates.first()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn choose_preflight(
        &mut self,
        now: f64,
        diag: bool,
        snapshot_key: &str,
        action_id: f64,
        candidates: &[BrainCandidateStub],
        deterministic_id: Option<&str>,
        decision_needed: bool,
        has_config: bool,
    ) -> BrainPreflightOut {
        let evicted_keys = self.prune(now);
        if candidates.is_empty() {
            if diag {
                self.metrics.fallback += 1.0;
            }
            return BrainPreflightOut {
                action: "fallback".to_string(),
                key: String::new(),
                pending: false,
                source: Some("deterministic".to_string()),
                candidate_id: None,
                route: None,
                reason_code: "no_candidates".to_string(),
                reused_decision_key: None,
                evicted_keys,
            };
        }

        let key = Self::decision_key(snapshot_key, action_id);
        if let Some(existing) = self.entries.get(&key).cloned() {
            if !existing.pending {
                if existing.source != "llm" {
                    return BrainPreflightOut {
                        action: "reuse_raw".to_string(),
                        key,
                        pending: false,
                        source: Some(existing.source),
                        candidate_id: existing.candidate_id,
                        route: existing.route,
                        reason_code: existing.reason_code,
                        reused_decision_key: None,
                        evicted_keys,
                    };
                }
                let matched = candidates.iter().find(|item| {
                    Some(item.id.as_str()) == existing.candidate_id.as_deref()
                        && item.route_kind == existing.route.as_deref().unwrap_or("")
                });
                if let Some(cand) = matched {
                    return BrainPreflightOut {
                        action: "reuse_llm".to_string(),
                        key,
                        pending: false,
                        source: Some("llm".to_string()),
                        candidate_id: Some(cand.id.clone()),
                        route: Some(cand.route_kind.clone()),
                        reason_code: existing.reason_code,
                        reused_decision_key: None,
                        evicted_keys,
                    };
                }
                if diag {
                    self.metrics.fallback += 1.0;
                }
                let fb = Self::pick_fallback_candidate(candidates, deterministic_id);
                return BrainPreflightOut {
                    action: "fallback".to_string(),
                    key: key.clone(),
                    pending: false,
                    source: Some("deterministic".to_string()),
                    candidate_id: fb.map(|c| c.id.clone()),
                    route: fb.map(|c| c.route_kind.clone()),
                    reason_code: "decision_candidate_stale".to_string(),
                    reused_decision_key: Some(key),
                    evicted_keys,
                };
            }
            if diag {
                self.metrics.pending += 1.0;
            }
            return BrainPreflightOut {
                action: "pending".to_string(),
                key,
                pending: true,
                source: None,
                candidate_id: None,
                route: None,
                reason_code: "clan_llm_pending".to_string(),
                reused_decision_key: None,
                evicted_keys,
            };
        }

        if !has_config || !decision_needed {
            if !has_config && diag {
                self.metrics.disabled += 1.0;
            }
            if diag {
                self.metrics.fallback += 1.0;
            }
            let fb = Self::pick_fallback_candidate(candidates, deterministic_id);
            return BrainPreflightOut {
                action: "fallback".to_string(),
                key,
                pending: false,
                source: Some("deterministic".to_string()),
                candidate_id: fb.map(|c| c.id.clone()),
                route: fb.map(|c| c.route_kind.clone()),
                reason_code: if decision_needed {
                    "llm_not_configured".to_string()
                } else {
                    "decision_not_needed".to_string()
                },
                reused_decision_key: None,
                evicted_keys,
            };
        }

        self.order.push_back(key.clone());
        self.entries.insert(
            key.clone(),
            ClanBrainEntry {
                created_at: now,
                pending: true,
                source: String::new(),
                candidate_id: None,
                route: None,
                reason_code: String::new(),
            },
        );
        if diag {
            self.metrics.requested += 1.0;
        }
        BrainPreflightOut {
            action: "start".to_string(),
            key,
            pending: true,
            source: None,
            candidate_id: None,
            route: None,
            reason_code: "clan_llm_pending".to_string(),
            reused_decision_key: None,
            evicted_keys,
        }
    }

    pub fn record_budget_denied(
        &mut self,
        key: &str,
        diag: bool,
        candidates: &[BrainCandidateStub],
        deterministic_id: Option<&str>,
        reason: &str,
        latency_ms: f64,
    ) -> (Option<String>, Option<String>, String) {
        if diag {
            self.metrics.budget_denied += 1.0;
            self.metrics.fallback += 1.0;
            self.metrics.latency_max_ms = js_max(self.metrics.latency_max_ms, latency_ms);
        }
        let fb = Self::pick_fallback_candidate(candidates, deterministic_id);
        let cand_id = fb.map(|c| c.id.clone());
        let route = fb.map(|c| c.route_kind.clone());
        if let Some(entry) = self.entries.get_mut(key) {
            entry.pending = false;
            entry.source = "deterministic".to_string();
            entry.candidate_id = cand_id.clone();
            entry.route = route.clone();
            entry.reason_code = reason.to_string();
        }
        (cand_id, route, reason.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_usage(
        &mut self,
        diag: bool,
        estimated_prompt_tokens: f64,
        prompt_tokens: f64,
        completion_tokens: f64,
        cost: f64,
        latency_ms: f64,
    ) {
        if !diag {
            return;
        }
        self.metrics.prompt_tokens_estimated += finite_or(estimated_prompt_tokens, 0.0);
        self.metrics.prompt_tokens_actual += finite_or(prompt_tokens, 0.0);
        self.metrics.completion_tokens += finite_or(completion_tokens, 0.0);
        self.metrics.cost += finite_or(cost, 0.0);
        self.metrics.latency_ms += finite_or(latency_ms, 0.0);
        self.metrics.latency_max_ms = js_max(self.metrics.latency_max_ms, finite_or(latency_ms, 0.0));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn commit_resolution(
        &mut self,
        key: &str,
        diag: bool,
        result_ok: bool,
        selected_candidate_id: Option<&str>,
        selected_route: Option<&str>,
        reason_code: Option<&str>,
        candidates: &[BrainCandidateStub],
        deterministic_id: Option<&str>,
        fail_reason: &str,
        latency_ms: f64,
    ) -> (String, Option<String>, Option<String>, String) {
        if !result_ok {
            if diag {
                self.metrics.failed += 1.0;
                self.metrics.fallback += 1.0;
                self.metrics.latency_max_ms = js_max(self.metrics.latency_max_ms, latency_ms);
            }
            let fb = Self::pick_fallback_candidate(candidates, deterministic_id);
            let cand_id = fb.map(|c| c.id.clone());
            let route = fb.map(|c| c.route_kind.clone());
            if let Some(entry) = self.entries.get_mut(key) {
                entry.pending = false;
                entry.source = "deterministic".to_string();
                entry.candidate_id = cand_id.clone();
                entry.route = route.clone();
                entry.reason_code = fail_reason.to_string();
            }
            return (
                "deterministic".to_string(),
                cand_id,
                route,
                fail_reason.to_string(),
            );
        }

        let matched = candidates.iter().find(|c| {
            Some(c.id.as_str()) == selected_candidate_id
                && c.route_kind == selected_route.unwrap_or("")
        });
        let Some(selected) = matched else {
            if diag {
                self.metrics.invalid += 1.0;
                self.metrics.fallback += 1.0;
                self.metrics.latency_max_ms = js_max(self.metrics.latency_max_ms, latency_ms);
            }
            let fb = Self::pick_fallback_candidate(candidates, deterministic_id);
            let cand_id = fb.map(|c| c.id.clone());
            let route = fb.map(|c| c.route_kind.clone());
            if let Some(entry) = self.entries.get_mut(key) {
                entry.pending = false;
                entry.source = "deterministic".to_string();
                entry.candidate_id = cand_id.clone();
                entry.route = route.clone();
                entry.reason_code = "invalid_llm_selection".to_string();
            }
            return (
                "deterministic".to_string(),
                cand_id,
                route,
                "invalid_llm_selection".to_string(),
            );
        };

        if diag {
            self.metrics.selected += 1.0;
            self.metrics.latency_max_ms = js_max(self.metrics.latency_max_ms, latency_ms);
        }
        let final_reason = reason_code.unwrap_or("deterministic_fallback").to_string();
        if let Some(entry) = self.entries.get_mut(key) {
            entry.pending = false;
            entry.source = "llm".to_string();
            entry.candidate_id = Some(selected.id.clone());
            entry.route = Some(selected.route_kind.clone());
            entry.reason_code = final_reason.clone();
        }
        (
            "llm".to_string(),
            Some(selected.id.clone()),
            Some(selected.route_kind.clone()),
            final_reason,
        )
    }

    pub fn pending_count(&self) -> usize {
        self.entries.values().filter(|e| e.pending).count()
    }

    pub fn cache_count(&self) -> usize {
        self.entries.len()
    }

    pub fn reset(&mut self) {
        self.order.clear();
        self.entries.clear();
        self.metrics = ClanBrainMetrics::default();
    }
}

// ============================================================================
// 4. ClanTitleBrain
// ============================================================================

pub const TITLE_BRAIN_MAX_COMPLETION_TOKENS: u32 = 400;
pub const TITLE_BRAIN_REQUEST_TIMEOUT_MS: f64 = 30_000.0;
pub const TITLE_BRAIN_PENDING_TTL_MS: f64 = TITLE_BRAIN_REQUEST_TIMEOUT_MS * 2.0 + 5_000.0;
pub const TITLE_BRAIN_FAILED_TTL_MS: f64 = 30_000.0;
pub const TITLE_BRAIN_RESOLVED_TTL_MS: f64 = 300_000.0;

pub fn title_brain_system_prompt() -> &'static str {
    "You assign short in-world English clan titles to Lineage 2 clan members. \
Assign every requested member exactly once using only supplied character IDs. \
Use leader status, class, role, clan identity, current goal, history, and existing titles for flavor. \
Prefer distinctive timeless titles, not temporary level ranks or generic class names. \
Keep each title between 2 and 24 ASCII characters; the hard server limit is 32. \
Do not use emojis, profanity, player names, duplicate titles, or invented facts. \
The server validates and applies the titles. Return JSON only."
}

pub fn title_brain_completion_token_limit(member_count: f64) -> f64 {
    let n = finite_or(member_count, 0.0);
    js_min(TITLE_BRAIN_MAX_COMPLETION_TOKENS as f64, js_max(120.0, 80.0 + n * 40.0))
}

#[derive(Clone, Debug)]
struct TitleBrainEntry {
    updated_at: f64,
    pending: bool,
    result_ok: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TitleBrainMetrics {
    pub requested: f64,
    pub pending: f64,
    pub selected: f64,
    pub disabled: f64,
    pub budget_denied: f64,
    pub invalid: f64,
    pub failed: f64,
    pub prompt_tokens_estimated: f64,
    pub prompt_tokens_actual: f64,
    pub completion_tokens: f64,
    pub cost: f64,
    pub latency_ms: f64,
    pub latency_max_ms: f64,
}

#[derive(Clone, Debug)]
pub struct TitlePreflightOut {
    pub action: String,
    pub key: String,
    pub evicted_keys: Vec<String>,
}

#[derive(Default)]
pub struct TitleBrainStore {
    order: VecDeque<String>,
    entries: HashMap<String, TitleBrainEntry>,
    pub metrics: TitleBrainMetrics,
}

impl TitleBrainStore {
    pub fn prune(&mut self, now: f64) -> Vec<String> {
        let mut evicted = Vec::new();
        let mut kept = VecDeque::with_capacity(self.order.len());
        while let Some(key) = self.order.pop_front() {
            let expired = if let Some(entry) = self.entries.get(&key) {
                let ttl = if entry.pending {
                    TITLE_BRAIN_PENDING_TTL_MS
                } else if entry.result_ok {
                    TITLE_BRAIN_RESOLVED_TTL_MS
                } else {
                    TITLE_BRAIN_FAILED_TTL_MS
                };
                now - entry.updated_at >= ttl
            } else {
                true
            };
            if expired {
                self.entries.remove(&key);
                evicted.push(key);
            } else {
                kept.push_back(key);
            }
        }
        self.order = kept;
        evicted
    }

    pub fn choose_preflight(
        &mut self,
        key: &str,
        now: f64,
        diag: bool,
        has_config: bool,
    ) -> TitlePreflightOut {
        let evicted_keys = self.prune(now);
        if let Some(existing) = self.entries.get(key) {
            if !existing.pending {
                return TitlePreflightOut {
                    action: "reuse".to_string(),
                    key: key.to_string(),
                    evicted_keys,
                };
            }
            if diag {
                self.metrics.pending += 1.0;
            }
            return TitlePreflightOut {
                action: "pending".to_string(),
                key: key.to_string(),
                evicted_keys,
            };
        }

        if !has_config {
            if diag {
                self.metrics.disabled += 1.0;
            }
            return TitlePreflightOut {
                action: "disabled".to_string(),
                key: key.to_string(),
                evicted_keys,
            };
        }

        self.order.push_back(key.to_string());
        self.entries.insert(
            key.to_string(),
            TitleBrainEntry {
                updated_at: now,
                pending: true,
                result_ok: false,
            },
        );
        if diag {
            self.metrics.requested += 1.0;
        }
        TitlePreflightOut {
            action: "start".to_string(),
            key: key.to_string(),
            evicted_keys,
        }
    }

    pub fn record_estimated_tokens(&mut self, diag: bool, tokens: f64) {
        if diag {
            self.metrics.prompt_tokens_estimated += finite_or(tokens, 0.0);
        }
    }

    pub fn record_budget_denied(&mut self, key: &str, now: f64, diag: bool, latency_ms: f64) {
        if diag {
            self.metrics.budget_denied += 1.0;
            self.metrics.latency_ms += finite_or(latency_ms, 0.0);
            self.metrics.latency_max_ms = js_max(self.metrics.latency_max_ms, finite_or(latency_ms, 0.0));
        }
        if let Some(entry) = self.entries.get_mut(key) {
            entry.pending = false;
            entry.result_ok = false;
            entry.updated_at = now;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn commit_resolution(
        &mut self,
        key: &str,
        now: f64,
        diag: bool,
        ok: bool,
        code: Option<&str>,
        prompt_tokens: f64,
        completion_tokens: f64,
        cost: f64,
        latency_ms: f64,
    ) {
        if diag {
            self.metrics.prompt_tokens_actual += finite_or(prompt_tokens, 0.0);
            self.metrics.completion_tokens += finite_or(completion_tokens, 0.0);
            self.metrics.cost += finite_or(cost, 0.0);
            if ok {
                self.metrics.selected += 1.0;
            } else {
                self.metrics.failed += 1.0;
                if code == Some("invalid_clan_titles") {
                    self.metrics.invalid += 1.0;
                }
            }
            self.metrics.latency_ms += finite_or(latency_ms, 0.0);
            self.metrics.latency_max_ms = js_max(self.metrics.latency_max_ms, finite_or(latency_ms, 0.0));
        }
        if let Some(entry) = self.entries.get_mut(key) {
            entry.pending = false;
            entry.result_ok = ok;
            entry.updated_at = now;
        }
    }

    pub fn forget(&mut self, key: &str) {
        self.entries.remove(key);
        self.order.retain(|k| k != key);
    }

    pub fn pending_count(&self) -> usize {
        self.entries.values().filter(|e| e.pending).count()
    }

    pub fn cache_count(&self) -> usize {
        self.entries.len()
    }

    pub fn reset(&mut self) {
        self.order.clear();
        self.entries.clear();
        self.metrics = TitleBrainMetrics::default();
    }
}

// ============================================================================
// 5. ClanReviewEvents
// ============================================================================

pub const MAX_RECRUITMENT_CLANS: usize = 40;

#[derive(Clone, Debug)]
struct LeaderWatch {
    clan_id: i64,
    required_sp: f64,
}

#[derive(Clone, Debug)]
struct RecruitmentRequest {
    class_ids: Vec<i64>,
    min_level: f64,
    max_level: f64,
    recipe_ids: HashSet<u64>,
    source_ids: Vec<String>,
    skill_ids: Option<HashSet<u64>>,
}

#[derive(Clone, Debug)]
pub struct CandidateCheckpointData {
    pub has_candidates: bool,
    pub candidates: Vec<f64>,
    pub has_reservations: bool,
    pub reservation_ids: Vec<f64>,
    pub reservation_deltas: Vec<f64>,
}

#[derive(Clone, Debug)]
pub struct TrackClanInput {
    pub clan_id: f64,
    pub level: f64,
    pub mode: String,
    pub leader_id: f64,
    pub required_sp: Option<f64>,
    pub cash_level_goal: bool,
    pub wanted_item_ids: Vec<f64>,
    pub watch_demand: Option<WatchDemandInput>,
}

#[derive(Clone, Debug)]
pub struct WatchDemandInput {
    pub class_ids: Vec<f64>,
    pub status: String,
    pub min_level: f64,
    pub max_level: f64,
    pub recipe_ids: Vec<f64>,
    pub source_ids: Vec<String>,
    pub skill_ids: Option<Vec<f64>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReviewStoreCounts {
    pub recruitment_count: u32,
    pub proof_waiter_count: u32,
    pub leader_count: u32,
    pub tracked_count: u32,
}

pub struct ReviewStore {
    proof_id: u64,
    dirty_order: VecDeque<i64>,
    dirty_causes: HashMap<i64, Vec<String>>,
    clan_items_order: HashMap<i64, Vec<f64>>,
    clan_items_sets: HashMap<i64, HashSet<u64>>,
    proof_waiters_order: Vec<i64>,
    proof_waiters_set: HashSet<i64>,
    clan_leaders: HashMap<i64, i64>,
    leaders: HashMap<i64, LeaderWatch>,
    recruitment: HashMap<i64, RecruitmentRequest>,
    recruitment_classes: HashMap<i64, Vec<i64>>,
    active_reservations: HashMap<i64, i64>,
    committed_candidates: Option<Vec<i64>>,
    pending_reservations: Option<Vec<(i64, i64)>>,
    relevant_skills: HashSet<u64>,
}

impl ReviewStore {
    pub fn new(proof_id: f64) -> Self {
        Self {
            proof_id: f64_key(finite_or(proof_id, 1419.0)),
            dirty_order: VecDeque::new(),
            dirty_causes: HashMap::new(),
            clan_items_order: HashMap::new(),
            clan_items_sets: HashMap::new(),
            proof_waiters_order: Vec::new(),
            proof_waiters_set: HashSet::new(),
            clan_leaders: HashMap::new(),
            leaders: HashMap::new(),
            recruitment: HashMap::new(),
            recruitment_classes: HashMap::new(),
            active_reservations: HashMap::new(),
            committed_candidates: None,
            pending_reservations: None,
            relevant_skills: HashSet::new(),
        }
    }

    pub fn set_relevant_skills(&mut self, skill_ids: &[f64]) {
        self.relevant_skills.clear();
        for &id in skill_ids {
            if id.is_finite() {
                self.relevant_skills.insert(f64_key(id));
            }
        }
    }

    pub fn changed(&mut self, clan_id: f64, cause: &str) -> bool {
        if !is_safe_pos_int(clan_id) {
            return false;
        }
        let id = clan_id as i64;
        if let Some(causes) = self.dirty_causes.get_mut(&id) {
            if !causes.iter().any(|c| c == cause) {
                causes.push(cause.to_string());
            }
        } else {
            self.dirty_order.push_back(id);
            self.dirty_causes.insert(id, vec![cause.to_string()]);
        }
        true
    }

    pub fn counts(&self) -> ReviewStoreCounts {
        ReviewStoreCounts {
            recruitment_count: self.recruitment.len() as u32,
            proof_waiter_count: self.proof_waiters_set.len() as u32,
            leader_count: self.leaders.len() as u32,
            tracked_count: self.clan_items_sets.values().filter(|s| !s.is_empty()).count() as u32,
        }
    }

    pub fn forget_leader(&mut self, clan_id: f64) -> ReviewStoreCounts {
        if is_safe_pos_int(clan_id) {
            let id = clan_id as i64;
            if let Some(leader_id) = self.clan_leaders.remove(&id) {
                if self.leaders.get(&leader_id).map(|w| w.clan_id) == Some(id) {
                    self.leaders.remove(&leader_id);
                }
            }
        }
        self.counts()
    }

    pub fn unwatch_recruitment(&mut self, clan_id: f64) -> (bool, ReviewStoreCounts) {
        if !is_safe_pos_int(clan_id) {
            return (false, self.counts());
        }
        let id = clan_id as i64;
        let Some(previous) = self.recruitment.remove(&id) else {
            return (false, self.counts());
        };
        for class_id in previous.class_ids {
            if let Some(group) = self.recruitment_classes.get_mut(&class_id) {
                group.retain(|&c| c != id);
                if group.is_empty() {
                    self.recruitment_classes.remove(&class_id);
                }
            }
        }
        if let Some(ref mut committed) = self.committed_candidates {
            committed.retain(|&c| c != id);
        }
        (true, self.counts())
    }

    pub fn watch_recruitment(&mut self, clan_id: f64, demand: &WatchDemandInput) -> (bool, ReviewStoreCounts) {
        if !is_safe_pos_int(clan_id) {
            return (false, self.counts());
        }
        let id = clan_id as i64;
        let mut class_ids: Vec<i64> = Vec::new();
        let mut seen_classes: HashSet<i64> = HashSet::new();
        for &cid in &demand.class_ids {
            if is_safe_nonneg_int(cid) {
                let c = cid as i64;
                if seen_classes.insert(c) {
                    class_ids.push(c);
                }
            }
        }

        self.unwatch_recruitment(clan_id);
        if class_ids.is_empty()
            || matches!(demand.status.as_str(), "completed" | "fulfilled" | "cancelled")
            || self.recruitment.len() >= MAX_RECRUITMENT_CLANS
        {
            return (false, self.counts());
        }

        let min_lvl = if demand.min_level.is_finite() && demand.min_level != 0.0 {
            demand.min_level
        } else {
            1.0
        };
        let max_lvl = if demand.max_level.is_finite() && demand.max_level != 0.0 {
            demand.max_level
        } else {
            100.0
        };

        let mut recipe_ids = HashSet::new();
        for &r in &demand.recipe_ids {
            recipe_ids.insert(f64_key(r));
        }

        let mut source_ids: Vec<String> = Vec::new();
        let mut seen_sources: HashSet<String> = HashSet::new();
        for s in &demand.source_ids {
            if seen_sources.insert(s.clone()) {
                source_ids.push(s.clone());
            }
        }

        let skill_ids = demand.skill_ids.as_ref().map(|ids| {
            ids.iter().copied().map(f64_key).collect::<HashSet<u64>>()
        });

        for &cid in &class_ids {
            let group = self.recruitment_classes.entry(cid).or_default();
            if !group.contains(&id) {
                group.push(id);
            }
        }
        self.recruitment.insert(
            id,
            RecruitmentRequest {
                class_ids,
                min_level: js_max(1.0, min_lvl),
                max_level: js_min(100.0, max_lvl),
                recipe_ids,
                source_ids,
                skill_ids,
            },
        );
        (true, self.counts())
    }

    pub fn untrack(&mut self, clan_id: f64) -> ReviewStoreCounts {
        self.unwatch_recruitment(clan_id);
        self.forget_leader(clan_id);
        if is_safe_pos_int(clan_id) {
            let id = clan_id as i64;
            if self.proof_waiters_set.remove(&id) {
                self.proof_waiters_order.retain(|&w| w != id);
            }
            self.clan_items_order.remove(&id);
            self.clan_items_sets.remove(&id);
            if self.dirty_causes.remove(&id).is_some() {
                self.dirty_order.retain(|&d| d != id);
            }
        }
        self.counts()
    }

    pub fn track(&mut self, input: &TrackClanInput) -> ReviewStoreCounts {
        if !input.clan_id.is_finite() || input.clan_id <= 0.0 {
            return self.counts();
        }
        if let Some(ref demand) = input.watch_demand {
            self.watch_recruitment(input.clan_id, demand);
        } else {
            self.unwatch_recruitment(input.clan_id);
        }

        self.forget_leader(input.clan_id);
        let id = input.clan_id as i64;
        let ambition = input.level == 4.0 && input.mode == "autonomous";
        if (input.cash_level_goal || ambition) && is_safe_pos_int(input.leader_id) {
            let leader_id = input.leader_id as i64;
            if let Some(req_sp) = input.required_sp {
                self.clan_leaders.insert(id, leader_id);
                self.leaders.insert(
                    leader_id,
                    LeaderWatch {
                        clan_id: id,
                        required_sp: req_sp,
                    },
                );
            }
        }

        let mut item_order: Vec<f64> = Vec::new();
        let mut item_set: HashSet<u64> = HashSet::new();
        for &item_id in &input.wanted_item_ids {
            if item_id.is_finite() && item_id > 0.0 && item_set.insert(f64_key(item_id)) {
                item_order.push(item_id);
            }
        }
        if input.level == 2.0 {
            if item_set.insert(self.proof_id) {
                item_order.push(f64::from_bits(self.proof_id));
            }
        }
        if input.level == 2.0 && input.mode == "autonomous" {
            if self.proof_waiters_set.insert(id) {
                self.proof_waiters_order.push(id);
            }
        } else if self.proof_waiters_set.remove(&id) {
            self.proof_waiters_order.retain(|&w| w != id);
        }
        self.clan_items_order.insert(id, item_order);
        self.clan_items_sets.insert(id, item_set);
        self.counts()
    }

    pub fn leader_sp_changed(&mut self, leader_id: f64, before_sp: f64, after_sp: f64) -> Option<f64> {
        if !is_safe_pos_int(leader_id) {
            return None;
        }
        let lid = leader_id as i64;
        let watched = self.leaders.get(&lid)?.clone();
        if !before_sp.is_finite()
            || !after_sp.is_finite()
            || before_sp < 0.0
            || before_sp >= watched.required_sp
            || after_sp < watched.required_sp
        {
            return None;
        }
        let cid = watched.clan_id as f64;
        if self.changed(cid, "leader_sp") {
            Some(cid)
        } else {
            None
        }
    }

    pub fn board_changed(&mut self, reset: bool, ready: bool, has_self_ids: bool, self_ids: &[f64]) -> Vec<f64> {
        if self.proof_waiters_order.is_empty() {
            return Vec::new();
        }
        let proof_matches = self_ids
            .iter()
            .any(|&sid| sid.is_finite() && f64_key(sid) == self.proof_id);
        if !(reset || (ready && !has_self_ids) || proof_matches) {
            return Vec::new();
        }
        let waiters = self.proof_waiters_order.clone();
        let mut notified = Vec::with_capacity(waiters.len());
        for id in waiters {
            let cid = id as f64;
            if self.changed(cid, "offer_posted") {
                notified.push(cid);
            }
        }
        notified
    }

    pub fn tracks(&self, clan_id: f64, self_id: f64) -> bool {
        if !is_safe_pos_int(clan_id) || !self_id.is_finite() {
            return false;
        }
        let id = clan_id as i64;
        self.clan_items_sets
            .get(&id)
            .is_some_and(|set| set.contains(&f64_key(self_id)))
    }

    pub fn tracked_items(&self, clan_id: f64) -> Vec<f64> {
        if !is_safe_pos_int(clan_id) {
            return Vec::new();
        }
        self.clan_items_order
            .get(&(clan_id as i64))
            .cloned()
            .unwrap_or_default()
    }

    pub fn recruitment_source_ids(&self, clan_id: f64) -> Vec<String> {
        if !is_safe_pos_int(clan_id) {
            return Vec::new();
        }
        self.recruitment
            .get(&(clan_id as i64))
            .map(|r| r.source_ids.clone())
            .unwrap_or_default()
    }

    pub fn recruitment_count(&self) -> usize {
        self.recruitment.len()
    }

    pub fn record_reservation_delta(&mut self, character_id: f64, delta: f64) {
        if !character_id.is_finite() || character_id <= 0.0 || !delta.is_finite() || delta == 0.0 {
            return;
        }
        let id = character_id as i64;
        let change = delta as i64;
        if change == 0 {
            return;
        }
        let list = self.pending_reservations.get_or_insert_with(Vec::new);
        if let Some(pos) = list.iter().position(|(cid, _)| *cid == id) {
            let next = list[pos].1 + change;
            if next == 0 {
                list.remove(pos);
            } else {
                list[pos].1 = next;
            }
        } else {
            list.push((id, change));
        }
    }

    pub fn set_active_reservations(&mut self, ids: &[f64], counts: &[f64]) {
        self.active_reservations.clear();
        self.pending_reservations = None;
        for (&id, &count) in ids.iter().zip(counts.iter()) {
            if id.is_finite() && id > 0.0 && count.is_finite() && count > 0.0 {
                self.active_reservations.insert(id as i64, count as i64);
            }
        }
    }

    pub fn is_operation_reserved(&self, character_id: f64) -> bool {
        if !is_safe_pos_int(character_id) {
            return false;
        }
        self.active_reservations
            .get(&(character_id as i64))
            .copied()
            .unwrap_or(0)
            > 0
    }

    pub fn clear_reservations(&mut self) {
        self.active_reservations.clear();
        self.pending_reservations = None;
    }

    pub fn begin_candidate_commit(&mut self) {
        self.committed_candidates = None;
        self.pending_reservations = None;
    }

    pub fn discard_candidate_commit(&mut self) {
        self.committed_candidates = None;
        self.pending_reservations = None;
    }

    pub fn candidate_checkpoint(&self) -> CandidateCheckpointData {
        let (has_candidates, candidates) = match &self.committed_candidates {
            Some(list) => (true, list.iter().map(|&id| id as f64).collect()),
            None => (false, Vec::new()),
        };
        let (has_reservations, reservation_ids, reservation_deltas) = match &self.pending_reservations {
            Some(list) => (
                true,
                list.iter().map(|(id, _)| *id as f64).collect(),
                list.iter().map(|(_, d)| *d as f64).collect(),
            ),
            None => (false, Vec::new(), Vec::new()),
        };
        CandidateCheckpointData {
            has_candidates,
            candidates,
            has_reservations,
            reservation_ids,
            reservation_deltas,
        }
    }

    pub fn restore_candidate_checkpoint(&mut self, cp: Option<&CandidateCheckpointData>) {
        let Some(cp) = cp else {
            self.committed_candidates = None;
            self.pending_reservations = None;
            return;
        };
        self.committed_candidates = if cp.has_candidates {
            Some(
                cp.candidates
                    .iter()
                    .filter(|v| is_safe_pos_int(**v))
                    .map(|v| *v as i64)
                    .collect(),
            )
        } else {
            None
        };
        self.pending_reservations = if cp.has_reservations {
            Some(
                cp.reservation_ids
                    .iter()
                    .zip(cp.reservation_deltas.iter())
                    .filter(|(id, d)| id.is_finite() && d.is_finite())
                    .map(|(id, d)| (*id as i64, *d as i64))
                    .collect(),
            )
        } else {
            None
        };
    }

    /// Returns `(changed_clan_ids, flipped_character_ids)`.
    pub fn commit_candidate_inputs(&mut self) -> (Vec<f64>, Vec<f64>) {
        let pending = self.committed_candidates.take();
        let mut notified_clans = Vec::new();
        if let Some(list) = pending {
            for clan_id in list {
                if self.recruitment.contains_key(&clan_id) {
                    let cid = clan_id as f64;
                    if self.changed(cid, "recruitment_input") {
                        notified_clans.push(cid);
                    }
                }
            }
        }
        let deltas = self.pending_reservations.take();
        let mut flipped = Vec::new();
        if let Some(list) = deltas {
            for (id, delta) in list {
                let before = self.active_reservations.get(&id).copied().unwrap_or(0);
                let after = (before + delta).max(0);
                if after > 0 {
                    self.active_reservations.insert(id, after);
                } else {
                    self.active_reservations.remove(&id);
                }
                if (before > 0) != (after > 0) {
                    flipped.push(id as f64);
                }
            }
        }
        (notified_clans, flipped)
    }

    pub fn watched_candidate(
        &self,
        class_id: f64,
        level: f64,
        available: bool,
        clan_id: f64,
    ) -> bool {
        if !available || self.recruitment.is_empty() || !is_safe_nonneg_int(class_id) || !level.is_finite() || !clan_id.is_finite() {
            return false;
        }
        let cid = class_id as i64;
        let Some(group) = self.recruitment_classes.get(&cid) else {
            return false;
        };
        for &id in group {
            if let Some(req) = self.recruitment.get(&id) {
                if (clan_id == 0.0 || clan_id == id as f64)
                    && level >= req.min_level
                    && level <= req.max_level
                {
                    return true;
                }
            }
        }
        false
    }

    fn push_committed_candidate(&mut self, clan_id: i64) {
        let list = self.committed_candidates.get_or_insert_with(Vec::new);
        if !list.contains(&clan_id) {
            list.push(clan_id);
        }
    }

    pub fn candidate_input(
        &mut self,
        class_id: f64,
        level: f64,
        available: bool,
        clan_id: f64,
        skill_id: Option<f64>,
    ) {
        if !self.watched_candidate(class_id, level, available, clan_id) {
            return;
        }
        if let Some(sid) = skill_id {
            if !sid.is_finite() || !self.relevant_skills.contains(&f64_key(sid)) {
                return;
            }
        }
        let cid = class_id as i64;
        let Some(group) = self.recruitment_classes.get(&cid).cloned() else {
            return;
        };
        for id in group {
            let Some(req) = self.recruitment.get(&id) else {
                continue;
            };
            if (clan_id != 0.0 && clan_id != id as f64)
                || level < req.min_level
                || level > req.max_level
            {
                continue;
            }
            if let Some(sid) = skill_id {
                if let Some(ref req_skills) = req.skill_ids {
                    if !req_skills.contains(&f64_key(sid)) {
                        continue;
                    }
                }
            }
            self.push_committed_candidate(id);
        }
    }

    pub fn recipe_input(
        &mut self,
        class_id: f64,
        level: f64,
        available: bool,
        clan_id: f64,
        recipe_id: f64,
    ) {
        if !self.watched_candidate(class_id, level, available, clan_id) {
            return;
        }
        let cid = class_id as i64;
        let Some(group) = self.recruitment_classes.get(&cid).cloned() else {
            return;
        };
        let rkey = f64_key(recipe_id);
        for id in group {
            let Some(req) = self.recruitment.get(&id) else {
                continue;
            };
            if (clan_id == 0.0 || clan_id == id as f64)
                && level >= req.min_level
                && level <= req.max_level
                && req.recipe_ids.contains(&rkey)
            {
                self.push_committed_candidate(id);
            }
        }
    }

    pub fn saved_capabilities_diff(
        &mut self,
        class_id: f64,
        level: f64,
        available: bool,
        clan_id: f64,
        before_pairs: &[(f64, String)],
        after_pairs: &[(f64, String)],
    ) {
        if !self.watched_candidate(class_id, level, available, clan_id) {
            return;
        }
        let mut previous: HashMap<u64, (f64, String)> = HashMap::with_capacity(before_pairs.len());
        let mut prev_order: Vec<u64> = Vec::with_capacity(before_pairs.len());
        for (sid, sig) in before_pairs {
            let key = f64_key(*sid);
            if !previous.contains_key(&key) {
                prev_order.push(key);
            }
            previous.insert(key, (*sid, sig.clone()));
        }
        for (sid, sig) in after_pairs {
            let key = f64_key(*sid);
            let same = previous
                .get(&key)
                .is_some_and(|(_, prev_sig)| prev_sig == sig);
            if !same {
                self.candidate_input(class_id, level, available, clan_id, Some(*sid));
            }
            previous.remove(&key);
        }
        for key in prev_order {
            if let Some((sid, _)) = previous.remove(&key) {
                self.candidate_input(class_id, level, available, clan_id, Some(sid));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn committed_member_apply(
        &mut self,
        clan_id: f64,
        character_id: f64,
        prev_sp: f64,
        after_sp: f64,
        prev_level: f64,
        after_level: f64,
        prev_backoffs: &[(String, String)],
        next_backoffs: &[(String, String)],
        flipped_item_ids: &[f64],
    ) -> Vec<(f64, String)> {
        if !is_safe_pos_int(clan_id) {
            return Vec::new();
        }
        let cid_int = clan_id as i64;
        let backoff_changed = if let Some(req) = self.recruitment.get(&cid_int) {
            if req.source_ids.is_empty() {
                false
            } else {
                let prev_rel: Vec<&str> = prev_backoffs
                    .iter()
                    .filter(|(spot, _)| req.source_ids.iter().any(|s| s == spot))
                    .map(|(_, json)| json.as_str())
                    .collect();
                let next_rel: Vec<&str> = next_backoffs
                    .iter()
                    .filter(|(spot, _)| req.source_ids.iter().any(|s| s == spot))
                    .map(|(_, json)| json.as_str())
                    .collect();
                prev_rel != next_rel
            }
        } else {
            false
        };
        let item_flipped = flipped_item_ids
            .iter()
            .any(|&item_id| self.tracks(clan_id, item_id));
        let mut events = Vec::new();
        if backoff_changed && self.changed(clan_id, "recruitment_input") {
            events.push((clan_id, "recruitment_input".to_string()));
        }
        if let Some(sp_clan_id) = self.leader_sp_changed(character_id, prev_sp, after_sp) {
            events.push((sp_clan_id, "leader_sp".to_string()));
        }
        if after_level.is_finite() && prev_level.is_finite() && after_level > prev_level {
            if self.changed(clan_id, "member_level") {
                events.push((clan_id, "member_level".to_string()));
            }
        }
        if item_flipped && self.changed(clan_id, "member_item") {
            events.push((clan_id, "member_item".to_string()));
        }
        events
    }

    pub fn drain(&mut self, limit: f64) -> Vec<(f64, Vec<String>)> {
        let cap = if limit.is_nan() {
            0usize
        } else if limit.is_infinite() {
            if limit.is_sign_positive() {
                self.dirty_order.len()
            } else {
                0
            }
        } else if limit <= 0.0 {
            0
        } else {
            (limit.floor() as usize).min(self.dirty_order.len())
        };

        let mut result = Vec::with_capacity(cap);
        for _ in 0..cap {
            let Some(id) = self.dirty_order.pop_front() else {
                break;
            };
            if let Some(causes) = self.dirty_causes.remove(&id) {
                result.push((id as f64, causes));
            }
        }
        result
    }

    pub fn pending(&self) -> usize {
        self.dirty_causes.len()
    }

    pub fn stop(&mut self) {
        self.dirty_order.clear();
        self.dirty_causes.clear();
        self.proof_waiters_order.clear();
        self.proof_waiters_set.clear();
        self.clan_items_order.clear();
        self.clan_items_sets.clear();
        self.clan_leaders.clear();
        self.leaders.clear();
        self.recruitment.clear();
        self.recruitment_classes.clear();
        self.committed_candidates = None;
    }
}

// ============================================================================
// Unit tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn test_palette() -> Vec<i32> {
        let mut p = vec![0i32; 512 * 3];
        // idx 1 = gold, idx 2 = dark, idx 3 = background, idx 4 = blue
        let entries = [
            (1, [253, 217, 112]),
            (2, [25, 12, 21]),
            (3, [10, 30, 110]),
            (4, [124, 186, 253]),
        ];
        for (idx, rgb) in entries {
            p[idx * 3] = rgb[0];
            p[idx * 3 + 1] = rgb[1];
            p[idx * 3 + 2] = rgb[2];
        }
        p
    }

    #[test]
    fn monogram_normalize_and_tokens_parity() {
        assert_eq!(normalize_monogram(" l ").as_deref(), Some("L"));
        assert_eq!(normalize_monogram("").as_deref(), Some(""));
        assert_eq!(normalize_monogram("   ").as_deref(), Some(""));
        assert_eq!(normalize_monogram("LL"), None);
        assert_eq!(normalize_monogram("7"), None);

        assert_eq!(normalize_monogram_color("").as_deref(), Some("gold"));
        assert_eq!(normalize_monogram_color("blue").as_deref(), Some("blue"));
        assert_eq!(normalize_monogram_color("constructor"), None);

        let palette = test_palette();
        let gold_tokens: HashMap<i32, u32> = monogram_tokens("L", &palette, 16, 12, "gold")
            .into_iter()
            .collect();
        assert_eq!(gold_tokens.get(&(2 * 16 + 4)), Some(&1));

        let blue_tokens: HashMap<i32, u32> = monogram_tokens("L", &palette, 16, 12, "blue")
            .into_iter()
            .collect();
        assert_eq!(blue_tokens.len(), 72);
        assert_eq!(blue_tokens.get(&(16 + 3)), Some(&2));
        assert!(!blue_tokens.contains_key(&0));
    }

    #[test]
    fn tessera_sampling_and_base64_parity() {
        let palette = test_palette();
        let mut tokens = vec![0i64; TESSERA_BATCH * TESSERA_PIXELS];
        let text = vec![0.0f32; 24 * 512];
        let pooled = vec![0.0f32; 512];
        let mut text_batch = vec![0.0f32; TESSERA_BATCH * text.len()];
        let mut pooled_batch = vec![0.0f32; TESSERA_BATCH * pooled.len()];
        let mut remaining = vec![0.0f32; TESSERA_BATCH];
        let mut unconditional = vec![0u8; TESSERA_BATCH];

        let editable = tessera_init(
            &palette,
            "L",
            "blue",
            &text,
            &pooled,
            &mut tokens,
            &mut text_batch,
            &mut pooled_batch,
            &mut remaining,
            &mut unconditional,
        );
        assert_eq!(editable, 192 - 72);
        assert!((remaining[0] - (120.0 / 256.0)).abs() < 1e-6);

        let mut logits = vec![-1000.0f32; TESSERA_BATCH * TESSERA_PIXELS * TESSERA_COLORS];
        for i in (3..logits.len()).step_by(TESSERA_COLORS) {
            logits[i] = 0.0;
        }
        let mut probabilities = vec![0.0f32; logits.len()];
        let randoms = vec![0.5f64; TESSERA_VARIANTS * 192 * 2];

        for step in 1..=TESSERA_STEPS as u32 {
            tessera_step(
                step,
                editable,
                &logits,
                &mut tokens,
                &mut remaining,
                &mut probabilities,
                &randoms,
            );
        }
        let encoded = tessera_to_base64(&tokens, &palette);
        assert_eq!(encoded.len(), 4);
        // Verify first variant has 192*4 bytes base64 -> length 1024 chars
        assert_eq!(encoded[0].len(), 1024);
        assert_eq!(encoded[0], encoded[1]);
    }

    #[test]
    fn candidate_fingerprint_and_stall_nan_safety() {
        let fp = candidate_fingerprint(&CandidateFingerprintInput {
            clan_id: 77.0,
            clan_level: 3.0,
            state_updated_at: 1.0,
            warehouse_revision: 0.0,
            prev_goal_key: String::new(),
            prev_goal_status: String::new(),
            prev_goal_updated_at: 0.0,
            members: vec![FpMember {
                member_id: 701.0,
                level: 40.0,
                simulation_revision: 1.0,
                phase: "cold".to_string(),
                party_id: String::new(),
                equipped: vec![
                    FpEquippedItem {
                        self_id: 2002.0,
                        slot: 8.0,
                        rank: "c".to_string(),
                    },
                    FpEquippedItem {
                        self_id: 1001.0,
                        slot: 7.0,
                        rank: "d".to_string(),
                    },
                ],
            }],
        });
        assert_eq!(fp, "77:3:1:0:::0:701.40.1.cold..1001.7.d,2002.8.c");

        let ranked = ranked_candidates(
            77.0,
            &[
                MemberPlanIn {
                    member_id: 1.0,
                    member_name: "A".to_string(),
                    level: 40.0,
                    has_level: true,
                    phase: "cold".to_string(),
                    role: "dps".to_string(),
                    has_plan: true,
                    is_acquisition: true,
                    priority: f64::NAN,
                    plan_priority: 400.0,
                    route_kind: "farm".to_string(),
                    target_self_id: 10.0,
                    target_name: "X".to_string(),
                    target_slot: 7.0,
                    grade: "d".to_string(),
                    plan_status: "active".to_string(),
                    expected_kills: 10.0,
                    expected_effort: None,
                    party_need: "solo_ok".to_string(),
                    reason: String::new(),
                    party_need_reason: String::new(),
                    source: None,
                    market: None,
                },
                MemberPlanIn {
                    member_id: 2.0,
                    member_name: "B".to_string(),
                    level: 40.0,
                    has_level: true,
                    phase: "cold".to_string(),
                    role: "tank".to_string(),
                    has_plan: true,
                    is_acquisition: true,
                    priority: 50.0,
                    plan_priority: 400.0,
                    route_kind: "farm".to_string(),
                    target_self_id: 20.0,
                    target_name: "Y".to_string(),
                    target_slot: 7.0,
                    grade: "d".to_string(),
                    plan_status: "active".to_string(),
                    expected_kills: 10.0,
                    expected_effort: None,
                    party_need: "solo_ok".to_string(),
                    reason: String::new(),
                    party_need_reason: String::new(),
                    source: None,
                    market: None,
                },
            ],
            &PrevGoalRef::default(),
            8.0,
        );
        // NaN sorts last even in descending order
        assert_eq!(ranked[0].member_id, 2.0);
        assert_eq!(ranked[1].member_id, 1.0);
    }

    #[test]
    fn clan_brain_and_title_brain_ttl_and_reuse() {
        let mut brain = ClanBrainStore::default();
        let cands = vec![
            BrainCandidateStub {
                id: "c1".to_string(),
                route_kind: "farm".to_string(),
            },
            BrainCandidateStub {
                id: "c2".to_string(),
                route_kind: "craft".to_string(),
            },
        ];
        let p1 = brain.choose_preflight(1000.0, true, "snap1", 991.0, &cands, Some("c1"), true, true);
        assert_eq!(p1.action, "start");
        assert_eq!(p1.key, "clan-action:991");

        let (src, cid, route, reason) = brain.commit_resolution(
            &p1.key,
            true,
            true,
            Some("c2"),
            Some("craft"),
            Some("better_value"),
            &cands,
            Some("c1"),
            "failed",
            12.0,
        );
        assert_eq!(src, "llm");
        assert_eq!(cid.as_deref(), Some("c2"));
        assert_eq!(route.as_deref(), Some("craft"));
        assert_eq!(reason, "better_value");

        // Reuse with different snapshot key but same action_id
        let p2 = brain.choose_preflight(2000.0, true, "snap2", 991.0, &cands, Some("c1"), true, true);
        assert_eq!(p2.action, "reuse_llm");
        assert_eq!(p2.candidate_id.as_deref(), Some("c2"));

        // Stale candidate fallback
        let p3 = brain.choose_preflight(2500.0, true, "snap3", 991.0, &cands[0..1], Some("c1"), true, true);
        assert_eq!(p3.action, "fallback");
        assert_eq!(p3.reason_code, "decision_candidate_stale");
        assert_eq!(p3.candidate_id.as_deref(), Some("c1"));

        let mut tb = TitleBrainStore::default();
        let t1 = tb.choose_preflight("tkey", 1000.0, true, true);
        assert_eq!(t1.action, "start");
        tb.commit_resolution("tkey", 1100.0, true, false, Some("provider_error"), 0.0, 0.0, 0.0, 5.0);
        // Failed TTL is 30_000ms: still cached at +29_999ms, expired at +30_000ms
        assert_eq!(tb.choose_preflight("tkey", 31_099.0, true, true).action, "reuse");
        let t_expired = tb.choose_preflight("tkey", 31_100.0, true, true);
        assert_eq!(t_expired.action, "start");
        assert_eq!(t_expired.evicted_keys, vec!["tkey".to_string()]);
    }

    #[test]
    fn review_store_order_checkpoints_and_sp_matching() {
        let mut store = ReviewStore::new(1419.0);
        store.track(&TrackClanInput {
            clan_id: 10.0,
            level: 0.0,
            mode: "autonomous".to_string(),
            leader_id: 101.0,
            required_sp: Some(30000.0),
            cash_level_goal: true,
            wanted_item_ids: vec![1864.0, 1880.0],
            watch_demand: Some(WatchDemandInput {
                class_ids: vec![15.0],
                status: "active".to_string(),
                min_level: 40.0,
                max_level: 60.0,
                recipe_ids: vec![501.0],
                source_ids: vec!["spot:a".to_string()],
                skill_ids: None,
            }),
        });

        // NaN / undefined SP must not trigger leader_sp
        assert_eq!(store.leader_sp_changed(101.0, f64::NAN, 35000.0), None);
        assert_eq!(store.leader_sp_changed(101.0, 29000.0, 30000.0), Some(10.0));

        // Checkpoint & restore inside transaction
        store.begin_candidate_commit();
        store.recipe_input(15.0, 45.0, true, 0.0, 501.0);
        store.record_reservation_delta(999.0, 1.0);
        let cp = store.candidate_checkpoint();
        store.record_reservation_delta(999.0, -1.0);
        store.restore_candidate_checkpoint(Some(&cp));
        let (notified, flipped) = store.commit_candidate_inputs();
        assert_eq!(notified, vec![10.0]);
        assert_eq!(flipped, vec![999.0]);
        assert!(store.is_operation_reserved(999.0));

        // Drain preserves clan insertion order and cause insertion order
        store.changed(20.0, "board");
        let drained = store.drain(64.0);
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].0, 10.0);
        assert_eq!(drained[0].1, vec!["leader_sp".to_string(), "recruitment_input".to_string()]);
        assert_eq!(drained[1].0, 20.0);
        assert_eq!(drained[1].1, vec!["board".to_string()]);
    }

    #[test]
    fn stall_goal_key_and_expected_effort_and_monogram_negative_coords() {
        // expected_effort: Some(0.0) (from null) stays 0.0, None falls back to expected_kills.
        let mut plan = MemberPlanIn {
            member_id: 1.0,
            member_name: "A".to_string(),
            level: 40.0,
            has_level: true,
            phase: "cold".to_string(),
            role: "dps".to_string(),
            has_plan: true,
            is_acquisition: true,
            priority: 100.0,
            plan_priority: 400.0,
            route_kind: "farm".to_string(),
            target_self_id: 10.0,
            target_name: "X".to_string(),
            target_slot: 7.0,
            grade: "d".to_string(),
            plan_status: "active".to_string(),
            expected_kills: 25.0,
            expected_effort: Some(0.0),
            party_need: "solo_ok".to_string(),
            reason: String::new(),
            party_need_reason: String::new(),
            source: None,
            market: None,
        };
        let c_null = ranked_candidates(1.0, &[plan.clone()], &PrevGoalRef::default(), 8.0);
        assert_eq!(c_null[0].route.expected_effort, 0.0);
        plan.expected_effort = None;
        let c_undef = ranked_candidates(1.0, &[plan], &PrevGoalRef::default(), 8.0);
        assert_eq!(c_undef[0].route.expected_effort, 25.0);

        // empty goalKey must not match missing clanPartyObjective.clanGoalKey.
        let stall = goal_stall_assessment(&GoalStallInput {
            has_prev_goal: true,
            prev_goal_type: "equipment".to_string(),
            prev_goal_status: "executing".to_string(),
            prev_goal_key: String::new(),
            prev_goal_progress_at: 9900.0,
            prev_goal_created_at: 9900.0,
            prev_goal_updated_at: 9900.0,
            prev_goal_assigned_member_ids: vec![1.0],
            now: 10000.0,
            hard_stall_ms: 600_000.0,
            party_stall_ms: 1000.0,
            members: vec![StallMemberIn {
                member_id: 1.0,
                party_id: String::new(),
                spot_id: String::new(),
                has_objective: true,
                has_objective_goal_key: false,
                objective_goal_key: String::new(),
                objective_priority: "required".to_string(),
                objective_status: "open".to_string(),
                objective_last_matched_at: 0.0,
            }],
            current_candidate: Some(StallCurrentCandidateIn {
                route_available: true,
                party_need: "solo_ok".to_string(),
                source_spot_id: String::new(),
            }),
        });
        assert!(!stall.stalled);

        // negative pixel coordinates are emitted by monogram_tokens for narrow grids.
        let palette = test_palette();
        let narrow = monogram_tokens("M", &palette, 8, 8, "gold");
        assert!(narrow.iter().any(|&(pixel, _)| pixel < 0));

        // committed_member_apply single-hop backoff & flipped_item_ids check.
        let mut store = ReviewStore::new(1419.0);
        store.track(&TrackClanInput {
            clan_id: 10.0,
            level: 0.0,
            mode: "autonomous".to_string(),
            leader_id: 101.0,
            required_sp: Some(30000.0),
            cash_level_goal: false,
            wanted_item_ids: vec![1864.0],
            watch_demand: Some(WatchDemandInput {
                class_ids: vec![15.0],
                status: "active".to_string(),
                min_level: 1.0,
                max_level: 80.0,
                recipe_ids: vec![],
                source_ids: vec!["spot:a".to_string()],
                skill_ids: None,
            }),
        });
        let evs = store.committed_member_apply(
            10.0,
            101.0,
            100.0,
            200.0,
            10.0,
            10.0,
            &[],
            &[("spot:a".to_string(), "{\"spotId\":\"spot:a\"}".to_string())],
            &[1864.0],
        );
        assert_eq!(
            evs,
            vec![
                (10.0, "recruitment_input".to_string()),
                (10.0, "member_item".to_string())
            ]
        );
    }
}
