//! Pure-safe Rust port of `src/GameServer/Bot/Economy/DecisionSections.js`
//! (and the pure gating helpers it reads from `Situations`, `StatsPacket`,
//! `GearGradeRule`, `GearStall`, `Karma`, `KnowledgeLearning`, and `WishProviders`).
//!
//! Zero external dependencies, `#![forbid(unsafe_code)]`, zero `.unwrap()` /
//! `.expect()` / `panic!()` outside `#[cfg(test)]`.

use std::fmt::Write as _;

use crate::price_belief::fnv1a32;

// ============================================================================
// Constants
// ============================================================================

/// Activities considered field activities (`Situations.FIELD_ACTIVITIES`).
pub const FIELD_ACTIVITIES: &[&str] = &["hunting", "resting", "traveling"];

/// Trip reasons forced by world/party state rather than ordered by the bot's own leaf.
pub const FORCED_TRIPS: &[&str] = &[
    "unsafe_ground_evacuation",
    "death_pressure_replan",
    "party_spot_replan",
];

/// Supply line status: stock at or above its one-hour line (or no line).
pub const LINE_ABOVE: i32 = 0;
/// Supply line status: stock positive but below its one-hour line.
pub const LINE_BELOW: i32 = 1;
/// Supply line status: stock exhausted while a positive line applies.
pub const LINE_OUT: i32 = 2;

/// Minimum personal income-error floor (`KnowledgeLearning.INCOME_ERROR_FLOOR`).
pub const INCOME_ERROR_FLOOR: f64 = 0.03;

/// `Situations` place bitflags.
pub const PLACE_OPEN: u32 = 0;
pub const PLACE_WORK: u32 = 1;
pub const PLACE_REST: u32 = 2;
pub const PLACE_VISIT: u32 = 4;
pub const PLACE_STAND: u32 = 8;
pub const PLACE_FIELD: u32 = PLACE_WORK | PLACE_REST;
pub const PLACE_GATED: u32 = PLACE_FIELD | PLACE_VISIT | PLACE_STAND;

const FNV1A_OFFSET_BASIS: u32 = 0x811c_9dc5;
const STATS_PACKET_RATES_LEN: usize = 9;
const STATS_PACKET_VERDICT_IDX: usize = 2;
const BASELINE_MAX_DEPTH: usize = 8;

/// Input specification for a decision link (`DecisionSections.LINK_INPUTS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkSpec {
    pub discrete: &'static [&'static str],
    pub continuous: &'static [&'static str],
    pub events: &'static [&'static str],
}

/// `LINK_INPUTS.routeRows`.
pub const ROUTE_ROWS_LINK: LinkSpec = LinkSpec {
    discrete: &[
        "route.activity",
        "route.region",
        "route.loc",
        "route.scroll",
        "route.karma",
        "route.return",
        "route.travel",
    ],
    continuous: &[],
    events: &[],
};

/// Registered link input specifications (`DecisionSections.LINK_INPUTS`).
pub const LINK_INPUTS: &[(&str, LinkSpec)] = &[("routeRows", ROUTE_ROWS_LINK)];

/// Looks up a registered link specification by name.
pub fn link_inputs(name: &str) -> Option<&'static LinkSpec> {
    LINK_INPUTS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, spec)| spec)
}

// ============================================================================
// Pure RFC 6234 / FIPS 180-4 SHA-256
// ============================================================================

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

const SHA256_H0: [u32; 8] = [
    0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a,
    0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0_u32; 64];
    for (dst, chunk) in w[..16].iter_mut().zip(block.as_chunks::<4>().0) {
        *dst = u32::from_be_bytes(*chunk);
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

/// Computes raw 32-byte RFC 6234 SHA-256 digest.
pub fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    let mut state = SHA256_H0;
    let (blocks, rem) = bytes.as_chunks::<64>();
    for block in blocks {
        sha256_compress(&mut state, block);
    }
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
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

/// Computes lowercase 64-character RFC 6234 SHA-256 hex digest matching Node `crypto.createHash('sha256').digest('hex')`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = sha256_digest(bytes);
    let mut out = String::with_capacity(64);
    for &b in &digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

// ============================================================================
// JS Parity Float, JSON & Hash Helpers
// ============================================================================

#[inline]
fn nonnegative(value: f64) -> f64 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else {
        value
    }
}

#[inline]
fn clean_or_zero(value: f64) -> f64 {
    if value.is_nan() || value == 0.0 {
        0.0
    } else {
        value
    }
}

#[inline]
fn same_f64(a: f64, b: f64) -> bool {
    if a.is_nan() && b.is_nan() {
        true
    } else if a == 0.0 && b == 0.0 {
        a.is_sign_positive() == b.is_sign_positive()
    } else {
        a == b
    }
}

#[inline]
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() || b.is_sign_negative() {
            -0.0
        } else {
            0.0
        }
    } else if a < b {
        a
    } else {
        b
    }
}

#[inline]
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_positive() || b.is_sign_positive() {
            0.0
        } else {
            -0.0
        }
    } else if a > b {
        a
    } else {
        b
    }
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Formats a finite `f64` using ECMA-262 `Number::toString(10)` rules
/// (matching Node/V8 `JSON.stringify` for `-0`, `1e-6`, `1e-7`, `1e20`, `1e21`, etc.).
fn push_js_finite_f64(out: &mut String, value: f64) {
    if value == 0.0 {
        out.push('0');
        return;
    }
    let abs = if value < 0.0 {
        out.push('-');
        -value
    } else {
        value
    };
    let formatted = format!("{abs:e}");
    let Some((mant_str, exp_str)) = formatted.split_once('e') else {
        let _ = write!(out, "{abs}");
        return;
    };
    let Ok(exp) = exp_str.parse::<i32>() else {
        let _ = write!(out, "{abs}");
        return;
    };
    let mut digits = String::with_capacity(mant_str.len());
    for b in mant_str.bytes() {
        if b != b'.' {
            digits.push(b as char);
        }
    }
    let k = digits.len() as i32;
    let n = exp + 1;
    if k <= n && n <= 21 {
        out.push_str(&digits);
        for _ in 0..(n - k) {
            out.push('0');
        }
    } else if 0 < n && n < k {
        let split = n as usize;
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        for _ in 0..(-n) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let mut chars = digits.chars();
        if let Some(first) = chars.next() {
            out.push(first);
        }
        let rest = chars.as_str();
        if !rest.is_empty() {
            out.push('.');
            out.push_str(rest);
        }
        out.push('e');
        let sci_exp = n - 1;
        if sci_exp >= 0 {
            out.push('+');
            let _ = write!(out, "{sci_exp}");
        } else {
            let _ = write!(out, "{sci_exp}");
        }
    }
}

fn push_json_f64(out: &mut String, value: f64) {
    if !value.is_finite() {
        out.push_str("null");
    } else {
        push_js_finite_f64(out, value);
    }
}

/// Dynamic JS-compatible JSON/value representation for exact `hash` and `baseline_identity`.
#[derive(Debug, Clone, PartialEq)]
pub enum CanonicalValue {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<CanonicalValue>),
    Object(Vec<(String, CanonicalValue)>),
}

impl CanonicalValue {
    /// Serializes this value using exact JS `JSON.stringify` semantics.
    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        self.write_json_to(&mut out);
        out
    }

    /// Appends the JS `JSON.stringify` representation of this value to `out`.
    pub fn write_json_to(&self, out: &mut String) {
        match self {
            Self::Undefined | Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Number(n) => push_json_f64(out, *n),
            Self::String(s) => push_json_str(out, s),
            Self::Array(items) => {
                out.push('[');
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push(',');
                    }
                    item.write_json_to(out);
                }
                out.push(']');
            }
            Self::Object(entries) => {
                out.push('{');
                let mut wrote = false;
                for (key, val) in entries {
                    if matches!(val, Self::Undefined) {
                        continue;
                    }
                    if wrote {
                        out.push(',');
                    }
                    push_json_str(out, key);
                    out.push(':');
                    val.write_json_to(out);
                    wrote = true;
                }
                out.push('}');
            }
        }
    }

    fn is_truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Bool(b) => *b,
            Self::Number(n) => !n.is_nan() && *n != 0.0,
            Self::String(s) => !s.is_empty(),
            Self::Array(_) | Self::Object(_) => true,
        }
    }
}

/// Computes FNV-1a 32-bit hash over a pre-serialized JSON string.
#[inline]
pub fn hash_json_str(json: &str) -> u32 {
    fnv1a32(json, FNV1A_OFFSET_BASIS)
}

/// Computes `DecisionSections.hash(value)` (`fnv1a32(JSON.stringify(value))`).
pub fn hash(value: &CanonicalValue) -> u32 {
    hash_json_str(&value.to_json_string())
}

// ============================================================================
// Core Identity, Party, Route & Link Helpers
// ============================================================================

/// Resolves a character's string party ID (`DecisionSections.partyIdOf`).
pub fn party_id_of(party_nested_id: Option<&str>, top_party_id: Option<&str>) -> String {
    party_nested_id
        .filter(|s| !s.is_empty())
        .or_else(|| top_party_id.filter(|s| !s.is_empty()))
        .unwrap_or("")
        .to_string()
}

