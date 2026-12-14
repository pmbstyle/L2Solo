//! Pure-safe Rust domain kernels for cold rest math, player activity signals,
//! stable owner sets, party hunting assembly, step lateness histograms, and
//! background party affinity history.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! main and worker threads.

use std::collections::{HashMap, HashSet};

// ============================================================================
// 1. ColdRest
// ============================================================================

pub const REGEN_TICK_SECONDS: f64 = 3.0;
pub const MIN_REST_ESTIMATE_SECONDS: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RestEstimateResult {
    pub missing_hp: f64,
    pub missing_mp: f64,
    pub estimate_ms: f64,
}

/// Exact JS `Number(str)` parsing for level-band strings (`""` -> `0.0`,
/// `"Infinity"`/`"+Infinity"`/`"-Infinity"`, invalid -> `NaN`).
pub fn js_str_to_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if t.eq_ignore_ascii_case("inf")
        || t.eq_ignore_ascii_case("+inf")
        || t.eq_ignore_ascii_case("-inf")
        || t.eq_ignore_ascii_case("infinity")
        || t.eq_ignore_ascii_case("+infinity")
        || t.eq_ignore_ascii_case("-infinity")
        || t.eq_ignore_ascii_case("nan")
    {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

#[inline]
fn js_truthy_f64_or(v: f64, fallback: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        fallback
    } else {
        v
    }
}

pub fn midpoint_band(level_band: &str) -> f64 {
    if level_band.is_empty() {
        return 1.0;
    }
    let mut parts = level_band.split('-').map(js_str_to_number);
    let p0 = parts.next().unwrap_or(f64::NAN);
    let p1 = parts.next();
    match p1 {
        Some(b) if p0.is_finite() && b.is_finite() => crate::js_round((p0 + b) / 2.0),
        _ => js_truthy_f64_or(p0, 1.0),
    }
}

pub fn rest_seconds_from_regen(
    missing_hp: f64,
    missing_mp: f64,
    regen_hp: f64,
    regen_mp: f64,
    require_mana: bool,
) -> f64 {
    let hp_sec =
        crate::js_max(0.0, missing_hp) / crate::js_max(0.01, regen_hp / REGEN_TICK_SECONDS);
    let mp_sec = if require_mana {
        crate::js_max(0.0, missing_mp) / crate::js_max(0.01, regen_mp / REGEN_TICK_SECONDS)
    } else {
        0.0
    };
    crate::js_max(hp_sec, mp_sec)
}

#[allow(clippy::too_many_arguments)]
pub fn estimate_rest(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    line_hp: f64,
    line_mp: f64,
    has_regen: bool,
    regen_hp: f64,
    regen_mp: f64,
    require_mana: bool,
) -> RestEstimateResult {
    let missing_hp = line_hp * max_hp - hp;
    let missing_mp = line_mp * max_mp - mp;
    let estimate_ms = if has_regen {
        let secs = rest_seconds_from_regen(missing_hp, missing_mp, regen_hp, regen_mp, require_mana);
        (crate::js_max(secs, MIN_REST_ESTIMATE_SECONDS) * 1000.0).ceil()
    } else {
        0.0
    };
    RestEstimateResult {
        missing_hp,
        missing_mp,
        estimate_ms,
    }
}

