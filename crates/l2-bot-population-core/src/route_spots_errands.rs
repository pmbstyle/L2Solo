#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo bot routing (`BotRoute`), hunting
//! spot profile metrics (`SpotProfiles`), spot contest reputation (`SpotRecords`),
//! and cold NPC planning catalog indexing (`ColdNpcPlanningCatalog`).
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads` (per-isolate store instances).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::{clamp, f64_cmp_asc, js_max, js_min, js_round};

/// Normalize `f64` for `HashMap`/`HashSet` keys (`-0.0 == +0.0`, canonical `NaN`).
#[inline]
fn f64_key(v: f64) -> u64 {
    if v.is_nan() {
        0x7ff8_0000_0000_0000
    } else if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

/// Exact JS `a || b` for numeric coercion (`0.0` and `NaN` fall back to `b`).
#[inline]
fn js_or(a: f64, b: f64) -> f64 {
    if a.is_nan() || a == 0.0 {
        b
    } else {
        a
    }
}

// ===========================================================================
// SpotRecords
// ===========================================================================

/// Contested arrivals before a spot is held.
pub const SPOT_RECORD_HELD: u32 = 5;
/// Share of room at or under which an arrival clears a spot's record.
pub const SPOT_RECORD_CLEAR: f64 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VisibleLook {
    pub weapon: f64,
    pub glow: f64,
    pub body: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HolderLook {
    pub look: VisibleLook,
    pub people: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotRecord {
    pub contested: u32,
    pub holder: HolderLook,
    pub held_seq: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArrivedUnit {
    pub member_count: u32,
    pub member_looks: Vec<VisibleLook>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RepelUnit {
    pub look: VisibleLook,
    pub people: u32,
    pub caution: Option<f64>,
    pub assertiveness: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AckResult {
    pub character_id: f64,
    pub ok: bool,
    pub proposal_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteTraceKind {
    None,
    Held,
    Cleared,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteOutcome {
    pub trace_kind: NoteTraceKind,
    pub people: u32,
    pub contested: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArrivedOutcome {
    Clear,
    Unchanged,
    Updated(SpotRecord),
}

#[inline]
fn js_sign(x: f64) -> f64 {
    if x.is_nan() {
        f64::NAN
    } else if x == 0.0 {
        0.0
    } else if x > 0.0 {
        1.0
    } else {
        -1.0
    }
}

#[inline]
fn js_or_sign(a: f64, b: f64) -> f64 {
    let s = js_sign(a);
    if s == 0.0 || s.is_nan() {
        js_sign(b)
    } else {
        s
    }
}

#[inline]
pub fn compare_looks(a: VisibleLook, b: VisibleLook) -> f64 {
    let weapon = js_or_sign(a.weapon - b.weapon, a.glow - b.glow);
    let body = js_sign(a.body - b.body);
    if weapon * body < 0.0 {
        0.0
    } else {
        js_sign(weapon + body)
    }
}

#[inline]
fn look_rank(x: VisibleLook) -> f64 {
    (x.weapon * 4.0 + x.glow) * 6.0 + x.body
}

pub fn best_look(looks: &[VisibleLook]) -> VisibleLook {
    let mut top = VisibleLook::default();
    let mut top_rank = look_rank(top);
    for &x in looks {
        let r = look_rank(x);
        if r > top_rank {
            top = x;
            top_rank = r;
        }
    }
    top
}

#[inline]
fn normalized_trait(raw: Option<f64>) -> f64 {
    match raw {
        None => 0.5,
        Some(v) => {
            if v.is_nan() || v == 0.0 {
                0.0
            } else {
                clamp(v, 0.0, 1.0)
            }
        }
    }
}

pub fn arrived(record: Option<&SpotRecord>, pressure: f64, units: &[ArrivedUnit]) -> ArrivedOutcome {
    if pressure <= SPOT_RECORD_CLEAR {
        return ArrivedOutcome::Clear;
    }
    if !(pressure > 1.0) {
        return ArrivedOutcome::Unchanged;
    }
    let mut people = 0u32;
    let mut looks = Vec::new();
    for unit in units {
        if unit.member_count > people {
            people = unit.member_count;
        }
        looks.extend_from_slice(&unit.member_looks);
    }
    let contested = record.map(|r| r.contested).unwrap_or(0).saturating_add(1);
    let held_seq = record.and_then(|r| r.held_seq).filter(|&s| s > 0);
    ArrivedOutcome::Updated(SpotRecord {
        contested,
        holder: HolderLook {
            look: best_look(&looks),
            people,
        },
        held_seq,
    })
}

pub fn repels(record: Option<&SpotRecord>, unit: RepelUnit) -> bool {
    let Some(rec) = record else {
        return false;
    };
    if rec.contested < SPOT_RECORD_HELD {
        return false;
    }
    let looks = compare_looks(unit.look, rec.holder.look);
    if looks < 0.0 || rec.holder.people > unit.people {
        return true;
    }
    looks == 0.0
        && rec.holder.people == unit.people
        && normalized_trait(unit.caution) > normalized_trait(unit.assertiveness)
}

#[derive(Debug, Default)]
pub struct SpotRecordsStore {
    records: HashMap<String, SpotRecord>,
    heard_at: HashMap<u64, u64>,
    arriving: HashMap<u64, String>,
    holds: u64,
}

impl SpotRecordsStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn note(&mut self, spot_id: &str, pressure: f64, units: &[ArrivedUnit]) -> NoteOutcome {
        let prev = self.records.get(spot_id).copied();
        match arrived(prev.as_ref(), pressure, units) {
            ArrivedOutcome::Unchanged => NoteOutcome {
                trace_kind: NoteTraceKind::None,
                people: 0,
                contested: 0,
            },
            ArrivedOutcome::Clear => {
                self.records.remove(spot_id);
                if let Some(old) = prev {
                    if old.contested >= SPOT_RECORD_HELD {
                        return NoteOutcome {
                            trace_kind: NoteTraceKind::Cleared,
                            people: 0,
                            contested: old.contested,
                        };
                    }
                }
                NoteOutcome {
                    trace_kind: NoteTraceKind::None,
                    people: 0,
                    contested: 0,
                }
            }
            ArrivedOutcome::Updated(mut next) => {
                let mut trace_kind = NoteTraceKind::None;
                if next.contested == SPOT_RECORD_HELD {
                    self.holds += 1;
                    next.held_seq = Some(self.holds);
                    trace_kind = NoteTraceKind::Held;
                }
                let people = next.holder.people;
                self.records.insert(spot_id.to_string(), next);
                NoteOutcome {
                    trace_kind,
                    people,
                    contested: 0,
                }
            }
        }
    }

    fn hear(&mut self, bot_id: f64) -> bool {
        self.heard_at.insert(f64_key(bot_id), self.holds);
        self.records.values().any(|r| r.held_seq.is_some())
    }

    pub fn heard(&mut self, bot_id: f64, proposal_id: Option<&str>) -> bool {
        if let Some(pid) = proposal_id.filter(|s| !s.is_empty()) {
            self.arriving.insert(f64_key(bot_id), pid.to_string());
            false
        } else {
            self.hear(bot_id)
        }
    }

    pub fn acked(&mut self, results: &[AckResult]) -> u32 {
        if self.arriving.is_empty() {
            return 0;
        }
        let mut heard_notes = 0u32;
        for res in results {
            let key = f64_key(res.character_id);
            let Some(expected) = self.arriving.remove(&key) else {
                continue;
            };
            if res.ok && res.proposal_id.as_deref() == Some(expected.as_str()) && self.hear(res.character_id) {
                heard_notes += 1;
            }
        }
        heard_notes
    }

    /// Returns `None` if this bot has not heard of any holds or no records exist;
    /// otherwise `Some(spot_ids)` containing every spot currently repelling `unit`.
    pub fn repelled_spots(&self, bot_id: f64, own_spot_id: &str, unit: RepelUnit) -> Option<Vec<String>> {
        let known = self.heard_at.get(&f64_key(bot_id)).copied().unwrap_or(0);
        if known == 0 || self.records.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for (spot_id, record) in &self.records {
            if spot_id == own_spot_id {
                continue;
            }
            if matches!(record.held_seq, Some(seq) if seq <= known) && repels(Some(record), unit) {
                out.push(spot_id.clone());
            }
        }
        Some(out)
    }

    pub fn clear(&mut self) {
        self.records.clear();
        self.heard_at.clear();
        self.arriving.clear();
        self.holds = 0;
    }
}

// ===========================================================================
// ColdNpcPlanningCatalog
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct NpcCatItemIn {
    pub self_id: f64,
    pub rank: Option<String>,
    pub slot: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpcCatRawEntryIn {
    pub town: String,
    pub source_id: f64,
    pub self_id: f64,
    pub price: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpcCatRowIn {
    pub source_type: Option<String>,
    pub source_id: f64,
    pub town: Option<String>,
    pub self_id: f64,
    pub price: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpcCatOffer {
    pub source_type: String,
    pub source_id: f64,
    pub town: String,
    pub self_id: f64,
    pub price: f64,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpcCatGroup {
    pub self_id: f64,
    pub offers: Vec<NpcCatOffer>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpcCatGroupedOut {
    pub item_count: u32,
    pub offer_count: u32,
    pub groups: Vec<NpcCatGroup>,
}

#[inline]
fn is_low_tier_rank(rank: Option<&str>) -> bool {
    match rank {
        None => true,
        Some(r) => r.is_empty() || r.eq_ignore_ascii_case("none") || r.eq_ignore_ascii_case("d"),
    }
}

/// ASCII case-insensitive primary, lowercase-before-uppercase secondary,
/// matching `en-US` `String.prototype.localeCompare` for town names.
pub fn js_locale_cmp(a: &str, b: &str) -> Ordering {
    let mut it_a = a.bytes();
    let mut it_b = b.bytes();
    let mut sec = Ordering::Equal;
    loop {
        match (it_a.next(), it_b.next()) {
            (None, None) => return sec,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                let la = ca.to_ascii_lowercase();
                let lb = cb.to_ascii_lowercase();
                if la != lb {
                    return la.cmp(&lb);
                }
                if sec == Ordering::Equal && ca != cb {
                    sec = cb.cmp(&ca);
                }
            }
        }
    }
}

#[inline]
fn cmp_offer_price_town_source(left: &NpcCatOffer, right: &NpcCatOffer) -> Ordering {
    f64_cmp_asc(left.price, right.price)
        .then_with(|| js_locale_cmp(&left.town, &right.town))
        .then_with(|| f64_cmp_asc(left.source_id, right.source_id))
}

pub fn build_npc_catalog_rows(items: &[NpcCatItemIn], entries: &[NpcCatRawEntryIn]) -> Vec<NpcCatOffer> {
    let mut allowed_items = HashSet::new();
    for item in items {
        if is_low_tier_rank(item.rank.as_deref())
            && item.slot > 0.0
            && !item.self_id.is_nan()
            && item.self_id != 0.0
        {
            allowed_items.insert(f64_key(item.self_id));
        }
    }

    let mut offers: HashMap<(String, u64), NpcCatOffer> = HashMap::new();
    for entry in entries {
        let id_key = f64_key(entry.self_id);
        if !allowed_items.contains(&id_key) || !(entry.price > 0.0) {
            continue;
        }
        let key = (entry.town.clone(), id_key);
        if let Some(existing) = offers.get(&key) {
            if existing.price < entry.price
                || (existing.price == entry.price && existing.source_id <= entry.source_id)
            {
                continue;
            }
        }
        offers.insert(
            key,
            NpcCatOffer {
                source_type: "npc".to_string(),
                source_id: entry.source_id,
                town: entry.town.clone(),
                self_id: entry.self_id,
                price: entry.price,
                available: true,
            },
        );
    }

    let mut out: Vec<NpcCatOffer> = offers.into_values().collect();
    out.sort_by(|left, right| {
        f64_cmp_asc(left.self_id, right.self_id).then_with(|| cmp_offer_price_town_source(left, right))
    });
    out
}

pub fn group_npc_catalog_offers(rows: &[NpcCatRowIn]) -> NpcCatGroupedOut {
    let mut groups: Vec<NpcCatGroup> = Vec::new();
    let mut index_by_item: HashMap<u64, usize> = HashMap::new();
    let mut offer_count = 0u32;

    for row in rows {
        if row.self_id.is_nan()
            || row.self_id == 0.0
            || !(row.price > 0.0)
            || row.source_type.as_deref() != Some("npc")
        {
            continue;
        }
        let Some(town) = row.town.as_deref().filter(|t| !t.is_empty()) else {
            continue;
        };
        let offer = NpcCatOffer {
            source_type: "npc".to_string(),
            source_id: row.source_id,
            town: town.to_string(),
            self_id: row.self_id,
            price: row.price,
            available: true,
        };
        let key = f64_key(row.self_id);
        let idx = if let Some(&idx) = index_by_item.get(&key) {
            idx
        } else {
            let idx = groups.len();
            index_by_item.insert(key, idx);
            groups.push(NpcCatGroup {
                self_id: row.self_id,
                offers: Vec::new(),
            });
            idx
        };
        groups[idx].offers.push(offer);
        offer_count += 1;
    }

    for group in &mut groups {
        group.offers.sort_by(cmp_offer_price_town_source);
    }

    NpcCatGroupedOut {
        item_count: groups.len() as u32,
        offer_count,
        groups,
    }
}

// ===========================================================================
// SpotProfiles
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotProfRewards {
    pub exp: f64,
    pub sp: f64,
    pub adena_min: f64,
    pub adena_max: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotProfMob {
    pub hp: f64,
    pub damage: f64,
    pub hit_delay_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotProfMetricsOut {
    pub avg_level: f64,
    pub spawn_area: Option<f64>,
    pub capacity: Option<f64>,
    pub local_until_level: Option<f64>,
    pub rewards: SpotProfRewards,
    pub mob: SpotProfMob,
    pub risk: f64,
}

#[inline]
fn opt_nonzero(v: f64) -> Option<f64> {
    if v.is_nan() || v == 0.0 {
        None
    } else {
        Some(v)
    }
}

pub fn spot_profile_metrics(
    min_level: f64,
    raw_avg_level: f64,
    density: f64,
    spawn_area: f64,
    capacity: f64,
    local_until_level: f64,
) -> SpotProfMetricsOut {
    let base_level = js_or(raw_avg_level, js_or(min_level, 1.0));
    let avg_level = js_max(1.0, js_round(base_level));
    let value = js_max(1.0, avg_level);
    let rewards = SpotProfRewards {
        exp: js_round(value * 13.0),
        sp: js_round(value * 2.2),
        adena_min: js_round(value * 2.0),
        adena_max: js_round(value * 7.0),
    };
    let mob = SpotProfMob {
        hp: js_round(60.0 + value * 42.0),
        damage: js_round(4.0 + value * 2.8),
        hit_delay_ms: 1600,
    };
    let risk = js_max(0.0, avg_level - min_level) + js_max(0.0, 5.0 - js_min(5.0, density));
    SpotProfMetricsOut {
        avg_level,
        spawn_area: opt_nonzero(spawn_area),
        capacity: opt_nonzero(capacity),
        local_until_level: opt_nonzero(local_until_level),
        rewards,
        mob,
        risk,
    }
}

#[inline]
pub fn economic_hunt_spot_fits(avg_level: f64, min_level: f64, state_level: f64) -> bool {
    let spot_level = js_or(avg_level, js_or(min_level, 1.0));
    spot_level - state_level >= -15.0
}

// ===========================================================================
// BotRoute
// ===========================================================================

#[inline]
fn positive_level(value: f64) -> Option<f64> {
    if value.is_finite() && value > 0.0 {
        Some(value)
    } else {
        None
    }
}

pub fn is_outleveled_ground(max_level: f64, avg_level: f64, bot_level: f64, deep_blue_gap: f64) -> bool {
    let spot_level = positive_level(max_level).or_else(|| positive_level(avg_level));
    let bot = positive_level(bot_level);
    matches!((spot_level, bot), (Some(s), Some(b)) if (b - s) > deep_blue_gap)
}

pub fn occupation_holds(
    leaf_activity: Option<&str>,
    ground_id: Option<&str>,
    is_excluded: bool,
    empty_ground: Option<&str>,
    held_spot_id: Option<&str>,
    outleveled: bool,
) -> bool {
    if !matches!(leaf_activity, Some(a) if !a.is_empty() && a != "hunting") {
        return false;
    }
    let Some(gid) = ground_id else {
        return false;
    };
    if is_excluded {
        return false;
    }
    if let Some(hid) = held_spot_id {
        if hid != gid && (empty_ground.unwrap_or("") == gid || outleveled) {
            return false;
        }
    }
    true
}

#[inline]
pub fn no_hunt_here(ground_id: Option<&str>, is_excluded: bool, empty_ground: Option<&str>) -> bool {
    let Some(gid) = ground_id else {
        return true;
    };
    is_excluded || empty_ground.unwrap_or("") == gid
}

#[inline]
pub fn solo_economic_level_fits(avg_level: f64, min_level: f64, state_level: f64) -> bool {
    let spot_level = js_or(avg_level, js_or(min_level, 1.0));
    let bot_level = js_or(state_level, 1.0);
    spot_level >= bot_level - 15.0
}

#[inline]
pub fn farms_plan(
    clan_owned: bool,
    leaf_activity: Option<&str>,
    leaf_funding: bool,
    leaf_item_id: f64,
    leaf_root_item: f64,
    plan_target_self_id: f64,
) -> bool {
    if clan_owned {
        return true;
    }
    leaf_activity == Some("hunting")
        && !leaf_funding
        && leaf_item_id > 0.0
        && leaf_root_item == plan_target_self_id
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordGateIn {
    pub party_route: bool,
    pub selected_id: String,
    pub current_id: Option<String>,
    pub party_spot_id: Option<String>,
    pub repairing_party_position: bool,
    pub chosen_material_route: bool,
    pub is_craft_objective: bool,
    pub shared_spot_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordGateOut {
    pub material_evacuation: bool,
    pub should_skip: bool,
}

pub fn record_gate(input: &RecordGateIn) -> RecordGateOut {
    let material_evacuation = input.party_route
        && !input.chosen_material_route
        && input.is_craft_objective
        && input.shared_spot_id.as_deref() != Some(input.selected_id.as_str());
    let party_spot_matches =
        !input.party_route || input.party_spot_id.as_deref().unwrap_or("") == input.selected_id.as_str();
    let should_skip = input.current_id.as_deref().unwrap_or("") == input.selected_id.as_str()
        && !input.repairing_party_position
        && !input.chosen_material_route
        && !material_evacuation
        && party_spot_matches;
    RecordGateOut {
        material_evacuation,
        should_skip,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordMetaIn {
    pub party_route: bool,
    pub selected_name: Option<String>,
    pub state_region: Option<String>,
    pub unsafe_ground: bool,
    pub has_spot_backoff: bool,
    pub active_equipment_plan: bool,
    pub repairing_party_position: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordMetaOut {
    pub mode: String,
    pub region_name: String,
    pub reason: String,
    pub cause: Option<String>,
}

pub fn record_meta(input: &RecordMetaIn) -> RecordMetaOut {
    let mode = if input.party_route { "party" } else { "solo" }.to_string();
    let region_name = input
        .selected_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| input.state_region.as_deref().filter(|s| !s.is_empty()))
        .unwrap_or("Hunting Ground")
        .to_string();
    let reason = if input.party_route {
        "party_spot_replan"
    } else if input.unsafe_ground {
        "unsafe_ground_evacuation"
    } else if input.has_spot_backoff {
        "death_pressure_replan"
    } else if input.active_equipment_plan {
        "equipment_source_replan"
    } else {
        "level_replan"
    }
    .to_string();
    let cause = if input.has_spot_backoff {
        Some("death_pressure".to_string())
    } else if input.repairing_party_position {
        Some("position_mismatch".to_string())
    } else {
        None
    };
    RecordMetaOut {
        mode,
        region_name,
        reason,
        cause,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TripOccupationIn {
    pub held_occupation: Option<String>,
    pub leaf_activity: Option<String>,
    pub leaf_id: Option<String>,
    pub ground_id: Option<String>,
    pub ground_excluded: bool,
    pub empty_ground: Option<String>,
    pub held_spot_id: Option<String>,
    pub ground_max_level: f64,
    pub ground_avg_level: f64,
    pub bot_level: f64,
    pub deep_blue_gap: f64,
}

pub fn trip_occupation_holds(input: &TripOccupationIn) -> bool {
    let occupation_consumed = matches!(
        (&input.held_occupation, &input.leaf_activity, &input.leaf_id),
        (Some(held), Some(act), Some(lid))
            if !held.is_empty() && !act.is_empty() && held == &format!("{act}:{lid}")
    );
    if occupation_consumed {
        return false;
    }
    let outleveled = is_outleveled_ground(
        input.ground_max_level,
        input.ground_avg_level,
        input.bot_level,
        input.deep_blue_gap,
    );
    occupation_holds(
        input.leaf_activity.as_deref(),
        input.ground_id.as_deref(),
        input.ground_excluded,
        input.empty_ground.as_deref(),
        input.held_spot_id.as_deref(),
        outleveled,
    )
}

#[inline]
pub fn trip_should_ask_empty(
    ground_id: Option<&str>,
    ground_excluded: bool,
    empty_ground: Option<&str>,
    ground_max_level: f64,
    ground_avg_level: f64,
    bot_level: f64,
    deep_blue_gap: f64,
) -> bool {
    no_hunt_here(ground_id, ground_excluded, empty_ground)
        || is_outleveled_ground(ground_max_level, ground_avg_level, bot_level, deep_blue_gap)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(w: f64, g: f64, b: f64) -> VisibleLook {
        VisibleLook { weapon: w, glow: g, body: b }
    }

    #[test]
    fn spot_records_arrived_and_repels_parity() {
        let holder_unit = ArrivedUnit {
            member_count: 1,
            member_looks: vec![look(2.0, 0.0, 2.0)],
        };
        assert_eq!(arrived(None, 0.8, std::slice::from_ref(&holder_unit)), ArrivedOutcome::Clear);
        assert_eq!(arrived(None, 0.9, std::slice::from_ref(&holder_unit)), ArrivedOutcome::Unchanged);
        assert_eq!(arrived(None, f64::NAN, std::slice::from_ref(&holder_unit)), ArrivedOutcome::Unchanged);

        let mut rec = match arrived(None, 1.5, &[holder_unit]) {
            ArrivedOutcome::Updated(r) => r,
            other => panic!("expected updated, got {other:?}"),
        };
        assert_eq!(rec.contested, 1);
        assert_eq!(rec.holder.look, look(2.0, 0.0, 2.0));
        assert!(!repels(Some(&rec), RepelUnit {
            look: look(0.0, 0.0, 0.0),
            people: 1,
            caution: Some(0.9),
            assertiveness: Some(0.1),
        }));

        rec.contested = SPOT_RECORD_HELD;
        // Weaker gear repelled even with assertive persona
        assert!(repels(Some(&rec), RepelUnit {
            look: look(1.0, 0.0, 1.0),
            people: 1,
            caution: Some(0.1),
            assertiveness: Some(0.9),
        }));
        // Equal gear + equal people: cautious repelled, assertive stays
        assert!(repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: 1,
            caution: Some(0.8),
            assertiveness: Some(0.2),
        }));
        assert!(!repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: 1,
            caution: Some(0.1),
            assertiveness: Some(0.9),
        }));
        // Missing traits default to 0.5 each -> not repelled
        assert!(!repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: 1,
            caution: None,
            assertiveness: None,
        }));
        // NaN traits fall back to 0.0
        assert!(repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: 1,
            caution: Some(0.2),
            assertiveness: Some(f64::NAN),
        }));
    }

    #[test]
    fn spot_records_store_hears_acks_and_clears() {
        let mut store = SpotRecordsStore::new();
        let holder = ArrivedUnit {
            member_count: 1,
            member_looks: vec![look(2.0, 0.0, 2.0)],
        };
        assert!(!store.heard(101.0, None));
        for n in 1..=SPOT_RECORD_HELD {
            let out = store.note("best", 1.5, std::slice::from_ref(&holder));
            assert_eq!(out.trace_kind, if n == SPOT_RECORD_HELD { NoteTraceKind::Held } else { NoteTraceKind::None });
        }
        // Bot heard before hold -> repelled list empty
        let self_unit = RepelUnit {
            look: look(1.0, 0.0, 1.0),
            people: 1,
            caution: Some(0.8),
            assertiveness: Some(0.2),
        };
        assert_eq!(store.repelled_spots(101.0, "home", self_unit), None);

        // Far bot registers proposal, rejected ack does not hear, matching ack hears
        assert!(!store.heard(101.0, Some("step-1")));
        assert_eq!(store.acked(&[AckResult {
            character_id: 101.0,
            ok: false,
            proposal_id: Some("step-1".into()),
        }]), 0);
        assert_eq!(store.repelled_spots(101.0, "home", self_unit), None);

        assert!(!store.heard(101.0, Some("step-2")));
        assert_eq!(store.acked(&[AckResult {
            character_id: 101.0,
            ok: true,
            proposal_id: Some("step-2".into()),
        }]), 1);
        assert_eq!(store.repelled_spots(101.0, "home", self_unit), Some(vec!["best".to_string()]));
        // Standing on the spot keeps it
        assert_eq!(store.repelled_spots(101.0, "best", self_unit), Some(vec![]));

        // Clearing emits cleared trace and removes spot
        let cleared = store.note("best", 0.7, &[holder]);
        assert_eq!(cleared.trace_kind, NoteTraceKind::Cleared);
        assert_eq!(cleared.contested, SPOT_RECORD_HELD);
        assert_eq!(store.repelled_spots(101.0, "home", self_unit), None);
    }

    #[test]
    fn npc_catalog_dedup_sort_and_group_parity() {
        let items = vec![
            NpcCatItemIn { self_id: 10.0, rank: Some("d".into()), slot: 7.0 },
            NpcCatItemIn { self_id: 20.0, rank: None, slot: 10.0 },
            NpcCatItemIn { self_id: 30.0, rank: Some("c".into()), slot: 7.0 },
            NpcCatItemIn { self_id: 40.0, rank: Some("none".into()), slot: 0.0 },
        ];
        let entries = vec![
            NpcCatRawEntryIn { town: "Gludin".into(), source_id: 500.0, self_id: 20.0, price: 200.0 },
            NpcCatRawEntryIn { town: "Aden".into(), source_id: 300.0, self_id: 20.0, price: 200.0 },
            NpcCatRawEntryIn { town: "aden".into(), source_id: 200.0, self_id: 10.0, price: 150.0 },
            NpcCatRawEntryIn { town: "Aden".into(), source_id: 100.0, self_id: 10.0, price: 150.0 },
            NpcCatRawEntryIn { town: "Aden".into(), source_id: 90.0, self_id: 10.0, price: 150.0 },
            NpcCatRawEntryIn { town: "Aden".into(), source_id: 10.0, self_id: 30.0, price: 100.0 },
            NpcCatRawEntryIn { town: "Aden".into(), source_id: 10.0, self_id: 40.0, price: 100.0 },
        ];
        let rows = build_npc_catalog_rows(&items, &entries);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].self_id, 10.0);
        assert_eq!(rows[0].town, "aden");
        assert_eq!(rows[1].town, "Aden");
        assert_eq!(rows[1].source_id, 90.0);
        assert_eq!(rows[2].self_id, 20.0);
        assert_eq!(rows[2].town, "Aden");
        assert_eq!(rows[3].town, "Gludin");

        let grouped_in: Vec<NpcCatRowIn> = rows
            .iter()
            .map(|r| NpcCatRowIn {
                source_type: Some(r.source_type.clone()),
                source_id: r.source_id,
                town: Some(r.town.clone()),
                self_id: r.self_id,
                price: r.price,
            })
            .chain(std::iter::once(NpcCatRowIn {
                source_type: Some("npc".into()),
                source_id: 1.0,
                town: None,
                self_id: 10.0,
                price: 50.0,
            }))
            .collect();
        let grouped = group_npc_catalog_offers(&grouped_in);
        assert_eq!(grouped.item_count, 2);
        assert_eq!(grouped.offer_count, 4);
        assert_eq!(grouped.groups[0].offers.len(), 2);
    }

    #[test]
    fn spot_profiles_metrics_and_nan_parity() {
        let m = spot_profile_metrics(5.0, 0.0, 3.0, 0.0, 10.0, f64::NAN);
        assert_eq!(m.avg_level, 5.0);
        assert_eq!(m.spawn_area, None);
        assert_eq!(m.capacity, Some(10.0));
        assert_eq!(m.local_until_level, None);
        assert_eq!(m.rewards.exp, 65.0);
        assert_eq!(m.rewards.sp, 11.0);
        assert_eq!(m.mob.hp, 270.0);
        assert_eq!(m.mob.damage, 18.0);
        assert_eq!(m.risk, 2.0);

        let nan_m = spot_profile_metrics(f64::NAN, f64::NAN, f64::NAN, f64::NAN, 0.0, 0.0);
        assert_eq!(nan_m.avg_level, 1.0);
        assert!(nan_m.risk.is_nan());
    }

    #[test]
    fn bot_route_gates_and_meta_parity() {
        assert!(is_outleveled_ground(10.0, 8.0, 20.0, 9.0));
        assert!(!is_outleveled_ground(10.0, 8.0, 19.0, 9.0));
        assert!(!is_outleveled_ground(f64::NAN, 0.0, 20.0, 9.0));

        assert!(occupation_holds(Some("shopping"), Some("s1"), false, Some("s1"), Some("s1"), true));
        assert!(!occupation_holds(Some("shopping"), Some("s1"), false, Some("s1"), Some("s2"), false));
        assert!(!occupation_holds(Some("hunting"), Some("s1"), false, None, None, false));
        assert!(occupation_holds(Some("selling"), Some("s1"), false, None, Some("s2"), false));

        assert!(no_hunt_here(None, false, None));
        assert!(no_hunt_here(Some("s1"), true, None));
        assert!(no_hunt_here(Some(""), false, None));
        assert!(!no_hunt_here(Some("s1"), false, Some("s2")));

        assert!(farms_plan(false, Some("hunting"), false, 45.0, 45.0, 45.0));
        assert!(!farms_plan(false, Some("hunting"), true, 45.0, 45.0, 45.0));
        assert!(farms_plan(true, None, false, f64::NAN, f64::NAN, f64::NAN));

        let gate = record_gate(&RecordGateIn {
            party_route: true,
            selected_id: "s1".into(),
            current_id: Some("s1".into()),
            party_spot_id: Some("s1".into()),
            repairing_party_position: false,
            chosen_material_route: false,
            is_craft_objective: true,
            shared_spot_id: Some("s2".into()),
        });
        assert!(gate.material_evacuation);
        assert!(!gate.should_skip);

        let meta = record_meta(&RecordMetaIn {
            party_route: false,
            selected_name: None,
            state_region: Some("Dion".into()),
            unsafe_ground: false,
            has_spot_backoff: true,
            active_equipment_plan: true,
            repairing_party_position: false,
        });
        assert_eq!(meta.mode, "solo");
        assert_eq!(meta.region_name, "Dion");
        assert_eq!(meta.reason, "death_pressure_replan");
        assert_eq!(meta.cause.as_deref(), Some("death_pressure"));

        let party_meta = record_meta(&RecordMetaIn {
            party_route: true,
            selected_name: Some("Cruma".into()),
            state_region: Some("Dion".into()),
            unsafe_ground: true,
            has_spot_backoff: false,
            active_equipment_plan: false,
            repairing_party_position: true,
        });
        assert_eq!(party_meta.mode, "party");
        assert_eq!(party_meta.region_name, "Cruma");
        assert_eq!(party_meta.reason, "party_spot_replan");
        assert_eq!(party_meta.cause.as_deref(), Some("position_mismatch"));

        let skip_gate = record_gate(&RecordGateIn {
            party_route: false,
            selected_id: "s1".into(),
            current_id: Some("s1".into()),
            party_spot_id: None,
            repairing_party_position: false,
            chosen_material_route: false,
            is_craft_objective: false,
            shared_spot_id: None,
        });
        assert!(!skip_gate.material_evacuation);
        assert!(skip_gate.should_skip);

        assert!(trip_occupation_holds(&TripOccupationIn {
            held_occupation: Some("shopping:1".into()),
            leaf_activity: Some("shopping".into()),
            leaf_id: Some("2".into()),
            ground_id: Some("s1".into()),
            ground_excluded: false,
            empty_ground: None,
            held_spot_id: Some("s2".into()),
            ground_max_level: 20.0,
            ground_avg_level: 18.0,
            bot_level: 20.0,
            deep_blue_gap: 9.0,
        }));
        assert!(!trip_occupation_holds(&TripOccupationIn {
            held_occupation: Some("shopping:2".into()),
            leaf_activity: Some("shopping".into()),
            leaf_id: Some("2".into()),
            ground_id: Some("s1".into()),
            ground_excluded: false,
            empty_ground: None,
            held_spot_id: Some("s2".into()),
            ground_max_level: 20.0,
            ground_avg_level: 18.0,
            bot_level: 20.0,
            deep_blue_gap: 9.0,
        }));
        assert!(trip_should_ask_empty(Some("s1"), false, None, 5.0, 5.0, 20.0, 9.0));
        assert!(!trip_should_ask_empty(Some("s1"), false, Some("s2"), 15.0, 15.0, 20.0, 9.0));
        assert!(economic_hunt_spot_fits(0.0, 10.0, 25.0));
        assert!(!economic_hunt_spot_fits(0.0, 9.0, 25.0));
        assert!(!economic_hunt_spot_fits(10.0, 10.0, f64::NAN));
    }

    #[test]
    fn visible_look_mixed_and_store_clear() {
        assert_eq!(compare_looks(look(3.0, 0.0, 1.0), look(1.0, 0.0, 3.0)), 0.0);
        assert_eq!(compare_looks(look(2.0, 2.0, 2.0), look(2.0, 1.0, 2.0)), 1.0);
        let mut store = SpotRecordsStore::new();
        let u = ArrivedUnit {
            member_count: 2,
            member_looks: vec![look(1.0, 0.0, 1.0), look(3.0, 1.0, 2.0)],
        };
        for _ in 0..SPOT_RECORD_HELD {
            store.note("s1", 1.5, std::slice::from_ref(&u));
        }
        assert!(store.heard(1.0, None));
        store.clear();
        assert!(!store.heard(1.0, None));
    }
}