/// Returns the gear plan's active routed source spot for solo bots (`DecisionSections.routedSourceOf`).
pub fn routed_source_of(
    status: Option<&str>,
    routed_spot_id: Option<&str>,
    next_spot_id: Option<&str>,
    party_id: &str,
) -> Option<String> {
    if status != Some("active") || !party_id.is_empty() {
        return None;
    }
    let routed = routed_spot_id?;
    let next = next_spot_id?;
    if routed == next {
        Some(routed.to_string())
    } else {
        None
    }
}

/// Affordability threshold kind (`DecisionSections.affordAtOf`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AffordKind {
    Potions,
    Focus,
}

impl AffordKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Potions => "potions",
            Self::Focus => "focus",
        }
    }

    pub fn from_str_lossy(value: Option<&str>) -> Self {
        match value {
            Some("potions") => Self::Potions,
            _ => Self::Focus,
        }
    }
}

/// Armed affordability threshold (`baseline.affordAt`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AffordThreshold {
    pub at: f64,
    pub kind: AffordKind,
}

/// Money threshold portion of a saved baseline (`affordAt`, `bagAt`, `fundedAt`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MoneyBaseline {
    pub afford_at: Option<AffordThreshold>,
    pub bag_at: Option<f64>,
    pub funded_at: Option<f64>,
}

/// Evaluates money threshold crossings (`DecisionSections.moneyCrossings`).
pub fn money_crossings(
    wallet: f64,
    baseline: Option<&MoneyBaseline>,
    bag: Option<f64>,
) -> Vec<&'static str> {
    let mut names = Vec::new();
    let Some(base) = baseline else {
        return names;
    };
    if !wallet.is_finite() {
        return names;
    }
    let bag_val = bag.unwrap_or(wallet);
    if let Some(afford) = base.afford_at {
        if afford.at > 0.0 && wallet >= afford.at {
            names.push(match afford.kind {
                AffordKind::Potions => "goal_affordable:potions",
                AffordKind::Focus => "goal_affordable:focus",
            });
        }
    }
    if let Some(bag_at) = base.bag_at {
        if bag_at > 0.0 && bag_val >= bag_at && !names.contains(&"goal_affordable:focus") {
            names.push("goal_affordable:focus");
        }
    }
    if let Some(funded_at) = base.funded_at {
        if funded_at > 0.0 && wallet < funded_at {
            names.push("out_of_money");
        }
    }
    names
}

/// Drops passed money thresholds on a retained baseline (`DecisionSections.unspent`).
pub fn unspent(
    baseline: Option<&MoneyBaseline>,
    wallet: f64,
    bag: Option<f64>,
) -> Option<MoneyBaseline> {
    let base = baseline?;
    let bag_val = bag.unwrap_or(wallet);
    let reached = base
        .afford_at
        .is_some_and(|a| a.at > 0.0 && wallet >= a.at);
    let short = base
        .funded_at
        .is_some_and(|f| f > 0.0 && wallet < f);
    let paid = base.bag_at.is_some_and(|b| b > 0.0 && bag_val >= b);
    if !reached && !short && !paid {
        return Some(*base);
    }
    let mut kept = *base;
    if reached {
        kept.afford_at = None;
    }
    if short {
        kept.funded_at = None;
    }
    if paid {
        kept.bag_at = None;
    }
    Some(kept)
}

/// Cost of missing survival potions (`EquipmentIncomeRoute.drinksAt`).
#[inline]
pub fn drinks_at(line: f64, held: f64, list_price: f64) -> f64 {
    nonnegative(line - held) * nonnegative(list_price)
}

/// Potions stock check inputs for `afford_at_of`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PotionsStockInput {
    pub current: f64,
    pub line: f64,
    pub survival_price: f64,
}

/// Inputs for `afford_at_of`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AffordAtInput {
    pub potions: Option<PotionsStockInput>,
    pub weapon_bridge_price: Option<f64>,
    pub goal_budget: Option<f64>,
    pub planned_budget: Option<f64>,
    pub stock_budget: Option<f64>,
}

/// Computes the next wallet affordability threshold (`DecisionSections.affordAtOf`).
pub fn afford_at_of(input: &AffordAtInput, wallet: f64) -> Option<AffordThreshold> {
    if let Some(potions) = input.potions {
        if potions.current < potions.line {
            let at = drinks_at(potions.line, potions.current, potions.survival_price);
            if at > wallet {
                return Some(AffordThreshold {
                    at,
                    kind: AffordKind::Potions,
                });
            }
        }
    }
    if let Some(price) = input.weapon_bridge_price {
        if price > wallet {
            return Some(AffordThreshold {
                at: price,
                kind: AffordKind::Focus,
            });
        }
    }
    let mut best = f64::INFINITY;
    for cost in [input.goal_budget, input.planned_budget, input.stock_budget]
        .into_iter()
        .flatten()
    {
        if cost > wallet {
            best = js_min(best, cost);
        }
    }
    if best.is_finite() {
        Some(AffordThreshold {
            at: best,
            kind: AffordKind::Focus,
        })
    } else {
        None
    }
}

/// 3D point inside `EconomicTrip.routeInputs`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoutePoint {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

impl RoutePoint {
    fn write_json_to(self, out: &mut String) {
        out.push_str("{\"locX\":");
        push_json_f64(out, self.loc_x);
        out.push_str(",\"locY\":");
        push_json_f64(out, self.loc_y);
        out.push_str(",\"locZ\":");
        push_json_f64(out, self.loc_z);
        out.push('}');
    }
}

/// Travel descriptor inside `EconomicTrip.routeInputs`.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteTravel {
    pub town_name: Option<String>,
    pub arrival_activity: Option<String>,
    pub to: Option<RoutePoint>,
}

impl RouteTravel {
    fn write_json_to(&self, out: &mut String) {
        out.push_str("{\"townName\":");
        match &self.town_name {
            Some(s) => push_json_str(out, s),
            None => out.push_str("null"),
        }
        out.push_str(",\"arrivalActivity\":");
        match &self.arrival_activity {
            Some(s) => push_json_str(out, s),
            None => out.push_str("null"),
        }
        out.push_str(",\"to\":");
        match self.to {
            Some(pt) => pt.write_json_to(out),
            None => out.push_str("null"),
        }
        out.push('}');
    }
}

/// Normalized route inputs produced by `EconomicTrip.routeInputs`.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteInputs {
    pub activity: String,
    pub current_region: Option<String>,
    pub loc: Option<RoutePoint>,
    pub scroll_amount: f64,
    pub karma: f64,
    pub market_return_loc: Option<RoutePoint>,
    pub travel: Option<RouteTravel>,
}

/// Version signature produced by `DecisionSections.routeVersions`.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteVersions {
    pub route: u32,
    pub activity: String,
    pub region: Option<String>,
    pub loc: u32,
    pub scroll: f64,
    pub karma: f64,
    pub return_hash: u32,
    pub travel_hash: u32,
}

/// Computes `DecisionSections.routeVersions` from normalized `EconomicTrip.routeInputs`.
pub fn route_versions(route: &RouteInputs) -> RouteVersions {
    let mut loc_json = String::with_capacity(64);
    match route.loc {
        Some(pt) => pt.write_json_to(&mut loc_json),
        None => loc_json.push_str("null"),
    }
    let mut return_json = String::with_capacity(72);
    match route.market_return_loc {
        Some(pt) => {
            return_json.push_str("{\"loc\":");
            pt.write_json_to(&mut return_json);
            return_json.push('}');
        }
        None => return_json.push_str("null"),
    }
    let mut travel_json = String::with_capacity(112);
    match &route.travel {
        Some(tr) => tr.write_json_to(&mut travel_json),
        None => travel_json.push_str("null"),
    }
    let mut full_json = String::with_capacity(256);
    full_json.push_str("{\"activity\":");
    push_json_str(&mut full_json, &route.activity);
    full_json.push_str(",\"currentRegion\":");
    match &route.current_region {
        Some(r) => push_json_str(&mut full_json, r),
        None => full_json.push_str("null"),
    }
    full_json.push_str(",\"loc\":");
    full_json.push_str(&loc_json);
    full_json.push_str(",\"inventory\":{\"736\":{\"amount\":");
    push_json_f64(&mut full_json, route.scroll_amount);
    full_json.push_str("}},\"stats\":{\"karma\":");
    push_json_f64(&mut full_json, route.karma);
    full_json.push_str(",\"marketReturn\":");
    full_json.push_str(&return_json);
    full_json.push_str(",\"travel\":");
    full_json.push_str(&travel_json);
    full_json.push_str("}}");

    RouteVersions {
        route: hash_json_str(&full_json),
        activity: route.activity.clone(),
        region: route.current_region.clone(),
        loc: hash_json_str(&loc_json),
        scroll: route.scroll_amount,
        karma: route.karma,
        return_hash: hash_json_str(&return_json),
        travel_hash: hash_json_str(&travel_json),
    }
}

/// Typed field value for `moved_input`.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkValue {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
}