// ============================================================================
// 2. PlayerActivitySignal
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSignalInput {
    pub present: bool,
    pub player_autopilot: bool,
    pub is_sim_player: bool,
    pub ctor_name: String,
    pub account_id: String,
    pub has_actor: bool,
    pub actor_online: bool,
    pub party_companion: bool,
    pub follow_idx: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivitySignal {
    pub real_players: u32,
    pub connecting_players: u32,
    pub companion_count: u32,
    pub active_party: bool,
    pub protected_hot_path: bool,
    pub last_real_player_at: Option<f64>,
    pub protected_until: Option<f64>,
    pub mode: &'static str,
    pub next_last_real_player_at: f64,
}

#[inline]
pub fn is_simulated_session(s: &SessionSignalInput) -> bool {
    if !s.present {
        return true;
    }
    if s.player_autopilot || s.is_sim_player {
        return true;
    }
    s.ctor_name == "BotSession" || s.ctor_name == "SimPlayer"
}

#[inline]
pub fn has_player_client(s: &SessionSignalInput) -> bool {
    s.present && !s.account_id.is_empty() && !s.player_autopilot && !s.account_id.starts_with("bot_")
}

#[inline]
pub fn is_real_player_session(s: &SessionSignalInput) -> bool {
    s.present && !is_simulated_session(s) && s.has_actor && s.actor_online && has_player_client(s)
}

#[inline]
pub fn is_potential_real_player_session(s: &SessionSignalInput) -> bool {
    if !s.present || is_simulated_session(s) {
        return false;
    }
    s.account_id.is_empty() || !s.account_id.starts_with("bot_")
}

pub fn observe_player_activity(
    last_real_player_at: f64,
    now: f64,
    grace_ms_raw: f64,
    sessions: &[SessionSignalInput],
    custom_real_players: Option<&[SessionSignalInput]>,
) -> ActivitySignal {
    let real_flags: Vec<bool> = match custom_real_players {
        Some(list) => list.iter().map(is_real_player_session).collect(),
        None => sessions.iter().map(is_real_player_session).collect(),
    };
    let real_count = real_flags.iter().filter(|&&b| b).count() as u32;
    let connecting_count = sessions
        .iter()
        .filter(|s| is_potential_real_player_session(s) && !is_real_player_session(s))
        .count() as u32;

    let grace_ms = crate::js_max(0.0, js_truthy_f64_or(grace_ms_raw, 0.0));
    let next_last = if real_count > 0 || connecting_count > 0 {
        now
    } else {
        last_real_player_at
    };

    let companion_count = sessions
        .iter()
        .filter(|s| {
            if !s.present || !s.party_companion || !s.actor_online || s.follow_idx < 0 {
                return false;
            }
            real_flags.get(s.follow_idx as usize).copied().unwrap_or(false)
        })
        .count() as u32;

    let protected_until_val = if next_last > 0.0 {
        next_last + grace_ms
    } else {
        0.0
    };
    let protected_hot_path =
        real_count > 0 || connecting_count > 0 || now < protected_until_val;
    let active_party = real_count > 0 && companion_count > 0;
    let mode = if active_party {
        "party"
    } else if real_count > 0 {
        "player"
    } else if connecting_count > 0 {
        "connecting"
    } else if protected_hot_path {
        "grace"
    } else {
        "idle"
    };

    ActivitySignal {
        real_players: real_count,
        connecting_players: connecting_count,
        companion_count,
        active_party,
        protected_hot_path,
        last_real_player_at: if next_last != 0.0 && !next_last.is_nan() {
            Some(next_last)
        } else {
            None
        },
        protected_until: if protected_hot_path {
            Some(protected_until_val)
        } else {
            None
        },
        mode,
        next_last_real_player_at: next_last,
    }
}

// ============================================================================
// 3. StableOwnerSet
// ============================================================================

pub const MAX_SAFE_INTEGER_F64: f64 = 9_007_199_254_740_991.0;

#[inline]
pub fn is_js_safe_integer(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v.abs() <= MAX_SAFE_INTEGER_F64
}

#[derive(Debug, Clone, Default)]
pub struct StableOwnerSet {
    storage: Vec<f64>,
}

impl StableOwnerSet {
    pub fn new() -> Self {
        Self {
            storage: Vec::with_capacity(4),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.storage.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.storage.is_empty()
    }

    #[inline]
    pub fn has(&self, value: f64) -> bool {
        if value.is_nan() {
            return false;
        }
        self.storage.iter().any(|&v| v == value)
    }

    /// Returns `true` if handled as a safe integer, `false` if caller must switch to JS `Set` fallback.
    pub fn add(&mut self, value: f64) -> bool {
        if !is_js_safe_integer(value) {
            return false;
        }
        let norm = if value == 0.0 { 0.0 } else { value };
        if !self.has(norm) {
            self.storage.push(norm);
        }
        true
    }

    pub fn delete(&mut self, value: f64) -> bool {
        if value.is_nan() {
            return false;
        }
        if let Some(pos) = self.storage.iter().position(|&v| v == value) {
            self.storage.remove(pos);
            if self.storage.capacity() > 4 && self.storage.len() <= self.storage.capacity() / 4 {
                self.storage
                    .shrink_to((self.storage.capacity() / 2).max(4));
            }
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.storage.clear();
        self.storage.shrink_to(0);
    }

    pub fn values(&self) -> &[f64] {
        &self.storage
    }
}

// ============================================================================
// 4. PartyHuntingAssembly
// ============================================================================

pub const ASSEMBLY_REASON: &str = "party_assembly_timeout";
pub const MAX_HORIZONTAL_SPREAD: f64 = 900.0;
pub const MAX_VERTICAL_SPREAD: f64 = 200.0;

#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyMember {
    pub character_id: f64,
    pub phase: String,
    pub activity: String,
    pub has_travel: bool,
    pub travel_arrival_at: f64,
    pub trade_meeting: bool,
    pub has_loc: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub in_spot: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyWaitResult {
    pub at: Option<f64>,
    pub absent: Vec<f64>,
}

#[inline]
fn pair_nearby(anchor: &AssemblyMember, member: &AssemblyMember) -> bool {
    if !anchor.has_loc || !member.has_loc {
        return false;
    }
    let dx = member.loc_x - anchor.loc_x;
    let dy = member.loc_y - anchor.loc_y;
    let dz = (member.loc_z - anchor.loc_z).abs();
    dx.hypot(dy) <= MAX_HORIZONTAL_SPREAD && dz <= MAX_VERTICAL_SPREAD
}

#[inline]
fn is_placed(m: &AssemblyMember) -> bool {
    m.phase == "cold"
        && (m.activity == "grouped" || m.activity == "hunting")
        && !m.has_travel
        && m.in_spot
}

pub fn assembly_nearby(members: &[AssemblyMember]) -> bool {
    let Some(anchor) = members.first() else {
        return false;
    };
    if !anchor.has_loc {
        return false;
    }
    members.iter().all(|m| pair_nearby(anchor, m))
}

pub fn assembly_wait(members: &[AssemblyMember], timestamp: f64) -> AssemblyWaitResult {
    let anchor = members.iter().find(|m| is_placed(m));
    let mut at = 0.0;
    let mut absent = Vec::new();
    for m in members {
        let arrival = js_truthy_f64_or(m.travel_arrival_at, 0.0);
        if m.phase == "cold" && arrival > timestamp {
            at = crate::js_max(at, arrival);
        } else if !is_placed(m) || anchor.map_or(true, |a| !pair_nearby(a, m)) {
            absent.push(m.character_id);
        }
    }
    AssemblyWaitResult {
        at: if at != 0.0 && !at.is_nan() {
            Some(at)
        } else {
            None
        },
        absent,
    }
}

pub fn assembly_gathered(members: &[AssemblyMember]) -> bool {
    assembly_nearby(members) && members.iter().all(|m| m.in_spot)
}

pub fn assembly_meeting_pending(members: &[AssemblyMember]) -> bool {
    members.iter().any(|m| m.trade_meeting)
}

fn is_signed_digits(s: &str) -> bool {
    let rest = s.strip_prefix('-').unwrap_or(s);
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}

/// Exact match for JS regex `/^(-?\d+)_(-?\d+)(?::.+)?$/`.
pub fn is_grid_spot_id(s: &str) -> bool {
    let base = match s.split_once(':') {
        Some((b, suf)) => {
            if suf.is_empty()
                || suf.contains('\n')
                || suf.contains('\r')
                || suf.contains('\u{2028}')
                || suf.contains('\u{2029}')
            {
                return false;
            }
            b
        }
        None => s,
    };
    let Some((x, y)) = base.split_once('_') else {
        return false;
    };
    is_signed_digits(x) && is_signed_digits(y)
}

pub fn assembly_ready(
    spot_id: &str,
    raid_boss: bool,
    spot_id_matches: bool,
    members: &[AssemblyMember],
) -> bool {
    if !is_grid_spot_id(spot_id) && !raid_boss {
        return true;
    }
    spot_id_matches
        && assembly_gathered(members)
        && members.iter().all(|m| {
            m.phase == "cold"
                && (m.activity == "grouped" || m.activity == "hunting")
                && !m.has_travel
        })
}

// ============================================================================
// 5. StepLateness
// ============================================================================

pub const LATENESS_BOUNDS_MS: [f64; 10] = [
    0.0, 100.0, 250.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 30000.0, 60000.0,
];
pub const LATENESS_BUCKETS: usize = LATENESS_BOUNDS_MS.len() + 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatenessSummary {
    pub steps: f64,
    pub p50_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

#[inline]
pub fn lateness_empty() -> Vec<f64> {
    vec![0.0; LATENESS_BUCKETS]
}

pub fn lateness_bucket_of(late_ms: f64) -> u32 {
    let ms = crate::js_max(0.0, js_truthy_f64_or(late_ms, 0.0));
    for (idx, &bound) in LATENESS_BOUNDS_MS.iter().enumerate() {
        if ms <= bound {
            return idx as u32;
        }
    }
    LATENESS_BOUNDS_MS.len() as u32
}

pub fn lateness_since(counts: Option<&[f64]>, earlier: Option<&[f64]>) -> Vec<f64> {
    let owned_empty;
    let now: &[f64] = match counts {
        Some(c) => c,
        None => {
            owned_empty = lateness_empty();
            &owned_empty
        }
    };
    let valid_earlier = earlier.filter(|e| e.len() == now.len());
    let mut delta = Vec::with_capacity(now.len());
    let mut has_neg = false;
    for (idx, &c) in now.iter().enumerate() {
        let b = match valid_earlier {
            Some(e) => e[idx],
            None if idx < LATENESS_BUCKETS => 0.0,
            None => f64::NAN,
        };
        let d = c - b;
        if d < 0.0 {
            has_neg = true;
        }
        delta.push(d);
    }
    if has_neg {
        now.to_vec()
    } else {
        delta
    }
}

pub fn lateness_add(into: &[f64], counts: Option<&[f64]>) -> Vec<f64> {
    let Some(add_counts) = counts else {
        return into.to_vec();
    };
    let len = into.len().max(add_counts.len());
    let mut out = vec![0.0; len];
    for (i, &v) in into.iter().enumerate() {
        out[i] = v;
    }
    for (i, &c) in add_counts.iter().enumerate() {
        let cur = js_truthy_f64_or(out[i], 0.0);
        let inc = js_truthy_f64_or(c, 0.0);
        out[i] = cur + inc;
    }
    out
}

pub fn lateness_percentile(counts: &[f64], ratio: f64) -> f64 {
    let total: f64 = counts.iter().sum();
    if total == 0.0 || total.is_nan() {
        return 0.0;
    }
    let threshold = total * ratio;
    let mut seen = 0.0;
    for (idx, &c) in counts.iter().enumerate() {
        seen += c;
        if seen >= threshold {
            return if idx < LATENESS_BOUNDS_MS.len() {
                LATENESS_BOUNDS_MS[idx]
            } else {
                f64::INFINITY
            };
        }
    }
    f64::INFINITY
}

pub fn lateness_summary(counts: &[f64], max_ms: f64) -> LatenessSummary {
    let max = crate::js_round(crate::js_max(0.0, js_truthy_f64_or(max_ms, 0.0)));
    let steps: f64 = counts.iter().sum();
    let p50_ms = crate::js_min(lateness_percentile(counts, 0.5), max);
    let p99_ms = crate::js_min(lateness_percentile(counts, 0.99), max);
    LatenessSummary {
        steps,
        p50_ms,
        p99_ms,
        max_ms: max,
    }
}

// ============================================================================
// 6. BackgroundPartyAffinity
// ============================================================================

pub const AFFINITY_HISTORY_LIMIT: usize = 16;
pub const AFFINITY_STRONG_HISTORY_LIMIT: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct AffinityEntryInput {
    pub peer_id: String,
    pub runs: f64,
    pub last_grouped_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AffinityEntryOutput {
    pub peer_id: String,
    pub runs: f64,
    pub last_grouped_at: f64,
    pub orig_idx: Option<u32>,
}

pub fn affinity_score(history: &[AffinityEntryInput], peer_keys: &[String]) -> f64 {
    let map: HashMap<&str, f64> = history
        .iter()
        .map(|e| (e.peer_id.as_str(), js_truthy_f64_or(e.runs, 0.0)))
        .collect();
    let mut score = 0.0;
    for key in peer_keys {
        score += map.get(key.as_str()).copied().unwrap_or(0.0);
    }
    score
}

fn format_js_number_key(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if v.is_finite() && v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0 {
        return format!("{}", v as i64);
    }
    v.to_string()
}

fn js_array_index_key(s: &str) -> Option<u32> {
    if s.is_empty() {
        return None;
    }
    if s == "0" {
        return Some(0);
    }
    let bytes = s.as_bytes();
    if bytes[0] == b'0' || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = s.parse().ok()?;
    if n < u32::MAX as u64 {
        Some(n as u32)
    } else {
        None
    }
}

pub fn affinity_record_run(
    history: &[AffinityEntryInput],
    self_id_raw: f64,
    member_ids: &[f64],
    timestamp: f64,
) -> Vec<AffinityEntryOutput> {
    let self_id = js_truthy_f64_or(self_id_raw, 0.0);
    let mut entries: Vec<AffinityEntryOutput> = Vec::with_capacity(history.len() + member_ids.len());
    let mut key_to_idx: HashMap<String, usize> = HashMap::with_capacity(history.len() + member_ids.len());

    for (idx, h) in history.iter().enumerate() {
        let runs = js_truthy_f64_or(h.runs, 0.0);
        let last_grouped_at = js_truthy_f64_or(h.last_grouped_at, 0.0);
        if let Some(&pos) = key_to_idx.get(&h.peer_id) {
            entries[pos] = AffinityEntryOutput {
                peer_id: h.peer_id.clone(),
                runs,
                last_grouped_at,
                orig_idx: Some(idx as u32),
            };
        } else {
            key_to_idx.insert(h.peer_id.clone(), entries.len());
            entries.push(AffinityEntryOutput {
                peer_id: h.peer_id.clone(),
                runs,
                last_grouped_at,
                orig_idx: Some(idx as u32),
            });
        }
    }

    for &raw_id in member_ids {
        let peer_id = js_truthy_f64_or(raw_id, 0.0);
        if peer_id == 0.0 || peer_id == self_id {
            continue;
        }
        let key = format_js_number_key(peer_id);
        if let Some(&pos) = key_to_idx.get(&key) {
            entries[pos].runs += 1.0;
            entries[pos].last_grouped_at = timestamp;
            entries[pos].orig_idx = None;
        } else {
            key_to_idx.insert(key.clone(), entries.len());
            entries.push(AffinityEntryOutput {
                peer_id: key,
                runs: 1.0,
                last_grouped_at: timestamp,
                orig_idx: None,
            });
        }
    }

    // Match V8 `Object.entries` key enumeration order (ascending u32 array-index keys first,
    // then insertion order) so tie-breaks are 100% deterministic.
    let mut ordered_indices: Vec<usize> = (0..entries.len()).collect();
    ordered_indices.sort_by(|&ia, &ib| {
        match (
            js_array_index_key(&entries[ia].peer_id),
            js_array_index_key(&entries[ib].peer_id),
        ) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => ia.cmp(&ib),
        }
    });
    let ordered: Vec<AffinityEntryOutput> =
        ordered_indices.into_iter().map(|i| entries[i].clone()).collect();

    let mut strong_idx: Vec<usize> = (0..ordered.len()).collect();
    strong_idx.sort_by(|&ia, &ib| {
        let a = &ordered[ia];
        let b = &ordered[ib];
        crate::f64_cmp_desc(a.runs, b.runs)
            .then_with(|| crate::f64_cmp_desc(a.last_grouped_at, b.last_grouped_at))
    });
    strong_idx.truncate(AFFINITY_STRONG_HISTORY_LIMIT);

    let selected: HashSet<usize> = strong_idx.iter().copied().collect();
    let mut recent_idx: Vec<usize> = (0..ordered.len())
        .filter(|i| !selected.contains(i))
        .collect();
    recent_idx.sort_by(|&ia, &ib| {
        let a = &ordered[ia];
        let b = &ordered[ib];
        crate::f64_cmp_desc(a.last_grouped_at, b.last_grouped_at)
            .then_with(|| crate::f64_cmp_desc(a.runs, b.runs))
    });
    recent_idx.truncate(AFFINITY_HISTORY_LIMIT.saturating_sub(strong_idx.len()));

    let mut result = Vec::with_capacity(strong_idx.len() + recent_idx.len());
    for i in strong_idx.into_iter().chain(recent_idx) {
        result.push(ordered[i].clone());
    }
    result
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_session(
        ctor: &str,
        account_id: &str,
        has_actor: bool,
        actor_online: bool,
    ) -> SessionSignalInput {
        SessionSignalInput {
            present: true,
            player_autopilot: false,
            is_sim_player: false,
            ctor_name: ctor.to_string(),
            account_id: account_id.to_string(),
            has_actor,
            actor_online,
            party_companion: false,
            follow_idx: -1,
        }
    }

    fn mk_member(
        id: f64,
        phase: &str,
        activity: &str,
        in_spot: bool,
        loc: Option<(f64, f64, f64)>,
    ) -> AssemblyMember {
        AssemblyMember {
            character_id: id,
            phase: phase.to_string(),
            activity: activity.to_string(),
            has_travel: false,
            travel_arrival_at: 0.0,
            trade_meeting: false,
            has_loc: loc.is_some(),
            loc_x: loc.map_or(0.0, |v| v.0),
            loc_y: loc.map_or(0.0, |v| v.1),
            loc_z: loc.map_or(0.0, |v| v.2),
            in_spot,
        }
    }

    #[test]
    fn rest_midpoint_and_seconds_parity() {
        assert_eq!(midpoint_band(""), 1.0);
        assert_eq!(midpoint_band("10-20"), 15.0);
        assert_eq!(midpoint_band("10-11"), 11.0);
        assert_eq!(midpoint_band("25"), 25.0);
        assert_eq!(midpoint_band("0"), 1.0);
        assert_eq!(midpoint_band("abc"), 1.0);
        assert_eq!(midpoint_band("12-bad"), 12.0);
        assert_eq!(midpoint_band("-"), 0.0);

        let secs = rest_seconds_from_regen(100.0, 60.0, 30.0, 15.0, true);
        assert!((secs - 12.0).abs() < 1e-12);
        let secs_no_mana = rest_seconds_from_regen(100.0, 600.0, 30.0, 15.0, false);
        assert!((secs_no_mana - 10.0).abs() < 1e-12);
        assert!(rest_seconds_from_regen(f64::NAN, 10.0, 30.0, 15.0, true).is_nan());

        let est = estimate_rest(50.0, 200.0, 20.0, 100.0, 1.0, 1.0, true, 30.0, 15.0, true);
        assert_eq!(est.missing_hp, 150.0);
        assert_eq!(est.missing_mp, 80.0);
        assert_eq!(est.estimate_ms, 16000.0);

        let min_est = estimate_rest(199.0, 200.0, 100.0, 100.0, 1.0, 1.0, true, 30.0, 15.0, false);
        assert_eq!(min_est.estimate_ms, 8000.0);
    }

    #[test]
    fn player_activity_signal_lifecycle() {
        let connecting = mk_session("Session", "", false, true);
        assert!(!has_player_client(&connecting));
        assert!(!is_real_player_session(&connecting));
        assert!(is_potential_real_player_session(&connecting));

        let sig1 = observe_player_activity(0.0, 500.0, 30_000.0, &[connecting], None);
        assert_eq!(sig1.mode, "connecting");
        assert_eq!(sig1.connecting_players, 1);
        assert!(sig1.protected_hot_path);
        assert_eq!(sig1.last_real_player_at, Some(500.0));

        let player = mk_session("Session", "player_1", true, true);
        let mut companion = mk_session("BotSession", "bot_companion", true, true);
        companion.party_companion = true;
        companion.follow_idx = 0;
        let mut sim = mk_session("SimPlayer", "sim_1", true, true);
        sim.is_sim_player = true;

        let sig2 = observe_player_activity(
            sig1.next_last_real_player_at,
            1000.0,
            30_000.0,
            &[player, companion, sim],
            None,
        );
        assert_eq!(sig2.real_players, 1);
        assert_eq!(sig2.companion_count, 1);
        assert!(sig2.active_party);
        assert_eq!(sig2.mode, "party");

        let sig3 = observe_player_activity(sig2.next_last_real_player_at, 20_000.0, 30_000.0, &[], None);
        assert_eq!(sig3.mode, "grace");
        assert!(sig3.protected_hot_path);
        assert_eq!(sig3.protected_until, Some(31_000.0));

        let sig4 = observe_player_activity(sig3.next_last_real_player_at, 32_000.0, 30_000.0, &[], None);
        assert_eq!(sig4.mode, "idle");
        assert!(!sig4.protected_hot_path);
        assert_eq!(sig4.protected_until, None);
    }

    #[test]
    fn stable_owner_set_preserves_order_and_safe_int_bounds() {
        let mut s = StableOwnerSet::new();
        assert!(s.add(10.0));
        assert!(s.add(-0.0));
        assert!(s.add(20.0));
        assert!(s.add(10.0));
        assert!(s.has(0.0));
        assert!(s.has(-0.0));
        assert_eq!(s.values(), &[10.0, 0.0, 20.0]);
        assert!(s.values()[1].is_sign_positive());

        assert!(s.delete(0.0));
        assert!(!s.delete(0.0));
        assert_eq!(s.values(), &[10.0, 20.0]);

        assert!(!s.add(1.5));
        assert!(!s.add(f64::NAN));
        assert!(!s.add(MAX_SAFE_INTEGER_F64 + 1.0));
        assert!(!s.has(f64::NAN));
        assert!(!s.delete(f64::NAN));
    }

    #[test]
    fn party_hunting_assembly_checks() {
        assert!(!assembly_nearby(&[]));
        let a = mk_member(1.0, "cold", "grouped", true, Some((100.0, 100.0, -50.0)));
        let b = mk_member(2.0, "cold", "hunting", true, Some((900.0, 100.0, 100.0)));
        let far = mk_member(3.0, "cold", "grouped", true, Some((2000.0, 100.0, -50.0)));

        assert!(assembly_nearby(&[a.clone(), b.clone()]));
        assert!(!assembly_nearby(&[a.clone(), far.clone()]));
        assert!(assembly_gathered(&[a.clone(), b.clone()]));

        let mut traveling = mk_member(4.0, "cold", "traveling", false, None);
        traveling.has_travel = true;
        traveling.travel_arrival_at = 5000.0;
        let wait = assembly_wait(&[a.clone(), far, traveling], 1000.0);
        assert_eq!(wait.at, Some(5000.0));
        assert_eq!(wait.absent, vec![3.0]);

        assert!(is_grid_spot_id("24_20"));
        assert!(is_grid_spot_id("-18_14:antharas_lair"));
        assert!(!is_grid_spot_id("24_20:"));
        assert!(!is_grid_spot_id("raid:10131"));
        assert!(assembly_ready("raid:10131", true, true, &[a.clone(), b.clone()]));
        assert!(!assembly_ready("raid:10131", true, false, &[a, b]));
        assert!(assembly_ready("custom_arena", false, false, &[]));
    }

    #[test]
    fn step_lateness_buckets_and_percentiles() {
        let mut counts = lateness_empty();
        assert_eq!(counts.len(), 11);
        counts[lateness_bucket_of(0.0) as usize] += 1.0;
        counts[lateness_bucket_of(-10.0) as usize] += 1.0;
        assert_eq!(counts[0], 2.0);
        assert_eq!(lateness_bucket_of(1500.0), 5);
        assert_eq!(lateness_bucket_of(999_999.0), 10);

        let sum = lateness_summary(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0], 1500.0);
        assert_eq!(sum.steps, 2.0);
        assert_eq!(sum.p50_ms, 0.0);
        assert_eq!(sum.p99_ms, 1500.0);
        assert_eq!(sum.max_ms, 1500.0);

        assert_eq!(lateness_since(Some(&[5.0, 3.0]), Some(&[2.0, 1.0])), vec![3.0, 2.0]);
        assert_eq!(lateness_since(Some(&[1.0, 3.0]), Some(&[2.0, 1.0])), vec![1.0, 3.0]);
        assert_eq!(lateness_add(&[1.0, 2.0], Some(&[3.0, 4.0, 5.0])), vec![4.0, 6.0, 5.0]);
        assert_eq!(lateness_percentile(&[0.0, 0.0], 0.5), 0.0);
        assert_eq!(lateness_percentile(&[0.0; 11], 0.5), 0.0);
        assert_eq!(
            lateness_percentile(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0], 0.5),
            f64::INFINITY
        );
    }

    #[test]
    fn background_party_affinity_pruning_and_ties() {
        let out = affinity_record_run(&[], 1.0, &[1.0, 2.0, 0.0, f64::NAN], 100.0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].peer_id, "2");
        assert_eq!(out[0].runs, 1.0);
        assert_eq!(out[0].last_grouped_at, 100.0);
        assert_eq!(out[0].orig_idx, None);

        let mut crowded = Vec::new();
        for i in 0..20 {
            crowded.push(AffinityEntryInput {
                peer_id: (100 + i).to_string(),
                runs: if i == 0 { 50.0 } else { 1.0 },
                last_grouped_at: if i == 0 { 1.0 } else { (1000 + i) as f64 },
            });
        }
        let retained = affinity_record_run(&crowded, 99.0, &[], 2000.0);
        assert_eq!(retained.len(), AFFINITY_HISTORY_LIMIT);
        assert!(retained.iter().any(|e| e.peer_id == "100"));
        assert!(retained.iter().any(|e| e.peer_id == "119"));

        let score = affinity_score(
            &[AffinityEntryInput {
                peer_id: "5".to_string(),
                runs: 4.0,
                last_grouped_at: 10.0,
            }],
            &["5".to_string(), "6".to_string()],
        );
        assert_eq!(score, 4.0);
    }
}
