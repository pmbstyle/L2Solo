#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo hunting spot profile metrics
//! (`SpotProfiles`), spot contest reputation (`SpotRecords`), and cold NPC
//! planning catalog indexing (`ColdNpcPlanningCatalog`).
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
    pub people: f64,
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
    pub has_holds: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeardOutcome {
    pub noted: bool,
    pub arriving_count: u32,
    pub known: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AckOutcome {
    pub count: u32,
    pub arriving_count: u32,
    pub heard_bot_ids: Vec<f64>,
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
    let mut holder = HolderLook { look: VisibleLook::default(), people: 0 };
    for unit in units {
        holder.people = holder.people.max(unit.member_count);
        holder.look = best_look(&[holder.look, best_look(&unit.member_looks)]);
    }
    arrival_with_holder(record, pressure, holder)
}

/// Observe a camp after computing the best visible equipment and largest
/// group directly from the world. Avoid constructing nested unit vectors.
pub fn arrival_with_holder(record: Option<&SpotRecord>, pressure: f64, holder: HolderLook) -> ArrivedOutcome {
    if pressure <= SPOT_RECORD_CLEAR {
        return ArrivedOutcome::Clear;
    }
    if !(pressure > 1.0) {
        return ArrivedOutcome::Unchanged;
    }
    let contested = record.map(|r| r.contested).unwrap_or(0).saturating_add(1);
    let held_seq = record.and_then(|r| r.held_seq).filter(|&s| s > 0);
    ArrivedOutcome::Updated(SpotRecord {
        contested,
        holder,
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
    let holder_people = rec.holder.people as f64;
    if looks < 0.0 || holder_people > unit.people {
        return true;
    }
    looks == 0.0
        && holder_people == unit.people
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

    pub fn has_holds(&self) -> bool {
        self.records.values().any(|r| r.held_seq.is_some())
    }

    pub fn arriving_count(&self) -> u32 {
        self.arriving.len() as u32
    }

    pub fn note(&mut self, spot_id: &str, pressure: f64, units: &[ArrivedUnit]) -> NoteOutcome {
        let prev = self.records.get(spot_id).copied();
        match arrived(prev.as_ref(), pressure, units) {
            ArrivedOutcome::Unchanged => NoteOutcome {
                trace_kind: NoteTraceKind::None,
                people: 0,
                contested: 0,
                has_holds: self.has_holds(),
            },
            ArrivedOutcome::Clear => {
                self.records.remove(spot_id);
                let has_holds = self.has_holds();
                if let Some(old) = prev {
                    if old.contested >= SPOT_RECORD_HELD {
                        return NoteOutcome {
                            trace_kind: NoteTraceKind::Cleared,
                            people: 0,
                            contested: old.contested,
                            has_holds,
                        };
                    }
                }
                NoteOutcome {
                    trace_kind: NoteTraceKind::None,
                    people: 0,
                    contested: 0,
                    has_holds,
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
                    has_holds: self.has_holds(),
                }
            }
        }
    }

    fn hear(&mut self, bot_id: f64) -> (bool, bool) {
        self.heard_at.insert(f64_key(bot_id), self.holds);
        (self.has_holds(), self.holds > 0)
    }

    pub fn heard(&mut self, bot_id: f64, proposal_id: Option<&str>) -> HeardOutcome {
        if let Some(pid) = proposal_id.filter(|s| !s.is_empty()) {
            self.arriving.insert(f64_key(bot_id), pid.to_string());
            HeardOutcome {
                noted: false,
                arriving_count: self.arriving_count(),
                known: false,
            }
        } else {
            let (noted, known) = self.hear(bot_id);
            HeardOutcome {
                noted,
                arriving_count: self.arriving_count(),
                known,
            }
        }
    }

    pub fn acked(&mut self, results: &[AckResult]) -> AckOutcome {
        if self.arriving.is_empty() {
            return AckOutcome {
                count: 0,
                arriving_count: 0,
                heard_bot_ids: Vec::new(),
            };
        }
        let mut heard_notes = 0u32;
        let mut heard_bot_ids = Vec::new();
        for res in results {
            let key = f64_key(res.character_id);
            let Some(expected) = self.arriving.remove(&key) else {
                continue;
            };
            if res.ok && res.proposal_id.as_deref() == Some(expected.as_str()) {
                let (noted, known) = self.hear(res.character_id);
                if known {
                    heard_bot_ids.push(res.character_id);
                }
                if noted {
                    heard_notes += 1;
                }
            }
        }
        AckOutcome {
            count: heard_notes,
            arriving_count: self.arriving_count(),
            heard_bot_ids,
        }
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
            people: 1.0,
            caution: Some(0.9),
            assertiveness: Some(0.1),
        }));

        rec.contested = SPOT_RECORD_HELD;
        // Weaker gear repelled even with assertive persona
        assert!(repels(Some(&rec), RepelUnit {
            look: look(1.0, 0.0, 1.0),
            people: 1.0,
            caution: Some(0.1),
            assertiveness: Some(0.9),
        }));
        // Equal gear + equal people: cautious repelled, assertive stays
        assert!(repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: 1.0,
            caution: Some(0.8),
            assertiveness: Some(0.2),
        }));
        assert!(!repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: 1.0,
            caution: Some(0.1),
            assertiveness: Some(0.9),
        }));
        // Missing traits default to 0.5 each -> not repelled
        assert!(!repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: 1.0,
            caution: None,
            assertiveness: None,
        }));
        // NaN traits fall back to 0.0
        assert!(repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: 1.0,
            caution: Some(0.2),
            assertiveness: Some(f64::NAN),
        }));
        // NaN unit.people does NOT coerce to 0 -> holder.people > NaN is false
        assert!(!repels(Some(&rec), RepelUnit {
            look: look(2.0, 0.0, 2.0),
            people: f64::NAN,
            caution: Some(0.9),
            assertiveness: Some(0.1),
        }));
        // Stronger look still repels even with NaN people
        assert!(repels(Some(&rec), RepelUnit {
            look: look(1.0, 0.0, 1.0),
            people: f64::NAN,
            caution: Some(0.1),
            assertiveness: Some(0.9),
        }));
    }

    #[test]
    fn spot_records_store_hears_acks_and_clears() {
        let mut store = SpotRecordsStore::new();
        let holder = ArrivedUnit {
            member_count: 1,
            member_looks: vec![look(2.0, 0.0, 2.0)],
        };
        let h0 = store.heard(101.0, None);
        assert!(!h0.noted);
        assert!(!h0.known);
        assert_eq!(h0.arriving_count, 0);
        assert!(!store.has_holds());
        for n in 1..=SPOT_RECORD_HELD {
            let out = store.note("best", 1.5, std::slice::from_ref(&holder));
            assert_eq!(out.trace_kind, if n == SPOT_RECORD_HELD { NoteTraceKind::Held } else { NoteTraceKind::None });
            assert_eq!(out.has_holds, n >= SPOT_RECORD_HELD);
        }
        assert!(store.has_holds());
        // Bot heard before hold -> repelled list empty
        let self_unit = RepelUnit {
            look: look(1.0, 0.0, 1.0),
            people: 1.0,
            caution: Some(0.8),
            assertiveness: Some(0.2),
        };
        assert_eq!(store.repelled_spots(101.0, "home", self_unit), None);

        // Far bot registers proposal, rejected ack does not hear, matching ack hears
        let h1 = store.heard(101.0, Some("step-1"));
        assert!(!h1.noted);
        assert!(!h1.known);
        assert_eq!(h1.arriving_count, 1);
        let ack1 = store.acked(&[AckResult {
            character_id: 101.0,
            ok: false,
            proposal_id: Some("step-1".into()),
        }]);
        assert_eq!(ack1.count, 0);
        assert_eq!(ack1.arriving_count, 0);
        assert!(ack1.heard_bot_ids.is_empty());
        assert_eq!(store.repelled_spots(101.0, "home", self_unit), None);

        let h2 = store.heard(101.0, Some("step-2"));
        assert_eq!(h2.arriving_count, 1);
        let ack2 = store.acked(&[AckResult {
            character_id: 101.0,
            ok: true,
            proposal_id: Some("step-2".into()),
        }]);
        assert_eq!(ack2.count, 1);
        assert_eq!(ack2.arriving_count, 0);
        assert_eq!(ack2.heard_bot_ids, vec![101.0]);
        assert_eq!(store.repelled_spots(101.0, "home", self_unit), Some(vec!["best".to_string()]));
        // Standing on the spot keeps it
        assert_eq!(store.repelled_spots(101.0, "best", self_unit), Some(vec![]));

        // Clearing emits cleared trace and removes spot
        let cleared = store.note("best", 0.7, &[holder]);
        assert_eq!(cleared.trace_kind, NoteTraceKind::Cleared);
        assert_eq!(cleared.contested, SPOT_RECORD_HELD);
        assert!(!cleared.has_holds);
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
        let h = store.heard(1.0, None);
        assert!(h.noted && h.known);
        assert!(store.has_holds());
        store.clear();
        assert!(!store.has_holds());
        let h2 = store.heard(1.0, None);
        assert!(!h2.noted && !h2.known);
    }
}