impl LinkValue {
    fn strict_ne(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) => false,
            (Self::Null, Self::Null) => false,
            (Self::Bool(a), Self::Bool(b)) => a != b,
            (Self::Num(a), Self::Num(b)) => a != b,
            (Self::Str(a), Self::Str(b)) => a != b,
            _ => true,
        }
    }

    fn to_js_number(&self) -> f64 {
        match self {
            Self::Undefined => f64::NAN,
            Self::Null => 0.0,
            Self::Bool(true) => 1.0,
            Self::Bool(false) => 0.0,
            Self::Num(n) => *n,
            Self::Str(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    0.0
                } else {
                    trimmed.parse::<f64>().unwrap_or(f64::NAN)
                }
            }
        }
    }
}

fn find_link_value<'a>(entries: &'a [(&str, LinkValue)], name: &str) -> &'a LinkValue {
    entries
        .iter()
        .rev()
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
        .unwrap_or(&LinkValue::Undefined)
}

/// Finds the first input in `spec` that moved between `before` and `now` (`DecisionSections.movedInput`).
pub fn moved_input_with_spec(
    spec: &LinkSpec,
    before: &[(&str, LinkValue)],
    now: &[(&str, LinkValue)],
    error: f64,
    bounds: &[(&str, [f64; 2])],
) -> &'static str {
    for &name in spec.discrete {
        if find_link_value(before, name).strict_ne(find_link_value(now, name)) {
            return name;
        }
    }
    for &name in spec.continuous {
        let was = find_link_value(before, name).to_js_number();
        let is = find_link_value(now, name).to_js_number();
        let range = bounds
            .iter()
            .rev()
            .find(|(k, _)| *k == name)
            .map(|(_, r)| *r);
        let moved = match range {
            Some([low, high]) => !(is >= low && is <= high),
            None => {
                let diff = (is - was).abs();
                let tol = was.abs() * error;
                !same_f64(was, is) && (diff > tol || diff.is_nan() || tol.is_nan())
            }
        };
        if moved {
            return name;
        }
    }
    ""
}

/// Finds the first input of registered `link` that moved between `before` and `now`.
pub fn moved_input(
    link: &str,
    before: &[(&str, LinkValue)],
    now: &[(&str, LinkValue)],
    error: f64,
    bounds: &[(&str, [f64; 2])],
) -> &'static str {
    let Some(spec) = link_inputs(link) else {
        return "";
    };
    moved_input_with_spec(spec, before, now, error, bounds)
}

/// Typed `routeRows` comparison over two [`RouteVersions`] snapshots.
pub fn moved_route_input(before: &RouteVersions, now: &RouteVersions) -> &'static str {
    if before.activity != now.activity {
        return "route.activity";
    }
    if before.region != now.region {
        return "route.region";
    }
    if before.loc != now.loc {
        return "route.loc";
    }
    if before.scroll != now.scroll {
        return "route.scroll";
    }
    if before.karma != now.karma {
        return "route.karma";
    }
    if before.return_hash != now.return_hash {
        return "route.return";
    }
    if before.travel_hash != now.travel_hash {
        return "route.travel";
    }
    ""
}

// ============================================================================
// Kit, Grade, Learning & Baseline Digest
// ============================================================================

/// Kit fields of a state view (`DecisionSections.kitView`).
#[derive(Debug, Clone, PartialEq)]
pub struct KitView {
    pub kit_hashes: Vec<u32>,
    pub gear: u32,
    pub craft_level: f64,
    pub craft_station_id: CanonicalValue,
    pub closes_towns: bool,
}

/// Inputs for `kit_view` and `kit`.
#[derive(Debug, Clone, PartialEq)]
pub struct KitViewInput {
    pub kit_hashes: Vec<u32>,
    pub gear: u32,
    pub craft_level: Option<f64>,
    pub dwarven_craft_level: Option<f64>,
    pub craft_station_id: CanonicalValue,
    pub karma: f64,
}

/// Builds a [`KitView`] (`DecisionSections.kitView`).
pub fn kit_view(input: &KitViewInput) -> KitView {
    let craft_level = clean_or_zero(
        input
            .craft_level
            .or(input.dwarven_craft_level)
            .unwrap_or(0.0),
    );
    KitView {
        kit_hashes: input.kit_hashes.clone(),
        gear: input.gear,
        craft_level,
        craft_station_id: input.craft_station_id.clone(),
        closes_towns: input.karma > 0.0,
    }
}

/// Computes `DecisionSections.kitFact(view)`.
pub fn kit_fact(view: &KitView) -> u32 {
    let hashes = CanonicalValue::Array(
        view.kit_hashes
            .iter()
            .map(|&h| CanonicalValue::Number(f64::from(h)))
            .collect(),
    );
    let payload = CanonicalValue::Array(vec![
        hashes,
        CanonicalValue::Number(view.craft_level),
        view.craft_station_id.clone(),
        CanonicalValue::Bool(false),
        CanonicalValue::Bool(view.closes_towns),
    ]);
    hash(&payload)
}

/// Computes `DecisionSections.kit(state)` from resolved combat-profile hashes & kit fields.
pub fn kit(input: &KitViewInput) -> u32 {
    kit_fact(&kit_view(input))
}

/// Returns `true` when the recorded `wishSections.build` kit fact changed (`DecisionSections.kitMoved`).
#[inline]
pub fn kit_moved(before_build: Option<u32>, after_build: Option<u32>) -> bool {
    before_build != after_build
}

/// Maps character level to C4 gear grade (`GearGradeRule.gradeForLevel`).
pub fn grade_for_level(level: f64) -> &'static str {
    let value = clean_or_zero(level);
    let value = if value == 0.0 { 1.0 } else { value };
    if value >= 76.0 {
        "s"
    } else if value >= 61.0 {
        "a"
    } else if value >= 52.0 {
        "b"
    } else if value >= 40.0 {
        "c"
    } else if value >= 20.0 {
        "d"
    } else {
        "none"
    }
}

/// Maps character level to learning stage grade (`KnowledgeLearning.gradeOfLevel`).
pub fn grade_of_level(level: f64) -> &'static str {
    let raw = clean_or_zero(level);
    let value = js_max(1.0, if raw == 0.0 { 1.0 } else { raw });
    if value >= 76.0 {
        "s"
    } else if value >= 61.0 {
        "a"
    } else if value >= 52.0 {
        "b"
    } else if value >= 40.0 {
        "c"
    } else if value >= 20.0 {
        "d"
    } else {
        "none"
    }
}

/// Exponential learning curve (`KnowledgeLearning.learnedError`).
pub fn learned_error(
    base: f64,
    floor: f64,
    points: f64,
    half_life: f64,
) -> Result<f64, &'static str> {
    let minimum = nonnegative(floor);
    let initial = js_max(minimum, clean_or_zero(base));
    if !initial.is_finite() || !minimum.is_finite() {
        return Err("learning errors must be finite");
    }
    if !half_life.is_finite() || half_life <= 0.0 {
        return Err("learning half-life must be positive");
    }
    let experience = nonnegative(points);
    Ok(minimum + (initial - minimum) * 0.5_f64.powf(experience / half_life))
}

/// Computes `DecisionSections.incomeError(state, persona)` given the stage `half_life`.
pub fn income_error(
    knowledge_enabled: bool,
    understanding: Option<f64>,
    lifelong_kills: Option<f64>,
    fights_won: Option<f64>,
    half_life: f64,
) -> Result<f64, &'static str> {
    if !knowledge_enabled {
        return Ok(0.0);
    }
    let understood = understanding.unwrap_or(0.3);
    let base = INCOME_ERROR_FLOOR + 0.25 * (1.0 - understood);
    let points = lifelong_kills.or(fights_won).unwrap_or(0.0);
    learned_error(base, INCOME_ERROR_FLOOR, points, half_life)
}

fn canonicalize_baseline(value: &CanonicalValue, depth: usize) -> Option<CanonicalValue> {
    if depth > BASELINE_MAX_DEPTH {
        return None;
    }
    match value {
        CanonicalValue::Null => Some(CanonicalValue::Null),
        CanonicalValue::Bool(b) => Some(CanonicalValue::Bool(*b)),
        CanonicalValue::String(s) => Some(CanonicalValue::String(s.clone())),
        CanonicalValue::Number(n) => {
            if n.is_finite() {
                Some(CanonicalValue::Number(*n))
            } else {
                None
            }
        }
        CanonicalValue::Undefined => None,
        CanonicalValue::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(canonicalize_baseline(item, depth + 1)?);
            }
            Some(CanonicalValue::Array(vec![
                CanonicalValue::String("array".to_string()),
                CanonicalValue::Array(out),
            ]))
        }
        CanonicalValue::Object(entries) => {
            let mut keys: Vec<(&String, &CanonicalValue)> = entries
                .iter()
                .filter(|(_, v)| !matches!(v, CanonicalValue::Undefined))
                .map(|(k, v)| (k, v))
                .collect();
            keys.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            let mut out = Vec::with_capacity(keys.len());
            for (k, v) in keys {
                let cv = canonicalize_baseline(v, depth + 1)?;
                out.push(CanonicalValue::Array(vec![
                    CanonicalValue::String(k.clone()),
                    cv,
                ]));
            }
            Some(CanonicalValue::Array(vec![
                CanonicalValue::String("object".to_string()),
                CanonicalValue::Array(out),
            ]))
        }
    }
}

/// Computes canonical SHA-256 hex digest of a baseline object (`DecisionSections.baselineIdentity`).
///
/// Returns `None` when `baseline` is not an object, exceeds depth 8, or contains
/// `Undefined` array elements or non-finite numbers (`NaN`/`Infinity`).
pub fn baseline_identity(baseline: &CanonicalValue) -> Option<String> {
    if !matches!(baseline, CanonicalValue::Object(_)) {
        return None;
    }
    let canonical = canonicalize_baseline(baseline, 0)?;
    let serialized = canonical.to_json_string();
    Some(sha256_hex(serialized.as_bytes()))
}

// ============================================================================
// Supply, Facts, Views & Snapshot
// ============================================================================

/// Pure `StatsPacket.lineOf(row, earning, kind)` helper.
pub fn packet_line_of(
    kit_rates: Option<&[f64]>,
    shots_per_hour: f64,
    potions_per_hour: f64,
    kind: &str,
) -> Option<f64> {
    let row = kit_rates?;
    if row.len() != STATS_PACKET_RATES_LEN || !row[0].is_finite() || !row[3].is_finite() {
        return None;
    }
    let verdict = row[STATS_PACKET_VERDICT_IDX];
    if kind == "shots" && (verdict < 1.0 || verdict.is_nan()) {
        return Some(0.0);
    }
    let raw_use = if kind == "shots" {
        shots_per_hour
    } else {
        potions_per_hour
    };
    Some(nonnegative(raw_use).ceil())
}

/// Evaluates one supply row's status (`LINE_ABOVE`, `LINE_BELOW`, or `LINE_OUT`).
#[inline]
pub fn supply_status(line: Option<f64>, count: f64) -> i32 {
    match line {
        Some(l) if l > 0.0 => {
            if count <= 0.0 {
                LINE_OUT
            } else if count < l {
                LINE_BELOW
            } else {
                LINE_ABOVE
            }
        }
        _ => LINE_ABOVE,
    }
}

/// One row of `DecisionSections.supplyOf`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupplyRow {
    pub kind: &'static str,
    pub item_id: f64,
    pub status: i32,
}

/// Inputs for `supply_of`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupplyInput<'a> {
    pub kit_rates: Option<&'a [f64]>,
    pub shots_per_hour: f64,
    pub potions_per_hour: f64,
    pub shot_id: f64,
    pub shot_inventory_amount: f64,
    pub shot_beginner_amount: f64,
    pub potion_id: f64,
    pub potion_inventory_amount: f64,
}

/// Computes `DecisionSections.supplyOf(state)` rows for shots and potions.
pub fn supply_of(input: &SupplyInput<'_>) -> [SupplyRow; 2] {
    let shot_line = packet_line_of(
        input.kit_rates,
        input.shots_per_hour,
        input.potions_per_hour,
        "shots",
    );
    let potion_line = packet_line_of(
        input.kit_rates,
        input.shots_per_hour,
        input.potions_per_hour,
        "potions",
    );
    let shot_count = nonnegative(input.shot_inventory_amount) + input.shot_beginner_amount;
    let potion_count = nonnegative(input.potion_inventory_amount);
    [
        SupplyRow {
            kind: "shots",
            item_id: input.shot_id,
            status: supply_status(shot_line, shot_count),
        },
        SupplyRow {
            kind: "potions",
            item_id: input.potion_id,
            status: supply_status(potion_line, potion_count),
        },
    ]
}

/// Encodes `[shots, potions]` supply statuses into a single integer (`DecisionSections.linesOf`).
#[inline]
pub fn lines_of(supply: &[SupplyRow]) -> i32 {
    let shots = supply.first().map_or(0, |r| r.status);
    let potions = supply.get(1).map_or(0, |r| r.status);
    shots * 3 + potions
}

/// Decodes one kind's place from `lines` (`DecisionSections.lineAt`).
#[inline]
pub fn line_at(lines: i32, kind: &str) -> i32 {
    if kind == "shots" {
        (f64::from(lines) / 3.0).floor() as i32
    } else {
        lines % 3
    }
}

/// Applies the `outleveledOn` gating rules around spot-table outleveled verdicts.
pub fn outleveled_on(
    earning_spot_id: Option<&str>,
    earning_outleveled: i32,
    state_spot_id: Option<&str>,
    party_id: &str,
    in_town_zone: bool,
    activity: Option<&str>,
    state_outleveled: i32,
) -> i32 {
    if earning_spot_id.is_some() {
        return earning_outleveled;
    }
    if state_spot_id.is_none() || !party_id.is_empty() || in_town_zone {
        return 0;
    }
    if !matches!(activity, Some("hunting" | "resting")) {
        return 0;
    }
    state_outleveled
}

/// One interaction memory or saved relation row.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RelationRow {
    pub target_id: Option<f64>,
    pub trust: Option<f64>,
    pub affinity: Option<f64>,
    pub hostility: Option<f64>,
    pub anger: Option<f64>,
}

/// Extracts `[friendTargetId, enemyTargetId]` (`DecisionSections.relationTargetIds`).
pub fn relation_target_ids(
    memory_relations: Option<&[RelationRow]>,
    stats_relations: &[RelationRow],
) -> [Option<f64>; 2] {
    let relations = memory_relations.unwrap_or(stats_relations);
    let friend = relations
        .iter()
        .find(|row| row.trust.or(row.affinity).unwrap_or(0.0) > 0.0)
        .and_then(|row| row.target_id);
    let enemy = relations
        .iter()
        .find(|row| row.hostility.or(row.anger).unwrap_or(0.0) > 0.0)
        .and_then(|row| row.target_id);
    [friend, enemy]
}

/// Inputs for `stores_of` (`DecisionSections.storesOf`).
#[derive(Debug, Clone, PartialEq)]
pub struct StoresInput {
    pub demand_keys: Option<Vec<String>>,
    pub request_identity: Option<String>,
    pub has_warehouse: bool,
    pub crystal_identity: Option<CanonicalValue>,
    pub dye_version: f64,
    pub clan_shot_refill: Option<CanonicalValue>,
}

/// Builds the canonical `stores` vector (`DecisionSections.storesOf`).
pub fn stores_of(input: &StoresInput) -> Vec<CanonicalValue> {
    let demand = match &input.demand_keys {
        Some(keys) => {
            CanonicalValue::Array(keys.iter().map(|k| CanonicalValue::String(k.clone())).collect())
        }
        None => CanonicalValue::Null,
    };
    let req_id = match &input.request_identity {
        Some(s) => CanonicalValue::String(s.clone()),
        None => CanonicalValue::Null,
    };
    let mut into = vec![demand, req_id, CanonicalValue::Bool(input.has_warehouse)];
    if let Some(crystals) = &input.crystal_identity {
        if crystals.is_truthy() {
            into.push(crystals.clone());
        }
    }
    let dyes_truthy = !input.dye_version.is_nan() && input.dye_version != 0.0;
    let refill_truthy = input
        .clan_shot_refill
        .as_ref()
        .is_some_and(CanonicalValue::is_truthy);
    if dyes_truthy || refill_truthy {
        let refill_val = match &input.clan_shot_refill {
            Some(v) if v.is_truthy() => v.clone(),
            _ => CanonicalValue::Null,
        };
        into.push(CanonicalValue::Array(vec![
            CanonicalValue::Number(input.dye_version),
            refill_val,
        ]));
    }
    into
}

/// Party view inside `StateView`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyView {
    pub party_id: Option<String>,
    pub role: Option<String>,
}

/// Hunting-round fact slice (`DecisionSections.roundView`).
#[derive(Debug, Clone, PartialEq)]
pub struct RoundView {
    pub grade: &'static str,
    pub outleveled: i32,
    pub kills: f64,
    pub stall: f64,
    pub supply: [SupplyRow; 2],
    pub bag_need: i32,
}

/// Dirty flags for incremental `round_view` updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RoundMoved {
    pub supply: bool,
    pub bag: bool,
}

/// Inputs for `round_view`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundViewInput<'a> {
    pub level: f64,
    pub outleveled: i32,
    pub fights_won: f64,
    pub stall_kills: f64,
    pub supply_input: SupplyInput<'a>,
    pub bag_need: i32,
}

/// Computes `DecisionSections.roundView(state, kitHashes, was, moved)`.
pub fn round_view(
    input: &RoundViewInput<'_>,
    was: Option<&RoundView>,
    moved: Option<RoundMoved>,
) -> RoundView {
    let supply = match was {
        Some(prev) if !moved.is_some_and(|m| m.supply) => prev.supply,
        _ => supply_of(&input.supply_input),
    };
    let bag_need = match was {
        Some(prev) if !moved.is_some_and(|m| m.bag) => prev.bag_need,
        _ => input.bag_need,
    };
    RoundView {
        grade: grade_for_level(input.level),
        outleveled: input.outleveled,
        kills: nonnegative(input.fights_won),
        stall: nonnegative(input.stall_kills),
        supply,
        bag_need,
    }
}

/// Full normalized state view (`DecisionSections.stateView`).
#[derive(Debug, Clone, PartialEq)]
pub struct StateView {
    pub kit: KitView,
    pub recipes: Option<Vec<i64>>,
    pub party: Option<PartyView>,
    pub clan_id: f64,
    pub relation_targets: Option<[Option<f64>; 2]>,
    pub relations: Vec<RelationRow>,
    pub activity: Option<String>,
    pub spot_id: Option<CanonicalValue>,
    pub dead: i32,
    pub risk_deaths: f64,
    pub recovery: f64,
    pub karma: i32,
    pub round: RoundView,
    pub outgrown: i32,
    pub stores: Vec<CanonicalValue>,
}

/// Resolved inputs for `state_view`.
#[derive(Debug, Clone, PartialEq)]
pub struct StateViewInput<'a> {
    pub kit_input: KitViewInput,
    pub recipes: Option<Vec<i64>>,
    pub party: Option<PartyView>,
    pub clan_id: f64,
    pub relations: Vec<RelationRow>,
    pub activity: Option<String>,
    pub spot_id: Option<CanonicalValue>,
    pub hp: Option<f64>,
    pub window_deaths: f64,
    pub recovery_level_penalty: f64,
    pub round_input: RoundViewInput<'a>,
    pub outgrown: i32,
    pub stores: Vec<CanonicalValue>,
}

/// Builds a [`StateView`] (`DecisionSections.stateView`).
pub fn state_view(input: &StateViewInput<'_>) -> StateView {
    let kit = kit_view(&input.kit_input);
    let dead = i32::from(
        input.activity.as_deref() == Some("dead") || input.hp.is_some_and(|hp| hp <= 0.0),
    );
    let karma = i32::from(input.kit_input.karma > 0.0);
    let round = round_view(&input.round_input, None, None);
    StateView {
        kit,
        recipes: input.recipes.clone(),
        party: input.party.clone(),
        clan_id: input.clan_id,
        relation_targets: None,
        relations: input.relations.clone(),
        activity: input.activity.clone(),
        spot_id: input.spot_id.clone(),
        dead,
        risk_deaths: nonnegative(input.window_deaths),
        recovery: nonnegative(input.recovery_level_penalty),
        karma,
        round,
        outgrown: input.outgrown,
        stores: input.stores.clone(),
    }
}

/// Compact fact record returned by `facts_of` and `semantic_facts`.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticFacts {
    pub build: u32,
    pub gear: u32,
    pub grade: &'static str,
    pub outleveled: i32,
    pub recipes: Option<u32>,
    pub relations: u32,
    pub clan: f64,
    pub party: u32,
    pub occupation: u32,
    pub dead: i32,
    pub risk_deaths: f64,
    pub recovery: f64,
    pub karma: i32,
    pub lines: i32,
    pub stores: u32,
    pub bag: u32,
    pub bag_need: i32,
    pub kills: f64,
    pub stall: f64,
    pub outgrown: i32,
}

impl SemanticFacts {
    /// Converts into a [`CanonicalValue::Object`] matching JS `factsOf` field names.
    pub fn to_canonical_object(&self) -> CanonicalValue {
        CanonicalValue::Object(vec![
            ("build".to_string(), CanonicalValue::Number(f64::from(self.build))),
            ("gear".to_string(), CanonicalValue::Number(f64::from(self.gear))),
            ("grade".to_string(), CanonicalValue::String(self.grade.to_string())),
            ("outleveled".to_string(), CanonicalValue::Number(f64::from(self.outleveled))),
            (
                "recipes".to_string(),
                match self.recipes {
                    Some(r) => CanonicalValue::Number(f64::from(r)),
                    None => CanonicalValue::Null,
                },
            ),
            ("relations".to_string(), CanonicalValue::Number(f64::from(self.relations))),
            ("clan".to_string(), CanonicalValue::Number(self.clan)),
            ("party".to_string(), CanonicalValue::Number(f64::from(self.party))),
            ("occupation".to_string(), CanonicalValue::Number(f64::from(self.occupation))),
            ("dead".to_string(), CanonicalValue::Number(f64::from(self.dead))),
            ("riskDeaths".to_string(), CanonicalValue::Number(self.risk_deaths)),
            ("recovery".to_string(), CanonicalValue::Number(self.recovery)),
            ("karma".to_string(), CanonicalValue::Number(f64::from(self.karma))),
            ("lines".to_string(), CanonicalValue::Number(f64::from(self.lines))),
            ("stores".to_string(), CanonicalValue::Number(f64::from(self.stores))),
            ("bag".to_string(), CanonicalValue::Number(f64::from(self.bag))),
            ("bagNeed".to_string(), CanonicalValue::Number(f64::from(self.bag_need))),
            ("kills".to_string(), CanonicalValue::Number(self.kills)),
            ("stall".to_string(), CanonicalValue::Number(self.stall)),
            ("outgrown".to_string(), CanonicalValue::Number(f64::from(self.outgrown))),
        ])
    }
}

/// Computes `DecisionSections.factsOf(view, memory)`.
pub fn facts_of(view: &StateView, memory_relations: Option<&[RelationRow]>) -> SemanticFacts {
    let build = kit_fact(&view.kit);
    let recipes = view.recipes.as_ref().map(|ids| {
        hash(&CanonicalValue::Array(
            ids.iter()
                .map(|&id| CanonicalValue::Number(id as f64))
                .collect(),
        ))
    });
    let [friend_id, enemy_id] = view
        .relation_targets
        .unwrap_or_else(|| relation_target_ids(memory_relations, &view.relations));
    let opt_num = |v: Option<f64>| match v {
        Some(n) => CanonicalValue::Number(n),
        None => CanonicalValue::Null,
    };
    let relations = hash(&CanonicalValue::Array(vec![
        CanonicalValue::Number(view.clan_id),
        opt_num(friend_id),
        opt_num(enemy_id),
    ]));
    let party = hash(&CanonicalValue::Array(vec![
        match &view.party {
            Some(PartyView {
                party_id: Some(id),
                ..
            }) => CanonicalValue::String(id.clone()),
            _ => CanonicalValue::Null,
        },
        match &view.party {
            Some(PartyView { role: Some(r), .. }) => CanonicalValue::String(r.clone()),
            _ => CanonicalValue::Null,
        },
    ]));
    let normalized_activity = match view.activity.as_deref() {
        Some("resting") => CanonicalValue::String("hunting".to_string()),
        Some(other) => CanonicalValue::String(other.to_string()),
        None => CanonicalValue::Null,
    };
    let occupation = hash(&CanonicalValue::Array(vec![
        view.spot_id.clone().unwrap_or(CanonicalValue::Null),
        normalized_activity,
    ]));
    let stores = hash(&CanonicalValue::Array(view.stores.clone()));
    let bag = hash(&CanonicalValue::Array(vec![CanonicalValue::Number(f64::from(
        view.round.bag_need,
    ))]));

    SemanticFacts {
        build,
        gear: view.kit.gear,
        grade: view.round.grade,
        outleveled: view.round.outleveled,
        recipes,
        relations,
        clan: view.clan_id,
        party,
        occupation,
        dead: view.dead,
        risk_deaths: view.risk_deaths,
        recovery: view.recovery,
        karma: view.karma,
        lines: lines_of(&view.round.supply),
        stores,
        bag,
        bag_need: view.round.bag_need,
        kills: view.round.kills,
        stall: view.round.stall,
        outgrown: view.outgrown,
    }
}

/// Computes `DecisionSections.semanticFacts(state, memory, recipes)`.
pub fn semantic_facts(
    input: &StateViewInput<'_>,
    memory_relations: Option<&[RelationRow]>,
) -> SemanticFacts {
    facts_of(&state_view(input), memory_relations)
}

/// Optional earning metadata read by `snapshot`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SnapshotEarningInput {
    pub at: Option<f64>,
    pub command: bool,
    pub facts_outleveled: Option<i32>,
}

/// Context inputs for `snapshot` (`DecisionSections.snapshot`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapshotContext<'a> {
    pub timestamp: f64,
    pub buy_order_escrow: f64,
    pub adena: f64,
    pub afford_input: AffordAtInput,
    pub bag_short: f64,
    pub leaf_budget: f64,
    pub earning_decided: Option<bool>,
    pub earning: Option<SnapshotEarningInput>,
    pub prior_at: Option<f64>,
    pub prior_outleveled: Option<i32>,
    pub supply_input: SupplyInput<'a>,
    pub fresh_outleveled: i32,
    pub knowledge_enabled: bool,
    pub understanding: Option<f64>,
    pub lifelong_kills: Option<f64>,
    pub fights_won: Option<f64>,
    pub income_half_life: f64,
}

/// Decision baseline produced by `DecisionSections.snapshot`.
#[derive(Debug, Clone, PartialEq)]
pub struct DecisionSnapshot {
    pub at: f64,
    pub money: MoneyBaseline,
    pub facts: SemanticFacts,
    pub income_error: f64,
}

impl DecisionSnapshot {
    /// Converts into a [`CanonicalValue::Object`] matching JS `snapshot` field names.
    pub fn to_canonical_object(&self) -> CanonicalValue {
        let mut entries = vec![("at".to_string(), CanonicalValue::Number(self.at))];
        if let Some(afford) = self.money.afford_at {
            entries.push((
                "affordAt".to_string(),
                CanonicalValue::Object(vec![
                    ("at".to_string(), CanonicalValue::Number(afford.at)),
                    (
                        "kind".to_string(),
                        CanonicalValue::String(afford.kind.as_str().to_string()),
                    ),
                ]),
            ));
        }
        if let Some(bag_at) = self.money.bag_at {
            entries.push(("bagAt".to_string(), CanonicalValue::Number(bag_at)));
        }
        if let Some(funded_at) = self.money.funded_at {
            entries.push(("fundedAt".to_string(), CanonicalValue::Number(funded_at)));
        }
        if let CanonicalValue::Object(fact_entries) = self.facts.to_canonical_object() {
            entries.extend(fact_entries);
        }
        entries.push((
            "incomeError".to_string(),
            CanonicalValue::Number(self.income_error),
        ));
        CanonicalValue::Object(entries)
    }
}

/// Builds a decision baseline snapshot (`DecisionSections.snapshot`).
pub fn snapshot(
    ctx: &SnapshotContext<'_>,
    mut facts: SemanticFacts,
) -> Result<DecisionSnapshot, &'static str> {
    let bag_budget = nonnegative(ctx.adena);
    let wallet = bag_budget + nonnegative(ctx.buy_order_escrow);
    let afford_at = afford_at_of(&ctx.afford_input, wallet);
    let raw_bag_at = clean_or_zero(ctx.bag_short);
    let bag_at = if raw_bag_at > bag_budget {
        Some(raw_bag_at)
    } else {
        None
    };
    let funded_at = if ctx.leaf_budget > 0.0 && ctx.leaf_budget <= wallet {
        Some(ctx.leaf_budget)
    } else {
        None
    };

    let prior_at = clean_or_zero(ctx.prior_at.unwrap_or(0.0));
    let earning_at = ctx
        .earning
        .and_then(|e| e.at)
        .unwrap_or(f64::NAN);
    let newly_commanded = ctx.earning.is_some_and(|e| e.command) && earning_at > prior_at;
    let kept_outleveled = match ctx.earning.and_then(|e| e.facts_outleveled) {
        Some(v) if earning_at > prior_at => v,
        _ => ctx.prior_outleveled.unwrap_or(0),
    };

    let supply = supply_of(&ctx.supply_input);
    facts.lines = lines_of(&supply);
    facts.outleveled = if ctx.earning_decided == Some(false) && !newly_commanded {
        kept_outleveled
    } else {
        ctx.fresh_outleveled
    };

    let err = income_error(
        ctx.knowledge_enabled,
        ctx.understanding,
        ctx.lifelong_kills,
        ctx.fights_won,
        ctx.income_half_life,
    )?;

    Ok(DecisionSnapshot {
        at: ctx.timestamp,
        money: MoneyBaseline {
            afford_at,
            bag_at,
            funded_at,
        },
        facts,
        income_error: err,
    })
}

// ============================================================================
// Decision Refusal & Occupation Planning
// ============================================================================

/// Validates a retained calculation against the state's published decision sequence,
/// leaf id, and wish focus (`DecisionSections.decisionRefusal`).
pub fn decision_refusal(
    stats_decision_seq: Option<f64>,
    stats_activity_leaf: Option<f64>,
    stats_wish_focus_0: Option<&str>,
    decision_seq: f64,
    activity_leaf: f64,
    focus: Option<&str>,
) -> &'static str {
    if clean_or_zero(stats_decision_seq.unwrap_or(0.0)) != decision_seq {
        return "decision_seq";
    }
    if clean_or_zero(stats_activity_leaf.unwrap_or(0.0)) != activity_leaf {
        return "activity_leaf";
    }
    if stats_wish_focus_0 != focus {
        return "wish_focus";
    }
    ""
}

/// Travel fields read by `occupation_planned`, `own_move`, and `leaf_visit`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TravelState {
    pub spot_id: Option<String>,
    pub arrival_activity: Option<String>,
    pub arrival_event: Option<String>,
    pub town_name: Option<String>,
    pub has_cause: bool,
    pub reason: Option<String>,
}

/// Character state fields read by `occupation_planned`, `own_move`, and `leaf_visit`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OccupationState {
    pub phase: Option<String>,
    pub activity: Option<String>,
    pub spot_id: Option<String>,
    pub current_region: Option<String>,
    pub trade_meeting: bool,
    pub party_market_return: bool,
    pub forced_market_cleanup: bool,
    pub has_market_return: bool,
    pub has_town_visit: bool,
    pub hunt_spot_id: Option<String>,
    pub travel: Option<TravelState>,
}

/// Held leaf fields read by `occupation_planned`, `leaf_visit`, and `leaf_trip`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LeafDescriptor {
    pub activity: Option<String>,
    pub spot_id: Option<String>,
    pub town: Option<String>,
}

/// Computes `Situations.place(state, before)`.
pub fn situations_place(state: &OccupationState, before_activity: Option<&str>) -> u32 {
    if state.phase.as_deref() != Some("cold") {
        return PLACE_OPEN;
    }
    if state.trade_meeting {
        return PLACE_STAND;
    }
    match state.activity.as_deref() {
        Some("hunting" | "traveling" | "grouped") => PLACE_WORK,
        Some("resting") => PLACE_REST,
        Some("shopping") => {
            if before_activity.is_some_and(|act| FIELD_ACTIVITIES.contains(&act)) {
                PLACE_OPEN
            } else {
                PLACE_VISIT
            }
        }
        _ => PLACE_STAND,
    }
}

/// Computes `Situations.gated(where)`.
#[inline]
pub fn situations_gated(where_bits: u32) -> bool {
    (where_bits & PLACE_GATED) != 0
}

/// Computes `Situations.field(where)`.
#[inline]
pub fn situations_field(where_bits: u32) -> bool {
    (where_bits & PLACE_FIELD) != 0
}

fn is_forced_trip(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| FORCED_TRIPS.contains(&r))
}

#[inline]
fn same_spot(spot_id: Option<&str>, planned: Option<&str>) -> bool {
    match (spot_id, planned) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Checks whether the character's current move is its own (`DecisionSections.ownMove`).
pub fn own_move(state: &OccupationState, where_bits: u32) -> bool {
    if state.activity.as_deref() == Some("shopping") {
        return !state.party_market_return;
    }
    if state.activity.as_deref() != Some("traveling") {
        return situations_field(where_bits);
    }
    let Some(travel) = &state.travel else {
        return false;
    };
    !travel.has_cause && !is_forced_trip(travel.reason.as_deref())
}

/// Checks whether a town trip belongs to `leaf` (`DecisionSections.leafTrip`).
pub fn leaf_trip(leaf: Option<&LeafDescriptor>, town: Option<&str>, forced: bool) -> bool {
    let Some(leaf) = leaf else {
        return false;
    };
    let Some(leaf_town) = leaf.town.as_deref() else {
        return false;
    };
    if leaf.activity.as_deref() == Some("hunting") || forced {
        return false;
    }
    town == Some(leaf_town)
}

/// Checks whether a far bot's town trip or visit was ordered by `leaf` (`DecisionSections.leafVisit`).
pub fn leaf_visit(state: &OccupationState, leaf: Option<&LeafDescriptor>) -> bool {
    let errand = state.forced_market_cleanup || state.party_market_return;
    if state.activity.as_deref() == Some("traveling") {
        let Some(travel) = &state.travel else {
            return false;
        };
        if travel.arrival_event.as_deref() != Some("arrived_town") {
            return false;
        }
        let forced = errand || travel.has_cause || is_forced_trip(travel.reason.as_deref());
        return leaf_trip(leaf, travel.town_name.as_deref(), forced);
    }
    state.activity.as_deref() == Some("shopping")
        && state.has_market_return
        && state.has_town_visit
        && leaf_trip(leaf, state.current_region.as_deref(), errand)
}

/// Checks whether `state`'s current occupation matches `leaf` (`DecisionSections.occupationPlanned`).
pub fn occupation_planned(state: &OccupationState, leaf: Option<&LeafDescriptor>) -> bool {
    let where_bits = situations_place(state, None);
    if own_move(state, where_bits) && situations_gated(where_bits) {
        return true;
    }
    let Some(leaf) = leaf else {
        return false;
    };
    let Some(leaf_activity) = leaf.activity.as_deref().filter(|a| !a.is_empty()) else {
        return false;
    };
    let hunt = leaf_activity == "hunting";
    let spot_id = if hunt {
        leaf.spot_id.as_deref().or(state.hunt_spot_id.as_deref())
    } else {
        None
    };
    if state.activity.as_deref() == Some("traveling") {
        let Some(travel) = &state.travel else {
            return false;
        };
        if hunt && spot_id.is_some() {
            return same_spot(travel.spot_id.as_deref(), spot_id)
                && travel.arrival_activity.as_deref() == Some("hunting")
                && travel.town_name.is_none();
        }
        return leaf_visit(state, Some(leaf));
    }
    if hunt {
        return spot_id.is_some()
            && matches!(state.activity.as_deref(), Some("hunting" | "resting"))
            && same_spot(state.spot_id.as_deref(), spot_id);
    }
    state.activity.as_deref() == Some(leaf_activity)
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_nist_golden_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 56-byte boundary (padding spills into 2nd 64-byte block)
        assert_eq!(
            sha256_hex(&[b'a'; 56]),
            "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a"
        );
    }

    #[test]
    fn hash_matches_js_json_stringify_fnv1a32() {
        // `JSON.stringify([])` = "[]"
        assert_eq!(hash(&CanonicalValue::Array(vec![])), hash_json_str("[]"));
        assert_eq!(hash_json_str(""), 2_166_136_261);
        assert_eq!(hash_json_str("57"), 2_330_020_773);
        // Negative zero, NaN, Infinity, undefined inside arrays/objects match JS JSON.stringify
        let arr = CanonicalValue::Array(vec![
            CanonicalValue::Number(-0.0),
            CanonicalValue::Number(f64::NAN),
            CanonicalValue::Number(f64::INFINITY),
            CanonicalValue::Undefined,
            CanonicalValue::Number(1e-7),
            CanonicalValue::Number(1e-6),
            CanonicalValue::Number(1e20),
            CanonicalValue::Number(1e21),
        ]);
        assert_eq!(
            arr.to_json_string(),
            "[0,null,null,null,1e-7,0.000001,100000000000000000000,1e+21]"
        );
        let obj = CanonicalValue::Object(vec![
            ("drop".to_string(), CanonicalValue::Undefined),
            ("keep".to_string(), CanonicalValue::Number(42.0)),
        ]);
        assert_eq!(obj.to_json_string(), "{\"keep\":42}");
    }

    #[test]
    fn baseline_identity_canonical_digest_and_edge_cases() {
        // Non-objects return None
        assert_eq!(baseline_identity(&CanonicalValue::Null), None);
        assert_eq!(baseline_identity(&CanonicalValue::Undefined), None);
        assert_eq!(baseline_identity(&CanonicalValue::Array(vec![])), None);
        assert_eq!(baseline_identity(&CanonicalValue::Number(1.0)), None);

        // Key order independence + undefined property omission
        let a = CanonicalValue::Object(vec![
            ("b".to_string(), CanonicalValue::Number(2.0)),
            ("ignored".to_string(), CanonicalValue::Undefined),
            (
                "a".to_string(),
                CanonicalValue::Array(vec![
                    CanonicalValue::Bool(true),
                    CanonicalValue::Null,
                    CanonicalValue::String("x".to_string()),
                ]),
            ),
        ]);
        let b = CanonicalValue::Object(vec![
            (
                "a".to_string(),
                CanonicalValue::Array(vec![
                    CanonicalValue::Bool(true),
                    CanonicalValue::Null,
                    CanonicalValue::String("x".to_string()),
                ]),
            ),
            ("b".to_string(), CanonicalValue::Number(-0.0 + 2.0)),
        ]);
        let expected_canon = r#"["object",[["a",["array",[true,null,"x"]]],["b",2]]]"#;
        assert_eq!(
            baseline_identity(&a),
            Some(sha256_hex(expected_canon.as_bytes()))
        );
        assert_eq!(baseline_identity(&a), baseline_identity(&b));

        // Non-finite numbers and undefined in array are rejected
        let bad_nan = CanonicalValue::Object(vec![(
            "x".to_string(),
            CanonicalValue::Number(f64::NAN),
        )]);
        let bad_inf = CanonicalValue::Object(vec![(
            "x".to_string(),
            CanonicalValue::Number(f64::INFINITY),
        )]);
        let bad_arr = CanonicalValue::Object(vec![(
            "x".to_string(),
            CanonicalValue::Array(vec![CanonicalValue::Undefined]),
        )]);
        assert_eq!(baseline_identity(&bad_nan), None);
        assert_eq!(baseline_identity(&bad_inf), None);
        assert_eq!(baseline_identity(&bad_arr), None);

        // Depth limit: depth 8 empty object allowed, depth 9 rejected
        let mut depth8 = CanonicalValue::Object(vec![]);
        for _ in 0..8 {
            depth8 = CanonicalValue::Object(vec![("k".to_string(), depth8)]);
        }
        assert!(baseline_identity(&depth8).is_some());

        let mut depth9 = CanonicalValue::Object(vec![("leaf".to_string(), CanonicalValue::Null)]);
        for _ in 0..8 {
            depth9 = CanonicalValue::Object(vec![("k".to_string(), depth9)]);
        }
        assert_eq!(baseline_identity(&depth9), None);
    }

    #[test]
    fn money_crossings_and_unspent_match_js_thresholds() {
        let base = MoneyBaseline {
            afford_at: Some(AffordThreshold {
                at: 1_662_000.0,
                kind: AffordKind::Focus,
            }),
            bag_at: Some(1_800_000.0),
            funded_at: Some(1_000_000.0),
        };
        assert!(money_crossings(f64::NAN, Some(&base), None).is_empty());
        assert!(money_crossings(f64::INFINITY, Some(&base), None).is_empty());
        assert_eq!(money_crossings(1_661_999.0, Some(&base), None), Vec::<&str>::new());
        assert_eq!(
            money_crossings(1_662_000.0, Some(&base), None),
            vec!["goal_affordable:focus"]
        );
        // Reaching both affordAt(focus) and bagAt does not duplicate goal_affordable:focus
        assert_eq!(
            money_crossings(2_000_000.0, Some(&base), Some(2_000_000.0)),
            vec!["goal_affordable:focus"]
        );
        // Potions affordAt + bagAt yields both potions and focus
        let potions_base = MoneyBaseline {
            afford_at: Some(AffordThreshold {
                at: 500.0,
                kind: AffordKind::Potions,
            }),
            bag_at: Some(600.0),
            funded_at: Some(1_000.0),
        };
        assert_eq!(
            money_crossings(700.0, Some(&potions_base), Some(700.0)),
            vec!["goal_affordable:potions", "goal_affordable:focus", "out_of_money"]
        );

        // unspent drops only passed thresholds
        let kept = unspent(Some(&potions_base), 700.0, Some(500.0)).unwrap();
        assert_eq!(kept.afford_at, None);
        assert_eq!(kept.bag_at, Some(600.0));
        assert_eq!(kept.funded_at, None);
        // NaN wallet leaves baseline untouched
        assert_eq!(unspent(Some(&base), f64::NAN, None), Some(base));
    }

    #[test]
    fn kit_moved_and_party_and_routed_source() {
        assert!(!kit_moved(None, None));
        assert!(!kit_moved(Some(123), Some(123)));
        assert!(kit_moved(Some(123), Some(456)));
        assert!(kit_moved(None, Some(123)));

        assert_eq!(party_id_of(Some("bgp_1"), Some("bgp_2")), "bgp_1");
        assert_eq!(party_id_of(Some(""), Some("bgp_2")), "bgp_2");
        assert_eq!(party_id_of(None, None), "");

        assert_eq!(
            routed_source_of(Some("active"), Some("-9_-19"), Some("-9_-19"), ""),
            Some("-9_-19".to_string())
        );
        assert_eq!(
            routed_source_of(Some("active"), Some("-9_-19"), Some("-9_-19"), "bgp_1"),
            None
        );
        assert_eq!(
            routed_source_of(Some("done"), Some("-9_-19"), Some("-9_-19"), ""),
            None
        );
    }

    #[test]
    fn line_at_lines_of_and_supply_of_edge_cases() {
        let mut rates = [0.0; 9];
        rates[0] = 1835.0; // shotId
        rates[2] = 2.0; // shotsCanRestock
        rates[3] = 1061.0; // potionId

        let rows = supply_of(&SupplyInput {
            kit_rates: Some(&rates),
            shots_per_hour: 120.0,
            potions_per_hour: 10.0,
            shot_id: 1835.0,
            shot_inventory_amount: 0.0,
            shot_beginner_amount: 0.0,
            potion_id: 1061.0,
            potion_inventory_amount: 5.0,
        });
        assert_eq!(rows[0].status, LINE_OUT);
        assert_eq!(rows[1].status, LINE_BELOW);
        let code = lines_of(&rows);
        assert_eq!(code, 2 * 3 + 1);
        assert_eq!(line_at(code, "shots"), LINE_OUT);
        assert_eq!(line_at(code, "potions"), LINE_BELOW);

        // No kit rates => LINE_ABOVE
        let no_rates = supply_of(&SupplyInput {
            kit_rates: None,
            shots_per_hour: 120.0,
            potions_per_hour: 10.0,
            shot_id: 1835.0,
            shot_inventory_amount: 0.0,
            shot_beginner_amount: 0.0,
            potion_id: 1061.0,
            potion_inventory_amount: 0.0,
        });
        assert_eq!(lines_of(&no_rates), 0);
        assert_eq!(line_at(0, "shots"), 0);
        assert_eq!(line_at(0, "potions"), 0);
    }

    #[test]
    fn facts_of_and_snapshot_outleveled_preservation() {
        let mut rates = [0.0; 9];
        rates[0] = 1835.0;
        rates[2] = 1.0;
        rates[3] = 1061.0;
        let supply_input = SupplyInput {
            kit_rates: Some(&rates),
            shots_per_hour: 50.0,
            potions_per_hour: 0.0,
            shot_id: 1835.0,
            shot_inventory_amount: 100.0,
            shot_beginner_amount: 0.0,
            potion_id: 1061.0,
            potion_inventory_amount: 0.0,
        };
        let view_input = StateViewInput {
            kit_input: KitViewInput {
                kit_hashes: vec![1, 2, 3, 4, 5, 6, 7],
                gear: 999,
                craft_level: None,
                dwarven_craft_level: Some(3.0),
                craft_station_id: CanonicalValue::Null,
                karma: 0.0,
            },
            recipes: Some(vec![10, 20]),
            party: None,
            clan_id: 9.0,
            relations: vec![
                RelationRow {
                    target_id: Some(101.0),
                    trust: Some(5.0),
                    ..Default::default()
                },
                RelationRow {
                    target_id: Some(202.0),
                    anger: Some(2.0),
                    ..Default::default()
                },
            ],
            activity: Some("resting".to_string()),
            spot_id: Some(CanonicalValue::String("-9_-19".to_string())),
            hp: Some(700.0),
            window_deaths: 0.0,
            recovery_level_penalty: 0.0,
            round_input: RoundViewInput {
                level: 26.0,
                outleveled: 0,
                fights_won: 12.0,
                stall_kills: 300.0,
                supply_input,
                bag_need: 0,
            },
            outgrown: 0,
            stores: vec![CanonicalValue::Null, CanonicalValue::Bool(false)],
        };
        let facts = semantic_facts(&view_input, None);
        assert_eq!(facts.grade, "d");
        assert_eq!(facts.gear, 999);
        assert_eq!(facts.lines, 0);
        assert!(facts.recipes.is_some());
        // resting normalizes to hunting in occupation hash
        let mut hunting_input = view_input.clone();
        hunting_input.activity = Some("hunting".to_string());
        assert_eq!(
            facts.occupation,
            semantic_facts(&hunting_input, None).occupation
        );

        // Non-earning build preserves prior outleveled: 0 even when fresh is 1
        let ctx_non_earning = SnapshotContext {
            timestamp: 200.0,
            buy_order_escrow: 0.0,
            adena: 1000.0,
            afford_input: AffordAtInput::default(),
            bag_short: 0.0,
            leaf_budget: 0.0,
            earning_decided: Some(false),
            earning: Some(SnapshotEarningInput {
                at: Some(100.0),
                command: false,
                facts_outleveled: Some(0),
            }),
            prior_at: Some(100.0),
            prior_outleveled: Some(0),
            supply_input,
            fresh_outleveled: 1,
            knowledge_enabled: true,
            understanding: Some(0.5),
            lifelong_kills: None,
            fights_won: Some(12.0),
            income_half_life: 500.0,
        };
        let snap = snapshot(&ctx_non_earning, facts.clone()).unwrap();
        assert_eq!(snap.facts.outleveled, 0);
        // Newly issued player command advances outleveled to fresh_outleveled (1)
        let mut ctx_cmd = ctx_non_earning;
        ctx_cmd.earning = Some(SnapshotEarningInput {
            at: Some(200.0),
            command: true,
            facts_outleveled: None,
        });
        let snap_cmd = snapshot(&ctx_cmd, facts).unwrap();
        assert_eq!(snap_cmd.facts.outleveled, 1);
    }

    #[test]
    fn facts_of_party_hashing_variants() {
        let supply_input = SupplyInput {
            kit_rates: None,
            shots_per_hour: 0.0,
            potions_per_hour: 0.0,
            shot_id: 1835.0,
            shot_inventory_amount: 0.0,
            shot_beginner_amount: 0.0,
            potion_id: 1061.0,
            potion_inventory_amount: 0.0,
        };
        let make_input = |party: Option<PartyView>| StateViewInput {
            kit_input: KitViewInput {
                kit_hashes: vec![1, 2, 3, 4, 5, 6, 7],
                gear: 0,
                craft_level: None,
                dwarven_craft_level: None,
                craft_station_id: CanonicalValue::Null,
                karma: 0.0,
            },
            recipes: None,
            party,
            clan_id: 0.0,
            relations: Vec::new(),
            activity: Some("hunting".to_string()),
            spot_id: None,
            hp: Some(100.0),
            window_deaths: 0.0,
            recovery_level_penalty: 0.0,
            round_input: RoundViewInput {
                level: 10.0,
                outleveled: 0,
                fights_won: 0.0,
                stall_kills: 0.0,
                supply_input,
                bag_need: 0,
            },
            outgrown: 0,
            stores: Vec::new(),
        };

        let expected_null = hash(&CanonicalValue::Array(vec![
            CanonicalValue::Null,
            CanonicalValue::Null,
        ]));
        let expected_p1_dps = hash(&CanonicalValue::Array(vec![
            CanonicalValue::String("p1".to_string()),
            CanonicalValue::String("dps".to_string()),
        ]));

        let f_none = semantic_facts(&make_input(None), None);
        assert_eq!(f_none.party, expected_null);

        let f_empty_party = semantic_facts(
            &make_input(Some(PartyView {
                party_id: None,
                role: None,
            })),
            None,
        );
        assert_eq!(f_empty_party.party, expected_null);

        let f_p1_dps = semantic_facts(
            &make_input(Some(PartyView {
                party_id: Some("p1".to_string()),
                role: Some("dps".to_string()),
            })),
            None,
        );
        assert_eq!(f_p1_dps.party, expected_p1_dps);
        assert_ne!(f_p1_dps.party, expected_null);
    }

    #[test]
    fn decision_refusal_and_occupation_planned() {
        assert_eq!(
            decision_refusal(Some(4.0), Some(9.0), Some("henna:42"), 4.0, 9.0, Some("henna:42")),
            ""
        );
        assert_eq!(
            decision_refusal(Some(5.0), Some(9.0), Some("henna:42"), 4.0, 9.0, Some("henna:42")),
            "decision_seq"
        );
        assert_eq!(
            decision_refusal(Some(4.0), Some(8.0), Some("henna:42"), 4.0, 9.0, Some("henna:42")),
            "activity_leaf"
        );
        assert_eq!(
            decision_refusal(Some(4.0), Some(9.0), None, 4.0, 9.0, Some("henna:42")),
            "wish_focus"
        );
        assert_eq!(
            decision_refusal(None, None, None, f64::NAN, 0.0, None),
            "decision_seq"
        );

        let cold_hunt = OccupationState {
            phase: Some("cold".to_string()),
            activity: Some("hunting".to_string()),
            spot_id: Some("-9_-19".to_string()),
            ..Default::default()
        };
        assert!(occupation_planned(&cold_hunt, None));

        let hot_hunt = OccupationState {
            phase: Some("hot".to_string()),
            activity: Some("hunting".to_string()),
            spot_id: Some("-9_-19".to_string()),
            ..Default::default()
        };
        let leaf = LeafDescriptor {
            activity: Some("hunting".to_string()),
            spot_id: Some("-9_-19".to_string()),
            town: None,
        };
        assert!(occupation_planned(&hot_hunt, Some(&leaf)));
        assert!(!occupation_planned(
            &hot_hunt,
            Some(&LeafDescriptor {
                activity: Some("hunting".to_string()),
                spot_id: Some("-1_-20".to_string()),
                town: None,
            })
        ));

        let town_leaf = LeafDescriptor {
            activity: Some("shopping".to_string()),
            spot_id: None,
            town: Some("Giran".to_string()),
        };
        assert!(leaf_trip(Some(&town_leaf), Some("Giran"), false));
        assert!(!leaf_trip(Some(&town_leaf), Some("Giran"), true));
        assert!(!leaf_trip(Some(&leaf), Some("Giran"), false));
    }

    #[test]
    fn route_versions_and_moved_input() {
        let route_a = RouteInputs {
            activity: "shopping".to_string(),
            current_region: Some("Giran".to_string()),
            loc: Some(RoutePoint {
                loc_x: 100.0,
                loc_y: 200.0,
                loc_z: -3000.0,
            }),
            scroll_amount: 1.0,
            karma: 0.0,
            market_return_loc: None,
            travel: None,
        };
        let mut route_b = route_a.clone();
        route_b.karma = 1.0;
        let va = route_versions(&route_a);
        let vb = route_versions(&route_b);
        assert_eq!(moved_route_input(&va, &va), "");
        assert_eq!(moved_route_input(&va, &vb), "route.karma");

        let before = vec![
            ("route.activity", LinkValue::Str("shopping".to_string())),
            ("route.region", LinkValue::Str("Giran".to_string())),
            ("route.karma", LinkValue::Num(0.0)),
        ];
        let after = vec![
            ("route.activity", LinkValue::Str("shopping".to_string())),
            ("route.region", LinkValue::Null),
            ("route.karma", LinkValue::Num(0.0)),
        ];
        assert_eq!(moved_input("routeRows", &before, &after, 0.0, &[]), "route.region");
        assert_eq!(moved_input("unknown", &before, &after, 0.0, &[]), "");

        // Continuous link spec bounds & error test
        let custom = LinkSpec {
            discrete: &[],
            continuous: &["w"],
            events: &[],
        };
        let cw_before = [("w", LinkValue::Num(100.0))];
        let cw_inside = [("w", LinkValue::Num(105.0))];
        let cw_outside = [("w", LinkValue::Num(111.0))];
        assert_eq!(moved_input_with_spec(&custom, &cw_before, &cw_inside, 0.1, &[]), "");
        assert_eq!(moved_input_with_spec(&custom, &cw_before, &cw_outside, 0.1, &[]), "w");
        assert_eq!(
            moved_input_with_spec(&custom, &cw_before, &cw_outside, 0.0, &[("w", [90.0, 120.0])]),
            ""
        );

        // Float sort uses total_cmp
        let mut floats = [3.0_f64, 1.0, f64::NAN, -0.0, 0.0, 2.0];
        floats.sort_by(f64::total_cmp);
        assert!(floats.last().unwrap().is_nan());
    }
}
