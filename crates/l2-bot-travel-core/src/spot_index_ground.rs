//! Pure-safe Rust domain kernels for:
//! - `SpotOccupancyIndex` (`BotSpotOccupancyIndex`, `occ_state_key`, `occ_occupied_spot_id`)
//! - `SpotIndex` (`BotSpotIndex`, `BotSpotNpcWeights`, `pieces_of`, `covers`)
//! - `BotHuntingGroundPolicy` (grade gates, zone name patterns, party/solo readiness)
//! - `BotClassPolicy` (C4 skill tree learning levels, mode, profile, reserves, buffs)
//! - `GearMarks` (seller/funding/buy refusal classification, mark/quote eviction & lifetimes)

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{f64_key, js_max, js_min};

// ============================================================================
// 1. SpotOccupancyIndex
// ============================================================================

#[inline]
fn non_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|v| !v.is_empty())
}

pub fn occ_state_key(
    character_id: Option<&str>,
    name: Option<&str>,
    generated_index: Option<&str>,
) -> String {
    non_empty(character_id)
        .or_else(|| non_empty(name))
        .or_else(|| non_empty(generated_index))
        .unwrap_or("")
        .to_string()
}

pub fn occ_occupied_spot_id(
    activity: Option<&str>,
    travel_spot_id: Option<&str>,
    spot_id: Option<&str>,
) -> Option<String> {
    if activity == Some("traveling") {
        if let Some(tid) = non_empty(travel_spot_id) {
            return Some(tid.to_string());
        }
    }
    if matches!(
        activity,
        Some("merchant" | "shopping" | "crafting" | "traveling")
    ) {
        return None;
    }
    non_empty(spot_id).map(|s| s.to_string())
}

#[derive(Debug, Default, Clone)]
struct OrderedStringSet {
    pos: HashMap<String, u64>,
    order: BTreeMap<u64, String>,
    next_seq: u64,
}

impl OrderedStringSet {
    fn insert(&mut self, key: String) -> bool {
        if self.pos.contains_key(&key) {
            return false;
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.pos.insert(key.clone(), seq);
        self.order.insert(seq, key);
        true
    }

    fn remove(&mut self, key: &str) -> bool {
        if let Some(seq) = self.pos.remove(key) {
            self.order.remove(&seq);
            true
        } else {
            false
        }
    }

    fn contains(&self, key: &str) -> bool {
        self.pos.contains_key(key)
    }

    fn len(&self) -> usize {
        self.pos.len()
    }

    fn is_empty(&self) -> bool {
        self.pos.is_empty()
    }

    fn iter(&self) -> impl Iterator<Item = &String> {
        self.order.values()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OccPlace {
    spot_id: Option<String>,
    traveling: bool,
}

#[derive(Debug, Default, Clone)]
pub struct BotSpotOccupancyIndex {
    places: HashMap<String, OccPlace>,
    physical: HashMap<String, OrderedStringSet>,
    spot_order: OrderedStringSet,
    revisions: HashMap<String, u64>,
    changes: u64,
}

impl BotSpotOccupancyIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bump(&mut self, spot_id: Option<&str>) {
        if let Some(id) = non_empty(spot_id) {
            self.changes += 1;
            self.revisions.insert(id.to_string(), self.changes);
        }
    }

    pub fn spot_version(&self, spot_id: Option<&str>) -> f64 {
        non_empty(spot_id)
            .and_then(|id| self.revisions.get(id))
            .copied()
            .unwrap_or(0) as f64
    }

    fn add_member(&mut self, spot_id: Option<&str>, key: &str) {
        if let Some(id) = non_empty(spot_id) {
            if let Some(set) = self.physical.get_mut(id) {
                set.insert(key.to_string());
            } else {
                let mut set = OrderedStringSet::default();
                set.insert(key.to_string());
                self.physical.insert(id.to_string(), set);
                self.spot_order.insert(id.to_string());
            }
        }
    }

    fn remove_member(&mut self, spot_id: Option<&str>, key: &str) {
        if let Some(id) = non_empty(spot_id) {
            let empty = if let Some(set) = self.physical.get_mut(id) {
                set.remove(key);
                set.is_empty()
            } else {
                false
            };
            if empty {
                self.physical.remove(id);
                self.spot_order.remove(id);
            }
        }
    }

    /// Removes `key` from `places` and `physical`.
    /// Returns `None` if `key` was not present, or `Some(old_spot_id)` if it was.
    pub fn remove_place(&mut self, key: &str, moved: bool) -> Option<Option<String>> {
        let place = self.places.remove(key)?;
        self.remove_member(place.spot_id.as_deref(), key);
        if moved {
            self.bump(place.spot_id.as_deref());
        }
        Some(place.spot_id)
    }

    pub fn set_empty_place(&mut self, key: String) {
        let before = self.remove_place(&key, false).flatten();
        self.places.insert(
            key,
            OccPlace {
                spot_id: None,
                traveling: false,
            },
        );
        if before.is_some() {
            self.bump(before.as_deref());
        }
    }

    pub fn update_state(
        &mut self,
        key: String,
        activity: Option<&str>,
        travel_spot_id: Option<&str>,
        spot_id: Option<&str>,
    ) {
        let new_spot = occ_occupied_spot_id(activity, travel_spot_id, spot_id);
        let traveling = activity == Some("traveling");
        let before_spot = self.remove_place(&key, false).flatten();
        self.places.insert(
            key.clone(),
            OccPlace {
                spot_id: new_spot.clone(),
                traveling,
            },
        );
        self.add_member(new_spot.as_deref(), &key);
        if before_spot != new_spot {
            self.bump(before_spot.as_deref());
            self.bump(new_spot.as_deref());
        }
    }

    pub fn physical_size(&self, spot_id: Option<&str>, exclude_key: Option<&str>) -> u32 {
        let Some(id) = non_empty(spot_id) else {
            return 0;
        };
        let Some(members) = self.physical.get(id) else {
            return 0;
        };
        let excluded = exclude_key.is_some_and(|k| members.contains(k));
        let len = members.len().saturating_sub(usize::from(excluded));
        len.min(u32::MAX as usize) as u32
    }

    pub fn physical_count(
        &self,
        spot_id: Option<&str>,
        exclude_key: Option<&str>,
        exclude_keys: Option<&[String]>,
        standing_only: bool,
    ) -> u32 {
        let Some(id) = non_empty(spot_id) else {
            return 0;
        };
        let Some(members) = self.physical.get(id) else {
            return 0;
        };
        let mut count: u32 = 0;
        for key in members.iter() {
            if exclude_key.is_some_and(|ex| ex == key) {
                continue;
            }
            if exclude_keys.is_some_and(|list| list.iter().any(|ex| ex == key)) {
                continue;
            }
            if standing_only
                && self
                    .places
                    .get(key)
                    .is_some_and(|place| place.traveling)
            {
                continue;
            }
            count = count.saturating_add(1);
        }
        count
    }

    pub fn member_keys(&self, spot_id: Option<&str>) -> Vec<String> {
        let Some(id) = non_empty(spot_id) else {
            return Vec::new();
        };
        let Some(members) = self.physical.get(id) else {
            return Vec::new();
        };
        members.iter().cloned().collect()
    }

    pub fn spot_ids(&self) -> Vec<String> {
        self.spot_order.iter().cloned().collect()
    }

    pub fn owners_size(&self) -> u32 {
        self.places.len().min(u32::MAX as usize) as u32
    }

    pub fn physical_spots_size(&self) -> u32 {
        self.physical.len().min(u32::MAX as usize) as u32
    }

    pub fn clear(&mut self) {
        let active: Vec<String> = self.spot_order.iter().cloned().collect();
        for spot_id in active {
            self.bump(Some(&spot_id));
        }
        self.places.clear();
        self.physical.clear();
        self.spot_order = OrderedStringSet::default();
    }

    pub fn hunters_on(&self, spot_id: Option<&str>, exclude_key: Option<&str>) -> u32 {
        if non_empty(spot_id).is_none() {
            return 1;
        }
        match exclude_key {
            None => self.physical_size(spot_id, None).max(1),
            Some(key) => self.physical_size(spot_id, Some(key)).saturating_add(1),
        }
    }
}

// ============================================================================
// 2. SpotIndex
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct SpotPiece {
    pub cell: Option<String>,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotJoinIn {
    pub id: Option<String>,
    pub piece: SpotPiece,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotIndexRowIn {
    pub id: String,
    pub raid_boss: bool,
    pub floor: Option<SpotPiece>,
    pub joins: Vec<SpotJoinIn>,
    pub npc_self_ids: Vec<f64>,
}

#[inline]
pub fn in_band(piece: &SpotPiece, z: f64) -> bool {
    piece.low.is_none_or(|low| z >= low) && piece.high.is_none_or(|high| z < high)
}

pub fn pieces_of(
    spot_id: &str,
    floor: Option<&SpotPiece>,
    joins: &[SpotPiece],
) -> Vec<SpotPiece> {
    let own = floor.cloned().unwrap_or_else(|| SpotPiece {
        cell: Some(spot_id.to_string()),
        low: None,
        high: None,
    });
    let mut out = Vec::with_capacity(1 + joins.len());
    out.push(own);
    out.extend_from_slice(joins);
    out
}

pub fn covers(
    spot_id: &str,
    floor: Option<&SpotPiece>,
    joins: &[SpotPiece],
    cell: &str,
    z: Option<f64>,
) -> bool {
    let z_finite = z.filter(|v| v.is_finite());
    pieces_of(spot_id, floor, joins).into_iter().any(|piece| {
        piece.cell.as_deref() == Some(cell) && z_finite.is_none_or(|zv| in_band(&piece, zv))
    })
}

#[derive(Debug, Clone)]
struct CellSpotEntry {
    piece: SpotPiece,
    spot_id: String,
    ordinal: u32,
}

#[derive(Debug, Default, Clone)]
pub struct BotSpotIndex {
    id_entries: Vec<(String, u32)>,
    id_to_ord: HashMap<String, u32>,
    cells: HashMap<String, Vec<CellSpotEntry>>,
    by_npc: HashMap<i64, Vec<u32>>,
}

impl BotSpotIndex {
    pub fn build(rows: &[SpotIndexRowIn]) -> Self {
        let mut id_entries: Vec<(String, u32)> = Vec::with_capacity(rows.len());
        let mut id_to_pos: HashMap<String, usize> = HashMap::with_capacity(rows.len());

        for (idx, row) in rows.iter().enumerate() {
            let ord = idx.min(u32::MAX as usize) as u32;
            if let Some(&pos) = id_to_pos.get(&row.id) {
                id_entries[pos].1 = ord;
            } else {
                let pos = id_entries.len();
                id_entries.push((row.id.clone(), ord));
                id_to_pos.insert(row.id.clone(), pos);
            }
        }

        for (idx, row) in rows.iter().enumerate() {
            let ord = idx.min(u32::MAX as usize) as u32;
            for join in &row.joins {
                if let Some(jid) = join.id.as_deref().filter(|s| !s.is_empty()) {
                    if !id_to_pos.contains_key(jid) {
                        let pos = id_entries.len();
                        id_entries.push((jid.to_string(), ord));
                        id_to_pos.insert(jid.to_string(), pos);
                    }
                }
            }
        }

        let mut id_to_ord = HashMap::with_capacity(id_entries.len());
        for (id, ord) in &id_entries {
            id_to_ord.insert(id.clone(), *ord);
        }

        let mut cells: HashMap<String, Vec<CellSpotEntry>> = HashMap::new();
        let mut by_npc: HashMap<i64, Vec<u32>> = HashMap::new();
        let mut seen_ords: HashSet<u32> = HashSet::with_capacity(rows.len());

        for &(_, ord) in &id_entries {
            if !seen_ords.insert(ord) {
                continue;
            }
            let Some(row) = rows.get(ord as usize) else {
                continue;
            };
            if !row.raid_boss {
                let join_pieces: Vec<SpotPiece> =
                    row.joins.iter().map(|j| j.piece.clone()).collect();
                for piece in pieces_of(&row.id, row.floor.as_ref(), &join_pieces) {
                    if let Some(cell) = piece.cell.clone() {
                        cells
                            .entry(cell)
                            .or_default()
                            .push(CellSpotEntry {
                                piece,
                                spot_id: row.id.clone(),
                                ordinal: ord,
                            });
                    }
                }
            }

            let mut seen_npcs: HashSet<i64> = HashSet::new();
            for &raw_id in &row.npc_self_ids {
                if !raw_id.is_finite()
                    || raw_id < 1.0
                    || raw_id > 9_007_199_254_740_991.0
                    || raw_id.fract() != 0.0
                {
                    continue;
                }
                let npc_id = raw_id as i64;
                if seen_npcs.insert(npc_id) {
                    by_npc.entry(npc_id).or_default().push(ord);
                }
            }
        }

        Self {
            id_entries,
            id_to_ord,
            cells,
            by_npc,
        }
    }

    pub fn id_entries(&self) -> &[(String, u32)] {
        &self.id_entries
    }

    pub fn spot_by_id(&self, spot_id: &str) -> Option<u32> {
        self.id_to_ord.get(spot_id).copied()
    }

    pub fn spot_at(&self, cell: &str, z: Option<f64>) -> Option<u32> {
        let rows = self.cells.get(cell)?;
        if rows.len() == 1 {
            return Some(rows[0].ordinal);
        }
        let Some(zv) = z.filter(|v| v.is_finite()) else {
            return Some(
                rows.iter()
                    .find(|row| row.spot_id == cell)
                    .unwrap_or(&rows[0])
                    .ordinal,
            );
        };
        Some(
            rows.iter()
                .find(|row| in_band(&row.piece, zv))
                .unwrap_or(&rows[0])
                .ordinal,
        )
    }

    pub fn spots_for_npc(&self, npc_id: f64) -> Vec<u32> {
        if !npc_id.is_finite()
            || npc_id.fract() != 0.0
            || npc_id < 1.0
            || npc_id > 9_007_199_254_740_991.0
        {
            return Vec::new();
        }
        self.by_npc
            .get(&(npc_id as i64))
            .cloned()
            .unwrap_or_default()
    }
}

#[derive(Debug, Default, Clone)]
pub struct BotSpotNpcWeights {
    total_count: f64,
    by_npc: HashMap<u64, f64>,
}

impl BotSpotNpcWeights {
    pub fn build(entries: &[(f64, f64)]) -> Self {
        let mut total_count = 0.0;
        let mut by_npc: HashMap<u64, f64> = HashMap::with_capacity(entries.len());
        for &(self_id, raw_count) in entries {
            let count = if raw_count.is_nan() || raw_count <= 0.0 {
                0.0
            } else {
                raw_count
            };
            total_count += count;
            if !self_id.is_nan() {
                let key = f64_key(self_id);
                *by_npc.entry(key).or_insert(0.0) += count;
            }
        }
        Self {
            total_count,
            by_npc,
        }
    }

    pub fn query(&self, npc_id: f64) -> (f64, f64) {
        let count = if npc_id.is_nan() {
            0.0
        } else {
            self.by_npc.get(&f64_key(npc_id)).copied().unwrap_or(0.0)
        };
        (count, self.total_count)
    }

    pub fn entries(&self) -> (f64, Vec<(f64, f64)>) {
        let mut items: Vec<(f64, f64)> = self
            .by_npc
            .iter()
            .map(|(&bits, &count)| (f64::from_bits(bits), count))
            .collect();
        items.sort_by(|a, b| crate::f64_cmp_asc(a.0, b.0));
        (self.total_count, items)
    }
}

// ============================================================================
// 3. BotHuntingGroundPolicy
// ============================================================================

pub const DANGEROUS_SOLO_TAGS: &[&str] = &["catacomb", "party_required"];

pub fn grade_for_level(level: f64) -> &'static str {
    let v = if level.is_nan() || level == 0.0 {
        1.0
    } else {
        level
    };
    if v >= 76.0 {
        "s"
    } else if v >= 61.0 {
        "a"
    } else if v >= 52.0 {
        "b"
    } else if v >= 40.0 {
        "c"
    } else if v >= 20.0 {
        "d"
    } else {
        "none"
    }
}

pub fn grade_rank(grade: Option<&str>) -> u32 {
    match grade.unwrap_or_default().trim().as_bytes() {
        [b'd' | b'D'] => 1,
        [b'c' | b'C'] => 2,
        [b'b' | b'B'] => 3,
        [b'a' | b'A'] => 4,
        [b's' | b'S'] => 5,
        _ => 0,
    }
}

#[inline]
pub fn expected_grade_rank(level: f64) -> u32 {
    grade_rank(Some(grade_for_level(level)))
}

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn has_word_bounds(bytes: &[u8], start: usize, end: usize) -> bool {
    let left_ok = start == 0 || !is_word_byte(bytes[start - 1]);
    let right_ok = end == bytes.len() || !is_word_byte(bytes[end]);
    left_ok && right_ok
}

fn contains_word_phrase_ci(haystack: &str, phrase: &str) -> bool {
    let h = haystack.as_bytes();
    let p = phrase.as_bytes();
    if p.is_empty() || h.len() < p.len() {
        return false;
    }
    for i in 0..=h.len() - p.len() {
        if has_word_bounds(h, i, i + p.len()) && h[i..i + p.len()].eq_ignore_ascii_case(p) {
            return true;
        }
    }
    false
}

fn matches_cruma_ci(identity: &str) -> bool {
    contains_word_phrase_ci(identity, "cruma tower") || contains_word_phrase_ci(identity, "cruma")
}

fn matches_toi_ci(identity: &str) -> bool {
    contains_word_phrase_ci(identity, "tower of insolence")
}

fn matches_antharas_lair_ci(identity: &str) -> bool {
    contains_word_phrase_ci(identity, "antharas's lair")
        || contains_word_phrase_ci(identity, "antharas' lair")
        || contains_word_phrase_ci(identity, "antharas lair")
        || contains_word_phrase_ci(identity, "lair of antharas")
}

fn matches_catacomb_or_necro_ci(identity: &str) -> bool {
    contains_word_phrase_ci(identity, "catacomb")
        || contains_word_phrase_ci(identity, "necropolis")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroundNameFacts {
    pub dangerous: bool,
    pub deep_party: bool,
    pub configured_grade: Option<u32>,
}

pub fn ground_name_facts(identity: &str) -> GroundNameFacts {
    let cata_or_necro = matches_catacomb_or_necro_ci(identity);
    let cruma = matches_cruma_ci(identity);
    let toi = matches_toi_ci(identity);
    let antharas = matches_antharas_lair_ci(identity);
    let configured_grade = if cruma {
        Some(grade_rank(Some("c")))
    } else if toi {
        Some(grade_rank(Some("b")))
    } else if antharas {
        Some(grade_rank(Some("a")))
    } else {
        None
    };
    GroundNameFacts {
        dangerous: cata_or_necro || cruma || toi || antharas,
        deep_party: cata_or_necro || toi || antharas,
        configured_grade,
    }
}

pub fn ground_is_dangerous(tags: &[String], identity: &str) -> bool {
    tags.iter()
        .any(|tag| tag == "catacomb" || tag == "party_required")
        || ground_name_facts(identity).dangerous
}

pub fn ground_is_party(
    mode: Option<&str>,
    opt_party: Option<bool>,
    has_party_id: bool,
    activity: Option<&str>,
) -> bool {
    if opt_party == Some(true) || has_party_id || activity == Some("grouped") {
        return true;
    }
    if let Some(m) = mode {
        let lower = m.to_ascii_lowercase();
        return lower == "duo" || lower == "party";
    }
    false
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroundEquipItem {
    pub kind: String,
    pub rank: String,
    pub slot: f64,
}

#[inline]
fn is_ground_weapon(item: &GroundEquipItem) -> bool {
    item.kind.starts_with("Weapon.") || item.slot == 7.0 || item.slot == 14.0
}

#[inline]
fn is_ground_armor(item: &GroundEquipItem) -> bool {
    matches!(
        item.slot,
        6.0 | 8.0 | 9.0 | 10.0 | 11.0 | 12.0 | 15.0
    )
}

#[inline]
fn finite_or(val: Option<f64>, fallback: f64) -> f64 {
    match val {
        Some(v) if v.is_finite() => v,
        _ => fallback,
    }
}

/// Grade shared by the JS wire projection and the native equipped-kit cache.
/// None means that no quality of gear can admit this solo hunter yet.
pub fn exceptional_solo_grade(
    spot_min_level: Option<f64>,
    spot_avg_level: Option<f64>,
    spot_max_level: Option<f64>,
    level_in: Option<f64>,
    deep_party: bool,
    configured_grade: Option<u32>,
) -> Option<u32> {
    let level = js_max(1.0, finite_or(level_in, 1.0));
    let max_level = js_max(
        1.0,
        finite_or(spot_max_level.or(spot_avg_level).or(spot_min_level), level),
    );
    let equipment_grade = if let Some(cfg_grade) = configured_grade {
        let minimum_level = js_max(1.0, finite_or(spot_min_level.or(spot_avg_level), level));
        if level < minimum_level {
            return None;
        }
        cfg_grade
    } else {
        if level < max_level + 6.0 {
            return None;
        }
        let minimum_grade = if deep_party {
            grade_rank(Some("s"))
        } else {
            expected_grade_rank(max_level) + 1
        };
        let eq_grade = expected_grade_rank(level);
        if eq_grade < minimum_grade || eq_grade <= expected_grade_rank(max_level) {
            return None;
        }
        eq_grade
    };
    Some(equipment_grade)
}

pub fn has_exceptional_solo_readiness_with_facts(
    spot_min_level: Option<f64>,
    spot_avg_level: Option<f64>,
    spot_max_level: Option<f64>,
    level_in: Option<f64>,
    deep_party: bool,
    configured_grade: Option<u32>,
    equipped: &[GroundEquipItem],
) -> bool {
    let Some(equipment_grade) = exceptional_solo_grade(
        spot_min_level, spot_avg_level, spot_max_level, level_in, deep_party, configured_grade,
    ) else {
        return false;
    };
    let Some(weapon) = equipped.iter().find(|item| is_ground_weapon(item)) else {
        return false;
    };
    if grade_rank(Some(&weapon.rank)) < equipment_grade {
        return false;
    }

    let mut armor_count = 0usize;
    let mut qualifying_armor = 0usize;
    for item in equipped {
        if is_ground_armor(item) {
            armor_count += 1;
            if grade_rank(Some(&item.rank)) >= equipment_grade {
                qualifying_armor += 1;
            }
        }
    }
    armor_count >= 4 && qualifying_armor >= 4
}

pub fn has_exceptional_solo_readiness(
    spot_min_level: Option<f64>,
    spot_avg_level: Option<f64>,
    spot_max_level: Option<f64>,
    level_in: Option<f64>,
    tags: &[String],
    identity: &str,
    equipped: &[GroundEquipItem],
) -> bool {
    let names = ground_name_facts(identity);
    let deep_party = tags
        .iter()
        .any(|tag| tag == "catacomb" || tag == "deep_party")
        || names.deep_party;
    has_exceptional_solo_readiness_with_facts(
        spot_min_level,
        spot_avg_level,
        spot_max_level,
        level_in,
        deep_party,
        names.configured_grade,
        equipped,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroundEvaluation {
    pub allowed: bool,
    pub requires_party: bool,
    pub grouped: bool,
    pub exceptional_solo_ready: bool,
    pub reason: &'static str,
}

pub fn ground_evaluate(
    requires_party: bool,
    grouped: bool,
    exceptional_solo_ready: bool,
    admission_denied: bool,
) -> GroundEvaluation {
    let allowed = !admission_denied && (!requires_party || grouped || exceptional_solo_ready);
    let reason = if allowed {
        if exceptional_solo_ready {
            "exceptional_solo_readiness"
        } else if grouped {
            "party_ready"
        } else {
            "ordinary_hunting_ground"
        }
    } else if admission_denied {
        "seven_signs_access"
    } else {
        "party_required_hunting_ground"
    };
    GroundEvaluation {
        allowed,
        requires_party,
        grouped,
        exceptional_solo_ready,
        reason,
    }
}

// ============================================================================
// 4. BotClassPolicy (C4 skill tree + class progression + policy rules)
// ============================================================================

pub const SUPPORTED_CLASS_IDS: &[u16] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49,
    50, 51, 52, 53, 54, 55, 56, 57, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102,
    103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118,
];

pub const THIRD_CLASS_PARENTS: &[(u16, u16)] = &[
    (88, 2), (89, 3), (90, 5), (91, 6), (92, 9), (93, 8), (94, 12), (95, 13), (96, 14),
    (97, 16), (98, 17), (99, 20), (100, 21), (101, 23), (102, 24), (103, 27), (104, 28),
    (105, 30), (106, 33), (107, 34), (108, 36), (109, 37), (110, 40), (111, 41), (112, 43),
    (113, 46), (114, 48), (115, 51), (116, 52), (117, 55), (118, 57),
];

pub const CLASS_PARENTS: &[(u16, u16)] = &[
    (1, 0), (2, 1), (3, 1), (4, 0), (5, 4), (6, 4), (7, 0), (8, 7), (9, 7), (11, 10), (12, 11),
    (13, 11), (14, 11), (15, 10), (16, 15), (17, 15), (19, 18), (20, 19), (21, 19), (22, 18),
    (23, 22), (24, 22), (26, 25), (27, 26), (28, 26), (29, 25), (30, 29), (32, 31), (33, 32),
    (34, 32), (35, 31), (36, 35), (37, 35), (39, 38), (40, 39), (41, 39), (42, 38), (43, 42),
    (45, 44), (46, 45), (47, 44), (48, 47), (50, 49), (51, 50), (52, 50), (54, 53), (55, 54),
    (56, 53), (57, 56), (88, 2), (89, 3), (90, 5), (91, 6), (92, 9), (93, 8), (94, 12), (95, 13),
    (96, 14), (97, 16), (98, 17), (99, 20), (100, 21), (101, 23), (102, 24), (103, 27), (104, 28),
    (105, 30), (106, 33), (107, 34), (108, 36), (109, 37), (110, 40), (111, 41), (112, 43),
    (113, 46), (114, 48), (115, 51), (116, 52), (117, 55), (118, 57),
];

/// Sorted `(class_id, skill_id, min_p_level)` entries from C4 skill trees.
pub const SKILL_TREE_RAW: &[(u16, u32, u8)] = &[
    (0, 3, 5), (0, 16, 5), (0, 56, 5), (0, 141, 5), (0, 142, 5), (0, 194, 1), (0, 226, 5), (0, 1320, 5),
    (0, 1322, 1), (1, 75, 32), (1, 78, 20), (1, 100, 20), (1, 121, 28), (1, 148, 24), (1, 211, 20), (1, 212, 24),
    (1, 216, 20), (1, 227, 20), (1, 231, 20), (1, 239, 20), (1, 245, 20), (1, 255, 20), (1, 256, 24), (1, 257, 20),
    (1, 287, 36), (1, 312, 20), (1, 1320, 20), (2, 1, 40), (2, 5, 46), (2, 6, 40), (2, 7, 49), (2, 8, 40),
    (2, 9, 43), (2, 78, 43), (2, 80, 52), (2, 87, 40), (2, 88, 58), (2, 104, 46), (2, 144, 40), (2, 190, 40),
    (2, 212, 40), (2, 227, 40), (2, 231, 40), (2, 239, 40), (2, 257, 40), (2, 260, 40), (2, 261, 55), (2, 287, 49),
    (2, 290, 43), (2, 297, 64), (2, 312, 40), (2, 1320, 43), (3, 36, 40), (3, 48, 40), (3, 80, 52), (3, 87, 40),
    (3, 88, 58), (3, 104, 46), (3, 116, 43), (3, 121, 40), (3, 130, 46), (3, 181, 55), (3, 211, 43), (3, 212, 40),
    (3, 216, 40), (3, 227, 40), (3, 231, 40), (3, 239, 40), (3, 286, 43), (3, 287, 49), (3, 290, 43), (3, 312, 40),
    (3, 317, 40), (3, 320, 66), (3, 1320, 43), (4, 28, 24), (4, 45, 28), (4, 70, 20), (4, 82, 20), (4, 92, 20),
    (4, 110, 20), (4, 112, 24), (4, 147, 20), (4, 153, 20), (4, 191, 36), (4, 217, 20), (4, 232, 20), (4, 239, 20),
    (4, 1320, 20), (5, 18, 40), (5, 28, 40), (5, 44, 40), (5, 49, 46), (5, 69, 52), (5, 72, 43), (5, 82, 40),
    (5, 92, 40), (5, 97, 52), (5, 110, 46), (5, 112, 43), (5, 147, 40), (5, 153, 40), (5, 191, 43), (5, 196, 43),
    (5, 197, 40), (5, 217, 40), (5, 232, 40), (5, 239, 40), (5, 262, 40), (5, 291, 52), (5, 318, 46), (5, 322, 64),
    (5, 1320, 43), (6, 18, 40), (6, 28, 40), (6, 46, 40), (6, 65, 46), (6, 70, 40), (6, 72, 43), (6, 82, 40),
    (6, 86, 40), (6, 92, 40), (6, 103, 46), (6, 110, 46), (6, 112, 43), (6, 127, 43), (6, 147, 40), (6, 153, 40),
    (6, 191, 43), (6, 217, 40), (6, 232, 40), (6, 239, 40), (6, 283, 40), (6, 291, 52), (6, 322, 64), (6, 1320, 43),
    (7, 4, 20), (7, 16, 20), (7, 27, 20), (7, 56, 20), (7, 96, 24), (7, 99, 32), (7, 101, 36), (7, 111, 28),
    (7, 113, 20), (7, 137, 28), (7, 148, 24), (7, 168, 36), (7, 169, 28), (7, 171, 36), (7, 173, 20), (7, 193, 24),
    (7, 195, 20), (7, 198, 24), (7, 208, 20), (7, 209, 20), (7, 225, 28), (7, 233, 20), (7, 239, 20), (7, 256, 24),
    (7, 312, 20), (7, 1320, 20), (8, 4, 46), (8, 11, 49), (8, 12, 43), (8, 27, 40), (8, 30, 40), (8, 51, 52),
    (8, 60, 40), (8, 96, 49), (8, 106, 43), (8, 111, 55), (8, 137, 40), (8, 148, 40), (8, 168, 46), (8, 169, 43),
    (8, 171, 43), (8, 173, 55), (8, 193, 40), (8, 195, 55), (8, 198, 46), (8, 209, 40), (8, 221, 40), (8, 225, 43),
    (8, 233, 40), (8, 239, 40), (8, 263, 40), (8, 312, 40), (8, 1320, 43), (9, 19, 40), (9, 24, 46), (9, 99, 55),
    (9, 101, 40), (9, 113, 40), (9, 131, 40), (9, 148, 40), (9, 169, 43), (9, 171, 43), (9, 208, 40), (9, 225, 43),
    (9, 233, 40), (9, 239, 40), (9, 303, 46), (9, 312, 40), (9, 313, 60), (9, 323, 66), (9, 324, 72), (9, 1320, 43),
    (10, 118, 1), (10, 146, 7), (10, 163, 1), (10, 194, 1), (10, 214, 1), (10, 244, 7), (10, 249, 7), (10, 1011, 7),
    (10, 1012, 7), (10, 1015, 14), (10, 1027, 14), (10, 1040, 7), (10, 1068, 7), (10, 1147, 14), (10, 1164, 14), (10, 1168, 7),
    (10, 1177, 1), (10, 1184, 7), (10, 1216, 1), (10, 1320, 5), (10, 1322, 1), (11, 146, 20), (11, 164, 20), (11, 212, 35),
    (11, 213, 20), (11, 228, 25), (11, 229, 25), (11, 234, 20), (11, 239, 20), (11, 249, 20), (11, 285, 20), (11, 1069, 25),
    (11, 1078, 20), (11, 1083, 25), (11, 1111, 20), (11, 1126, 25), (11, 1127, 20), (11, 1144, 35), (11, 1147, 20), (11, 1151, 30),
    (11, 1157, 25), (11, 1160, 35), (11, 1164, 20), (11, 1167, 25), (11, 1168, 20), (11, 1172, 20), (11, 1181, 20), (11, 1184, 20),
    (11, 1220, 20), (11, 1222, 35), (11, 1225, 20), (11, 1274, 20), (11, 1320, 20), (12, 146, 40), (12, 164, 48), (12, 212, 44),
    (12, 213, 40), (12, 228, 40), (12, 229, 44), (12, 234, 40), (12, 239, 40), (12, 249, 40), (12, 285, 40), (12, 1056, 48),
    (12, 1069, 40), (12, 1072, 44), (12, 1074, 40), (12, 1078, 44), (12, 1083, 40), (12, 1160, 40), (12, 1171, 40), (12, 1230, 40),
    (12, 1231, 40), (12, 1232, 40), (12, 1233, 48), (12, 1275, 40), (12, 1285, 66), (12, 1288, 68), (12, 1289, 70), (12, 1292, 72),
    (12, 1296, 58), (12, 1297, 40), (12, 1320, 43), (13, 146, 40), (13, 164, 48), (13, 212, 44), (13, 213, 40), (13, 228, 40),
    (13, 229, 44), (13, 234, 40), (13, 239, 40), (13, 249, 40), (13, 285, 40), (13, 1064, 40), (13, 1069, 40), (13, 1129, 44),
    (13, 1148, 44), (13, 1151, 40), (13, 1154, 40), (13, 1155, 48), (13, 1156, 44), (13, 1157, 40), (13, 1159, 52), (13, 1163, 40),
    (13, 1164, 40), (13, 1167, 48), (13, 1168, 44), (13, 1169, 40), (13, 1170, 44), (13, 1222, 40), (13, 1234, 40), (13, 1262, 40),
    (13, 1263, 44), (13, 1269, 58), (13, 1298, 62), (13, 1320, 43), (13, 1334, 56), (14, 10, 40), (14, 143, 44), (14, 146, 40),
    (14, 164, 48), (14, 212, 44), (14, 213, 40), (14, 228, 40), (14, 229, 44), (14, 234, 40), (14, 239, 40), (14, 249, 40),
    (14, 258, 40), (14, 1111, 40), (14, 1126, 40), (14, 1127, 40), (14, 1139, 44), (14, 1140, 40), (14, 1141, 44), (14, 1144, 48),
    (14, 1225, 40), (14, 1262, 40), (14, 1276, 40), (14, 1279, 40), (14, 1299, 52), (14, 1300, 40), (14, 1301, 62), (14, 1320, 43),
    (14, 1328, 40), (14, 1331, 56), (15, 146, 20), (15, 164, 20), (15, 212, 35), (15, 213, 20), (15, 228, 25), (15, 229, 25),
    (15, 235, 20), (15, 236, 20), (15, 239, 20), (15, 249, 20), (15, 1011, 20), (15, 1012, 35), (15, 1015, 20), (15, 1016, 20),
    (15, 1027, 20), (15, 1031, 20), (15, 1035, 25), (15, 1040, 25), (15, 1043, 25), (15, 1044, 35), (15, 1062, 35), (15, 1068, 20),
    (15, 1069, 25), (15, 1073, 20), (15, 1075, 35), (15, 1077, 25), (15, 1078, 20), (15, 1085, 20), (15, 1191, 30), (15, 1201, 25),
    (15, 1204, 20), (15, 1320, 20), (16, 146, 40), (16, 164, 48), (16, 212, 44), (16, 213, 40), (16, 228, 40), (16, 229, 44),
    (16, 235, 40), (16, 236, 40), (16, 239, 40), (16, 249, 40), (16, 1012, 58), (16, 1016, 40), (16, 1018, 44), (16, 1020, 48),
    (16, 1028, 40), (16, 1034, 44), (16, 1042, 48), (16, 1049, 40), (16, 1069, 40), (16, 1075, 40), (16, 1217, 40), (16, 1218, 40),
    (16, 1219, 40), (16, 1254, 40), (16, 1258, 44), (16, 1271, 66), (16, 1307, 66), (16, 1311, 48), (16, 1320, 43), (17, 146, 40),
    (17, 164, 48), (17, 211, 40), (17, 212, 44), (17, 213, 40), (17, 228, 40), (17, 229, 44), (17, 235, 40), (17, 236, 40),
    (17, 239, 40), (17, 249, 40), (17, 259, 40), (17, 1032, 40), (17, 1033, 60), (17, 1035, 40), (17, 1036, 44), (17, 1040, 44),
    (17, 1044, 48), (17, 1045, 44), (17, 1048, 44), (17, 1050, 40), (17, 1062, 52), (17, 1068, 40), (17, 1073, 52), (17, 1077, 44),
    (17, 1078, 44), (17, 1085, 48), (17, 1086, 44), (17, 1182, 58), (17, 1189, 58), (17, 1191, 40), (17, 1201, 40), (17, 1240, 40),
    (17, 1242, 40), (17, 1243, 40), (17, 1272, 44), (17, 1320, 43), (18, 3, 5), (18, 16, 5), (18, 56, 5), (18, 58, 15),
    (18, 77, 10), (18, 91, 5), (18, 141, 5), (18, 142, 5), (18, 194, 1), (18, 1320, 5), (18, 1322, 1), (19, 15, 20),
    (19, 21, 20), (19, 28, 24), (19, 58, 20), (19, 61, 24), (19, 77, 28), (19, 91, 20), (19, 102, 36), (19, 110, 20),
    (19, 112, 24), (19, 147, 20), (19, 153, 20), (19, 191, 36), (19, 217, 20), (19, 230, 32), (19, 232, 20), (19, 239, 20),
    (19, 1320, 20), (20, 10, 40), (20, 15, 40), (20, 18, 40), (20, 21, 40), (20, 28, 40), (20, 58, 40), (20, 61, 46),
    (20, 67, 43), (20, 102, 40), (20, 107, 58), (20, 110, 46), (20, 112, 43), (20, 123, 40), (20, 143, 43), (20, 147, 40),
    (20, 153, 40), (20, 191, 43), (20, 197, 40), (20, 217, 40), (20, 230, 52), (20, 232, 40), (20, 239, 40), (20, 288, 43),
    (20, 291, 52), (20, 316, 60), (20, 322, 64), (20, 1320, 43), (21, 15, 40), (21, 21, 40), (21, 58, 40), (21, 61, 46),
    (21, 98, 55), (21, 102, 40), (21, 123, 40), (21, 147, 40), (21, 191, 43), (21, 196, 43), (21, 217, 40), (21, 230, 52),
    (21, 239, 40), (21, 264, 55), (21, 265, 52), (21, 266, 58), (21, 267, 40), (21, 268, 46), (21, 269, 49), (21, 270, 43),
    (21, 304, 66), (21, 305, 74), (21, 306, 62), (21, 308, 70), (21, 1320, 43), (22, 15, 20), (22, 16, 20), (22, 21, 24),
    (22, 27, 20), (22, 56, 20), (22, 58, 20), (22, 61, 24), (22, 77, 28), (22, 91, 20), (22, 96, 24), (22, 99, 32),
    (22, 101, 36), (22, 102, 36), (22, 111, 28), (22, 113, 20), (22, 137, 32), (22, 169, 28), (22, 171, 36), (22, 173, 20),
    (22, 195, 20), (22, 198, 24), (22, 208, 20), (22, 209, 20), (22, 225, 28), (22, 230, 32), (22, 233, 20), (22, 239, 20),
    (22, 256, 24), (22, 312, 20), (22, 1320, 20), (23, 12, 43), (23, 15, 40), (23, 21, 40), (23, 27, 40), (23, 30, 40),
    (23, 51, 52), (23, 58, 40), (23, 60, 40), (23, 61, 46), (23, 96, 49), (23, 102, 40), (23, 111, 55), (23, 123, 40),
    (23, 137, 40), (23, 169, 43), (23, 171, 43), (23, 173, 55), (23, 195, 55), (23, 198, 46), (23, 209, 40), (23, 221, 40),
    (23, 225, 43), (23, 230, 52), (23, 233, 40), (23, 239, 40), (23, 263, 40), (23, 296, 46), (23, 312, 40), (23, 321, 66),
    (23, 1320, 43), (24, 15, 40), (24, 19, 40), (24, 21, 40), (24, 24, 46), (24, 58, 40), (24, 61, 46), (24, 99, 55),
    (24, 101, 40), (24, 102, 40), (24, 113, 40), (24, 123, 40), (24, 169, 43), (24, 171, 43), (24, 208, 40), (24, 225, 43),
    (24, 230, 52), (24, 233, 40), (24, 239, 40), (24, 303, 46), (24, 312, 40), (24, 323, 66), (24, 324, 72), (24, 1320, 43),
    (25, 118, 1), (25, 146, 7), (25, 163, 1), (25, 194, 1), (25, 214, 1), (25, 244, 7), (25, 249, 7), (25, 1011, 7),
    (25, 1012, 7), (25, 1015, 14), (25, 1027, 14), (25, 1040, 7), (25, 1068, 7), (25, 1164, 14), (25, 1177, 1), (25, 1184, 7),
    (25, 1206, 14), (25, 1216, 1), (25, 1320, 5), (25, 1322, 1), (26, 146, 20), (26, 164, 20), (26, 212, 35), (26, 213, 20),
    (26, 228, 25), (26, 229, 25), (26, 234, 20), (26, 239, 20), (26, 249, 20), (26, 285, 20), (26, 1069, 25), (26, 1078, 20),
    (26, 1126, 25), (26, 1127, 20), (26, 1145, 35), (26, 1164, 20), (26, 1172, 20), (26, 1175, 20), (26, 1181, 20), (26, 1182, 25),
    (26, 1184, 20), (26, 1223, 35), (26, 1226, 20), (26, 1227, 20), (26, 1264, 25), (26, 1274, 20), (26, 1320, 20), (27, 146, 40),
    (27, 164, 48), (27, 212, 44), (27, 213, 40), (27, 228, 40), (27, 229, 44), (27, 234, 40), (27, 239, 40), (27, 249, 40),
    (27, 285, 40), (27, 1047, 40), (27, 1056, 48), (27, 1069, 40), (27, 1071, 40), (27, 1072, 44), (27, 1164, 40), (27, 1174, 52),
    (27, 1182, 40), (27, 1183, 44), (27, 1223, 40), (27, 1231, 40), (27, 1235, 40), (27, 1236, 40), (27, 1237, 44), (27, 1238, 40),
    (27, 1265, 40), (27, 1275, 40), (27, 1286, 66), (27, 1288, 68), (27, 1290, 70), (27, 1293, 72), (27, 1295, 58), (27, 1297, 40),
    (27, 1320, 43), (28, 67, 40), (28, 143, 44), (28, 146, 40), (28, 164, 48), (28, 212, 44), (28, 213, 40), (28, 228, 40),
    (28, 229, 44), (28, 234, 40), (28, 239, 40), (28, 249, 40), (28, 258, 40), (28, 1126, 40), (28, 1127, 40), (28, 1139, 44),
    (28, 1140, 40), (28, 1141, 44), (28, 1145, 48), (28, 1226, 40), (28, 1227, 40), (28, 1262, 40), (28, 1277, 40), (28, 1280, 40),
    (28, 1299, 52), (28, 1300, 40), (28, 1301, 62), (28, 1320, 43), (28, 1329, 40), (28, 1332, 56), (29, 146, 20), (29, 164, 20),
    (29, 212, 35), (29, 213, 20), (29, 228, 25), (29, 229, 25), (29, 235, 20), (29, 236, 20), (29, 239, 20), (29, 249, 20),
    (29, 1011, 20), (29, 1012, 35), (29, 1013, 30), (29, 1015, 20), (29, 1016, 20), (29, 1027, 20), (29, 1031, 20), (29, 1033, 35),
    (29, 1035, 25), (29, 1040, 25), (29, 1043, 25), (29, 1044, 35), (29, 1068, 20), (29, 1069, 25), (29, 1073, 20), (29, 1078, 20),
    (29, 1087, 25), (29, 1201, 25), (29, 1204, 20), (29, 1206, 20), (29, 1257, 35), (29, 1320, 20), (30, 146, 40), (30, 164, 48),
    (30, 212, 44), (30, 213, 40), (30, 228, 40), (30, 229, 44), (30, 235, 40), (30, 236, 40), (30, 239, 40), (30, 249, 40),
    (30, 1012, 58), (30, 1013, 40), (30, 1016, 40), (30, 1020, 48), (30, 1028, 40), (30, 1033, 40), (30, 1035, 40), (30, 1040, 44),
    (30, 1044, 48), (30, 1050, 44), (30, 1068, 40), (30, 1069, 40), (30, 1073, 52), (30, 1078, 44), (30, 1087, 44), (30, 1206, 40),
    (30, 1217, 48), (30, 1243, 40), (30, 1255, 48), (30, 1257, 44), (30, 1259, 40), (30, 1273, 44), (30, 1303, 62), (30, 1304, 58),
    (30, 1320, 43), (31, 3, 5), (31, 16, 5), (31, 56, 5), (31, 70, 15), (31, 77, 10), (31, 91, 5), (31, 141, 5),
    (31, 142, 5), (31, 194, 1), (31, 294, 15), (31, 1320, 5), (31, 1322, 1), (32, 2, 24), (32, 28, 24), (32, 70, 20),
    (32, 77, 28), (32, 91, 20), (32, 105, 36), (32, 110, 20), (32, 112, 24), (32, 115, 32), (32, 129, 20), (32, 147, 20),
    (32, 153, 20), (32, 191, 36), (32, 217, 20), (32, 223, 24), (32, 232, 20), (32, 239, 20), (32, 1320, 20), (33, 2, 40),
    (33, 18, 40), (33, 22, 43), (33, 28, 40), (33, 33, 40), (33, 70, 40), (33, 103, 46), (33, 105, 40), (33, 110, 46),
    (33, 112, 43), (33, 115, 40), (33, 122, 40), (33, 129, 49), (33, 143, 43), (33, 147, 40), (33, 153, 40), (33, 191, 43),
    (33, 217, 40), (33, 223, 40), (33, 232, 40), (33, 239, 40), (33, 278, 49), (33, 279, 58), (33, 288, 43), (33, 289, 40),
    (33, 291, 52), (33, 316, 60), (33, 322, 64), (33, 1320, 43), (34, 2, 40), (34, 70, 40), (34, 84, 55), (34, 105, 40),
    (34, 115, 40), (34, 122, 40), (34, 129, 49), (34, 144, 40), (34, 147, 40), (34, 191, 43), (34, 223, 40), (34, 239, 40),
    (34, 271, 55), (34, 272, 46), (34, 273, 49), (34, 274, 40), (34, 275, 58), (34, 276, 52), (34, 277, 43), (34, 307, 70),
    (34, 309, 62), (34, 310, 74), (34, 311, 66), (34, 1320, 43), (35, 2, 24), (35, 16, 20), (35, 27, 20), (35, 56, 20),
    (35, 70, 20), (35, 77, 28), (35, 91, 20), (35, 96, 24), (35, 99, 32), (35, 101, 36), (35, 105, 36), (35, 111, 28),
    (35, 113, 20), (35, 115, 32), (35, 129, 20), (35, 169, 28), (35, 171, 36), (35, 173, 20), (35, 193, 24), (35, 195, 20),
    (35, 198, 24), (35, 208, 20), (35, 209, 20), (35, 223, 24), (35, 225, 28), (35, 233, 20), (35, 239, 20), (35, 256, 24),
    (35, 312, 20), (35, 1320, 20), (36, 2, 40), (36, 11, 49), (36, 27, 40), (36, 30, 40), (36, 70, 40), (36, 96, 49),
    (36, 105, 40), (36, 106, 43), (36, 111, 55), (36, 115, 40), (36, 122, 40), (36, 129, 49), (36, 169, 43), (36, 171, 43),
    (36, 173, 55), (36, 193, 40), (36, 195, 55), (36, 198, 46), (36, 209, 40), (36, 221, 40), (36, 223, 40), (36, 225, 43),
    (36, 233, 40), (36, 239, 40), (36, 263, 40), (36, 312, 40), (36, 321, 66), (36, 1320, 43), (37, 2, 40), (37, 19, 40),
    (37, 70, 40), (37, 99, 55), (37, 101, 40), (37, 105, 40), (37, 113, 40), (37, 115, 40), (37, 122, 40), (37, 129, 49),
    (37, 169, 43), (37, 171, 43), (37, 208, 40), (37, 223, 40), (37, 225, 43), (37, 233, 40), (37, 239, 40), (37, 303, 46),
    (37, 312, 40), (37, 314, 60), (37, 323, 66), (37, 324, 72), (37, 1320, 43), (38, 118, 1), (38, 146, 7), (38, 163, 1),
    (38, 194, 1), (38, 214, 1), (38, 244, 7), (38, 249, 7), (38, 1011, 7), (38, 1012, 7), (38, 1015, 14), (38, 1027, 14),
    (38, 1040, 7), (38, 1068, 7), (38, 1147, 14), (38, 1168, 7), (38, 1177, 1), (38, 1184, 7), (38, 1206, 14), (38, 1216, 1),
    (38, 1320, 5), (38, 1322, 1), (39, 146, 20), (39, 164, 20), (39, 212, 35), (39, 213, 20), (39, 228, 25), (39, 229, 25),
    (39, 234, 20), (39, 239, 20), (39, 249, 20), (39, 285, 20), (39, 1069, 25), (39, 1078, 20), (39, 1126, 25), (39, 1127, 20),
    (39, 1128, 20), (39, 1146, 35), (39, 1147, 20), (39, 1151, 30), (39, 1157, 25), (39, 1160, 35), (39, 1167, 25), (39, 1168, 20),
    (39, 1172, 20), (39, 1178, 20), (39, 1181, 20), (39, 1184, 20), (39, 1222, 35), (39, 1224, 25), (39, 1228, 20), (39, 1266, 25),
    (39, 1320, 20), (40, 146, 40), (40, 164, 48), (40, 212, 44), (40, 213, 40), (40, 228, 40), (40, 229, 44), (40, 234, 40),
    (40, 239, 40), (40, 249, 40), (40, 285, 40), (40, 1064, 40), (40, 1069, 40), (40, 1074, 40), (40, 1148, 44), (40, 1151, 40),
    (40, 1157, 40), (40, 1159, 52), (40, 1160, 40), (40, 1167, 48), (40, 1168, 44), (40, 1176, 48), (40, 1222, 40), (40, 1224, 40),
    (40, 1234, 40), (40, 1239, 40), (40, 1267, 40), (40, 1287, 66), (40, 1288, 68), (40, 1291, 70), (40, 1294, 72), (40, 1297, 40),
    (40, 1320, 43), (41, 33, 40), (41, 143, 44), (41, 146, 40), (41, 164, 48), (41, 212, 44), (41, 213, 40), (41, 228, 40),
    (41, 229, 44), (41, 234, 40), (41, 239, 40), (41, 249, 40), (41, 258, 40), (41, 1126, 40), (41, 1127, 40), (41, 1128, 40),
    (41, 1139, 44), (41, 1140, 40), (41, 1141, 44), (41, 1146, 48), (41, 1228, 40), (41, 1262, 40), (41, 1278, 40), (41, 1281, 40),
    (41, 1299, 52), (41, 1300, 40), (41, 1301, 62), (41, 1320, 43), (41, 1330, 40), (41, 1333, 56), (42, 146, 20), (42, 164, 20),
    (42, 212, 35), (42, 213, 20), (42, 228, 25), (42, 229, 25), (42, 235, 20), (42, 236, 20), (42, 239, 20), (42, 249, 20),
    (42, 1011, 20), (42, 1012, 35), (42, 1013, 30), (42, 1015, 20), (42, 1016, 20), (42, 1027, 20), (42, 1031, 20), (42, 1035, 25),
    (42, 1040, 25), (42, 1059, 25), (42, 1068, 20), (42, 1069, 25), (42, 1073, 20), (42, 1077, 25), (42, 1078, 20), (42, 1189, 35),
    (42, 1201, 25), (42, 1204, 20), (42, 1206, 20), (42, 1268, 30), (42, 1320, 20), (43, 146, 40), (43, 164, 48), (43, 212, 44),
    (43, 213, 40), (43, 228, 40), (43, 229, 44), (43, 235, 40), (43, 236, 40), (43, 239, 40), (43, 249, 40), (43, 1012, 58),
    (43, 1013, 40), (43, 1018, 44), (43, 1035, 40), (43, 1040, 44), (43, 1059, 44), (43, 1068, 40), (43, 1073, 52), (43, 1077, 44),
    (43, 1078, 44), (43, 1189, 40), (43, 1201, 40), (43, 1206, 40), (43, 1217, 48), (43, 1219, 48), (43, 1240, 40), (43, 1242, 40),
    (43, 1268, 44), (43, 1303, 62), (43, 1320, 43), (44, 3, 5), (44, 29, 5), (44, 134, 1), (44, 141, 5), (44, 142, 5),
    (44, 194, 1), (44, 226, 5), (44, 295, 15), (44, 1320, 5), (44, 1322, 1), (45, 34, 20), (45, 94, 24), (45, 100, 20),
    (45, 121, 28), (45, 139, 36), (45, 148, 24), (45, 176, 32), (45, 211, 20), (45, 212, 24), (45, 216, 20), (45, 227, 20),
    (45, 231, 20), (45, 239, 20), (45, 245, 20), (45, 255, 20), (45, 256, 24), (45, 257, 20), (45, 287, 36), (45, 293, 20),
    (45, 312, 20), (45, 1320, 20), (46, 34, 46), (46, 36, 40), (46, 94, 55), (46, 121, 40), (46, 139, 43), (46, 148, 40),
    (46, 176, 46), (46, 190, 40), (46, 211, 43), (46, 212, 40), (46, 216, 40), (46, 227, 40), (46, 231, 40), (46, 239, 40),
    (46, 257, 40), (46, 260, 40), (46, 287, 49), (46, 293, 40), (46, 312, 40), (46, 315, 60), (46, 320, 66), (46, 1320, 43),
    (47, 29, 20), (47, 50, 24), (47, 54, 24), (47, 76, 28), (47, 83, 20), (47, 95, 20), (47, 120, 20), (47, 168, 36),
    (47, 210, 20), (47, 233, 20), (47, 239, 20), (47, 284, 36), (47, 319, 20), (47, 1320, 20), (48, 17, 43), (48, 35, 49),
    (48, 50, 40), (48, 54, 40), (48, 81, 55), (48, 95, 40), (48, 109, 46), (48, 168, 46), (48, 210, 40), (48, 222, 43),
    (48, 233, 40), (48, 239, 40), (48, 280, 40), (48, 281, 40), (48, 282, 40), (48, 284, 40), (48, 292, 68), (48, 298, 62),
    (48, 319, 40), (48, 1320, 43), (49, 118, 1), (49, 134, 1), (49, 146, 7), (49, 163, 1), (49, 194, 1), (49, 214, 1),
    (49, 250, 7), (49, 251, 7), (49, 252, 7), (49, 253, 14), (49, 1001, 1), (49, 1007, 14), (49, 1010, 7), (49, 1090, 7),
    (49, 1092, 14), (49, 1095, 7), (49, 1097, 7), (49, 1100, 7), (49, 1320, 5), (49, 1322, 1), (50, 100, 20), (50, 146, 20),
    (50, 164, 20), (50, 212, 35), (50, 213, 20), (50, 228, 25), (50, 229, 25), (50, 239, 20), (50, 250, 20), (50, 251, 20),
    (50, 252, 20), (50, 253, 20), (50, 1001, 25), (50, 1002, 30), (50, 1003, 30), (50, 1005, 35), (50, 1006, 20), (50, 1007, 25),
    (50, 1009, 20), (50, 1010, 25), (50, 1090, 20), (50, 1092, 20), (50, 1095, 20), (50, 1096, 30), (50, 1097, 20), (50, 1099, 35),
    (50, 1101, 25), (50, 1102, 25), (50, 1105, 20), (50, 1107, 20), (50, 1208, 25), (50, 1209, 20), (50, 1229, 20), (50, 1320, 20),
    (51, 146, 40), (51, 164, 48), (51, 211, 40), (51, 212, 44), (51, 213, 40), (51, 228, 40), (51, 229, 44), (51, 239, 40),
    (51, 250, 40), (51, 251, 40), (51, 252, 40), (51, 253, 40), (51, 260, 40), (51, 1001, 40), (51, 1003, 40), (51, 1004, 40),
    (51, 1005, 44), (51, 1008, 40), (51, 1092, 40), (51, 1096, 40), (51, 1097, 40), (51, 1099, 40), (51, 1104, 40), (51, 1105, 40),
    (51, 1108, 48), (51, 1208, 40), (51, 1209, 40), (51, 1210, 44), (51, 1213, 44), (51, 1245, 40), (51, 1246, 48), (51, 1247, 40),
    (51, 1248, 48), (51, 1249, 44), (51, 1250, 40), (51, 1256, 44), (51, 1260, 40), (51, 1261, 44), (51, 1282, 58), (51, 1283, 44),
    (51, 1305, 66), (51, 1306, 64), (51, 1320, 43), (52, 146, 40), (52, 164, 48), (52, 211, 40), (52, 212, 44), (52, 213, 40),
    (52, 228, 40), (52, 229, 44), (52, 239, 40), (52, 250, 40), (52, 251, 40), (52, 252, 40), (52, 253, 40), (52, 260, 40),
    (52, 1001, 40), (52, 1002, 44), (52, 1006, 40), (52, 1007, 44), (52, 1009, 40), (52, 1092, 40), (52, 1095, 40), (52, 1097, 40),
    (52, 1102, 44), (52, 1105, 40), (52, 1229, 40), (52, 1244, 40), (52, 1245, 40), (52, 1251, 48), (52, 1252, 40), (52, 1253, 44),
    (52, 1284, 62), (52, 1308, 48), (52, 1309, 48), (52, 1310, 44), (52, 1320, 43), (53, 42, 10), (53, 141, 5), (53, 142, 5),
    (53, 150, 10), (53, 172, 5), (53, 194, 1), (53, 254, 10), (53, 1320, 5), (53, 1321, 1), (53, 1322, 1), (54, 34, 20),
    (54, 100, 20), (54, 148, 24), (54, 150, 24), (54, 205, 20), (54, 211, 20), (54, 212, 24), (54, 216, 20), (54, 227, 20),
    (54, 231, 20), (54, 239, 20), (54, 245, 20), (54, 254, 20), (54, 302, 28), (54, 1320, 20), (55, 34, 46), (55, 36, 40),
    (55, 60, 40), (55, 148, 40), (55, 150, 46), (55, 205, 40), (55, 211, 43), (55, 212, 40), (55, 216, 40), (55, 227, 40),
    (55, 231, 40), (55, 239, 40), (55, 254, 43), (55, 260, 40), (55, 302, 43), (55, 320, 66), (55, 1320, 43), (56, 25, 28),
    (56, 34, 20), (56, 100, 20), (56, 148, 24), (56, 150, 24), (56, 172, 20), (56, 205, 20), (56, 211, 20), (56, 212, 24),
    (56, 216, 20), (56, 227, 20), (56, 231, 20), (56, 239, 20), (56, 245, 20), (56, 248, 20), (56, 1320, 20), (57, 13, 49),
    (57, 25, 43), (57, 34, 46), (57, 36, 40), (57, 148, 40), (57, 150, 46), (57, 172, 43), (57, 205, 40), (57, 211, 43),
    (57, 212, 40), (57, 216, 40), (57, 227, 40), (57, 231, 40), (57, 239, 40), (57, 248, 40), (57, 260, 40), (57, 299, 58),
    (57, 301, 58), (57, 320, 66), (57, 1320, 43), (88, 328, 76), (88, 329, 76), (88, 330, 77), (88, 340, 77), (88, 345, 78),
    (88, 359, 77), (88, 360, 78), (89, 328, 76), (89, 329, 76), (89, 330, 77), (89, 339, 78), (89, 347, 78), (89, 359, 77),
    (89, 360, 78), (89, 361, 77), (90, 328, 76), (90, 329, 76), (90, 335, 76), (90, 341, 78), (90, 350, 78), (90, 353, 77),
    (90, 368, 77), (91, 328, 76), (91, 329, 76), (91, 335, 76), (91, 342, 78), (91, 350, 78), (91, 353, 77), (91, 368, 77),
    (92, 328, 76), (92, 330, 77), (92, 334, 78), (92, 343, 76), (92, 354, 77), (93, 328, 76), (93, 330, 77), (93, 334, 78),
    (93, 344, 76), (93, 356, 78), (93, 357, 78), (93, 358, 77), (94, 328, 76), (94, 331, 77), (94, 337, 78), (94, 1338, 78),
    (94, 1339, 77), (95, 328, 76), (95, 329, 76), (95, 331, 77), (95, 337, 78), (95, 1336, 77), (95, 1337, 78), (95, 1343, 76),
    (95, 1344, 77), (95, 1345, 78), (96, 328, 76), (96, 331, 77), (96, 338, 78), (96, 1346, 77), (96, 1349, 78), (96, 1350, 76),
    (96, 1351, 77), (97, 328, 76), (97, 329, 76), (97, 331, 77), (97, 336, 78), (97, 1335, 76), (97, 1353, 77), (97, 1360, 77),
    (97, 1361, 78), (98, 328, 76), (98, 329, 76), (98, 331, 77), (98, 336, 78), (98, 1352, 76), (98, 1356, 78), (98, 1358, 77),
    (98, 1359, 77), (99, 328, 76), (99, 329, 76), (99, 335, 76), (99, 341, 78), (99, 351, 78), (99, 352, 77), (99, 368, 77),
    (100, 328, 76), (100, 329, 76), (100, 349, 77), (100, 363, 77), (100, 364, 78), (101, 328, 76), (101, 330, 77), (101, 334, 78),
    (101, 344, 76), (101, 355, 78), (101, 356, 78), (101, 358, 77), (102, 328, 76), (102, 330, 77), (102, 334, 78), (102, 343, 76),
    (102, 354, 77), (102, 369, 78), (103, 328, 76), (103, 331, 77), (103, 337, 78), (103, 1338, 78), (103, 1340, 77), (103, 1342, 76),
    (104, 328, 76), (104, 331, 77), (104, 338, 78), (104, 1347, 77), (104, 1349, 78), (104, 1350, 76), (105, 328, 76), (105, 329, 76),
    (105, 331, 77), (105, 336, 78), (105, 1353, 77), (105, 1354, 76), (105, 1355, 78), (105, 1359, 77), (106, 328, 76), (106, 329, 76),
    (106, 335, 76), (106, 342, 78), (106, 351, 78), (106, 352, 77), (106, 368, 77), (107, 328, 76), (107, 329, 76), (107, 365, 78),
    (107, 366, 77), (107, 367, 77), (108, 328, 76), (108, 330, 77), (108, 334, 78), (108, 344, 76), (108, 355, 78), (108, 357, 78),
    (108, 358, 77), (109, 328, 76), (109, 330, 77), (109, 334, 78), (109, 343, 76), (109, 354, 77), (109, 369, 78), (110, 328, 76),
    (110, 329, 76), (110, 331, 77), (110, 337, 78), (110, 1338, 78), (110, 1341, 77), (110, 1343, 76), (111, 328, 76), (111, 329, 76),
    (111, 331, 77), (111, 338, 78), (111, 1348, 77), (111, 1349, 78), (111, 1351, 77), (112, 328, 76), (112, 329, 76), (112, 331, 77),
    (112, 336, 78), (112, 1354, 76), (112, 1357, 78), (112, 1358, 77), (113, 328, 76), (113, 329, 76), (113, 330, 77), (113, 335, 76),
    (113, 339, 78), (113, 347, 78), (113, 362, 77), (114, 328, 76), (114, 329, 76), (114, 330, 77), (114, 335, 76), (114, 340, 77),
    (114, 346, 78), (115, 328, 76), (115, 329, 76), (115, 331, 77), (115, 337, 78), (115, 1364, 77), (115, 1365, 77), (115, 1366, 78),
    (115, 1367, 76), (116, 328, 76), (116, 329, 76), (116, 331, 77), (116, 336, 78), (116, 1362, 77), (116, 1363, 78), (117, 328, 76),
    (117, 329, 76), (117, 330, 77), (117, 339, 78), (117, 340, 77), (117, 347, 78), (117, 348, 76), (117, 362, 77), (118, 328, 76),
    (118, 329, 76), (118, 330, 77), (118, 339, 78), (118, 340, 77), (118, 347, 78), (118, 362, 77),
];

#[inline]
fn to_exact_u16(value: Option<f64>) -> Option<u16> {
    let v = value?;
    if !v.is_finite() || v < 0.0 || v > u16::MAX as f64 || v.fract() != 0.0 {
        return None;
    }
    Some(v as u16)
}

#[inline]
fn to_exact_u32(value: f64) -> Option<u32> {
    if !value.is_finite() || value < 0.0 || value > u32::MAX as f64 || value.fract() != 0.0 {
        return None;
    }
    Some(value as u32)
}

#[inline]
pub fn is_supported_class(class_id: Option<f64>) -> bool {
    to_exact_u16(class_id).is_some_and(|cid| SUPPORTED_CLASS_IDS.binary_search(&cid).is_ok())
}

pub fn base_class_id(class_id: Option<f64>) -> Option<f64> {
    let Some(cid) = to_exact_u16(class_id) else {
        return class_id;
    };
    if let Ok(idx) = THIRD_CLASS_PARENTS.binary_search_by_key(&cid, |&(id, _)| id) {
        Some(THIRD_CLASS_PARENTS[idx].1 as f64)
    } else {
        class_id
    }
}

#[inline]
fn class_parent(class_id: u16) -> Option<u16> {
    CLASS_PARENTS
        .binary_search_by_key(&class_id, |&(id, _)| id)
        .ok()
        .map(|idx| CLASS_PARENTS[idx].1)
}

pub fn skill_learning_level(class_id: u16, skill_id: u32) -> Option<u8> {
    if SUPPORTED_CLASS_IDS.binary_search(&class_id).is_err() {
        return None;
    }
    let mut best: Option<u8> = None;
    let mut current = Some(class_id);
    for _ in 0..8 {
        let Some(cid) = current else {
            break;
        };
        if let Ok(idx) = SKILL_TREE_RAW.binary_search_by_key(&(cid, skill_id), |&(c, s, _)| (c, s))
        {
            let p_level = SKILL_TREE_RAW[idx].2;
            best = Some(best.map_or(p_level, |prev| prev.min(p_level)));
        }
        current = class_parent(cid);
    }
    best
}

pub fn has_learned_skill(class_id: Option<f64>, skill_id: f64, level: f64) -> bool {
    let Some(cid) = to_exact_u16(class_id) else {
        return false;
    };
    let Some(sid) = to_exact_u32(skill_id) else {
        return false;
    };
    skill_learning_level(cid, sid).is_some_and(|req| (req as f64) <= level)
}

pub fn mode_for(
    context_mode: Option<&str>,
    opt_party: Option<bool>,
    has_party_id: bool,
    party_companion: Option<bool>,
    hot_bg_alone: Option<bool>,
    pvp: Option<bool>,
) -> &'static str {
    if let Some(m) = context_mode {
        match m {
            "solo_pve" => return "solo_pve",
            "party_pve" => return "party_pve",
            "solo_pvp" => return "solo_pvp",
            "party_pvp" => return "party_pvp",
            _ => {}
        }
    }
    let mut party = opt_party == Some(true)
        || matches!(context_mode, Some("party" | "duo"))
        || has_party_id
        || party_companion == Some(true);
    if !party {
        if let Some(alone) = hot_bg_alone {
            party = !alone;
        }
    }
    match (party, pvp == Some(true)) {
        (true, true) => "party_pvp",
        (true, false) => "party_pve",
        (false, true) => "solo_pvp",
        (false, false) => "solo_pve",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassProfileComputeOut {
    pub supported: bool,
    pub mana_reserve: f64,
    pub purpose: String,
}

pub fn profile_compute(
    class_id: Option<f64>,
    role: &str,
    mode: &str,
    is_summoner: bool,
    has_recharge: bool,
) -> ClassProfileComputeOut {
    let supported = is_supported_class(class_id);
    let base = base_class_id(class_id);
    let party = mode.starts_with("party");
    let pvp = mode.ends_with("pvp");
    let mana_reserve = mana_reserve(role, party, pvp);
    let is_music = matches!(base, Some(b) if b == 21.0 || b == 34.0);
    let purpose = if is_music {
        "party_music"
    } else if is_summoner {
        "servitor"
    } else if role == "healer" {
        if has_recharge {
            "heal_and_recharge"
        } else {
            "heal"
        }
    } else if role == "buffer" {
        "buff_and_sustain"
    } else {
        role
    };
    ClassProfileComputeOut {
        supported,
        mana_reserve,
        purpose: purpose.to_string(),
    }
}

/// BotClassPolicy.profileFor without constructing strings in the attack loop.
pub fn mana_reserve(role: &str, party: bool, pvp: bool) -> f64 {
    let support = role == "healer" || role == "buffer";
    if support {
        if party {
            if pvp {
                0.30
            } else {
                0.45
            }
        } else {
            0.25
        }
    } else if role == "mage" || pvp {
        0.0
    } else if role == "tank" && party {
        0.20
    } else {
        0.10
    }
}

pub fn reserve_ratio(role: Option<&str>) -> f64 {
    match role {
        Some("healer" | "buffer") => 0.45,
        Some("mage") => 0.18,
        _ => 0.10,
    }
}

pub fn offensive_mp_reserve(
    supported: bool,
    mana_reserve: f64,
    role: Option<&str>,
    pvp: bool,
) -> f64 {
    if role == Some("mage") {
        return 0.0;
    }
    if supported {
        mana_reserve
    } else if pvp {
        0.0
    } else {
        reserve_ratio(role)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OffensivePrefOut {
    pub score: f64,
    pub reasons: Vec<String>,
}

pub fn offensive_preference(
    mode: &str,
    purpose: &str,
    is_drain: bool,
    missing_hp: f64,
    has_living_servitor: bool,
    consumed_mp: f64,
) -> OffensivePrefOut {
    let mut reasons = vec![
        format!("class_mode:{mode}"),
        format!("class_purpose:{purpose}"),
    ];
    let mut score = 0.0;
    if is_drain {
        if missing_hp > 0.0 {
            score += 18.0;
            reasons.push("drain_recovers_hp".to_string());
        } else {
            score -= 12.0;
            reasons.push("drain_no_missing_hp".to_string());
        }
    }
    if purpose == "servitor" && has_living_servitor {
        let mp = if consumed_mp.is_nan() {
            0.0
        } else {
            consumed_mp
        };
        score -= js_min(20.0, js_max(0.0, mp));
        reasons.push("reserve_for_servitor".to_string());
    }
    OffensivePrefOut { score, reasons }
}

pub fn buff_useful(
    class_id: Option<f64>,
    role: &str,
    effect: Option<&str>,
    weapon_kind: Option<&str>,
) -> Option<bool> {
    let base = base_class_id(class_id);
    let base_u16 = to_exact_u16(base);
    let melee_support = matches!(base_u16, Some(21 | 34 | 49 | 50 | 51 | 52));
    let caster_role = matches!(role, "mage" | "healer" | "buffer");
    let physical = !caster_role || melee_support;
    match effect {
        Some("vampiric_rage") => {
            Some(physical && role != "archer" && weapon_kind != Some("Weapon.Bow"))
        }
        Some(
            "might"
            | "holy_weapon"
            | "focus"
            | "haste"
            | "guidance"
            | "death_whisper"
            | "power_of_paagrio"
            | "eye_of_paagrio"
            | "chant_of_fury"
            | "chant_of_rage",
        ) => Some(physical),
        Some(
            "empower"
            | "acumen"
            | "concentration"
            | "wild_magic"
            | "blessed_soul"
            | "soul_of_paagrio"
            | "wisdom_of_paagrio",
        ) => Some(caster_role && !matches!(base_u16, Some(21 | 34))),
        _ => None,
    }
}

// ============================================================================
// 5. GearMarks
// ============================================================================

pub const MAX_GEAR_MARKS: usize = 8;
pub const MAX_GEAR_QUOTES: usize = 8;
pub const GEAR_MARK_LIFETIME: &[&str] = &["goal_affordable:focus", "gear_changed", "grade_changed"];
pub const GEAR_QUOTE_LIFETIME: &[&str] = &["offer_posted"];

const SELLER_REFUSALS: &[&str] = &[
    "Item is not available.",
    "Item is out of stock.",
    "Store listing changed.",
    "Store price changed.",
    "This store is not selling items.",
    "afk_trade_line_unavailable",
    "afk_trade_price_changed",
    "afk_trade_pricing_changed",
    "afk_trade_shop_changed",
    "afk_trade_shop_unavailable",
    "afk_trade_stock_changed",
    "low_tier_offer_missing",
    "no_affordable_offer",
    "npc_offer_unavailable",
    "offer_changed",
    "private_store_changed",
    "private_store_stock_changed",
    "private_store_unavailable",
    "trade_meeting_purchase_price_changed",
    "trade_meeting_quote_changed",
    "trade_meeting_stock_changed",
];

const FUNDING_REFUSALS: &[&str] = &[
    "Not enough Adena.",
    "economy_funding_changed",
    "insufficient_adena",
    "not_enough_adena",
    "npc_line_not_funded",
    "trade_meeting_funding",
];

const BUY_REFUSALS: &[&str] = &[
    "economy_session_changed",
    "trade_meeting_authority_changed",
    "trade_meeting_backpressure",
    "trade_meeting_cancelled",
    "trade_meeting_party_busy",
    "trade_meeting_player_at_point",
    "trade_meeting_point_changed",
    "trade_meeting_preparation_busy",
    "trade_meeting_preparation_changed",
    "trade_meeting_required",
];

#[inline]
pub fn gear_seller_refused(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| SELLER_REFUSALS.binary_search(&r).is_ok())
}

#[inline]
pub fn gear_quote_refused(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| {
        r == "funding_short"
            || SELLER_REFUSALS.binary_search(&r).is_ok()
            || FUNDING_REFUSALS.binary_search(&r).is_ok()
    })
}

pub fn gear_buy_refusal(code: Option<&str>, writer_refused: bool) -> &'static str {
    if let Some(c) = code {
        if FUNDING_REFUSALS.binary_search(&c).is_ok() {
            return "funding";
        }
        if SELLER_REFUSALS.binary_search(&c).is_ok() {
            return "seller";
        }
        if BUY_REFUSALS.binary_search(&c).is_ok() {
            return "refused";
        }
    }
    if writer_refused {
        "refused"
    } else {
        "failed"
    }
}

#[inline]
pub fn gear_key_of(value: Option<f64>) -> Option<f64> {
    value.filter(|&v| v > 0.0)
}

#[inline]
pub fn gear_errand_key(
    item_id: Option<f64>,
    product_id: Option<f64>,
    recipe_id: Option<f64>,
) -> Option<f64> {
    gear_key_of(item_id)
        .or_else(|| gear_key_of(product_id))
        .or_else(|| gear_key_of(recipe_id))
}

#[derive(Debug, Clone, PartialEq)]
pub struct GearQuote {
    pub town: String,
    pub price: f64,
}

#[inline]
pub fn gear_quote_of(town: Option<&str>, price: Option<f64>) -> Option<GearQuote> {
    let t = town.filter(|s| !s.is_empty())?;
    let p = price.filter(|&v| v > 0.0)?;
    Some(GearQuote {
        town: t.to_string(),
        price: p,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct GearMark {
    pub key: f64,
    pub town: Option<String>,
    pub price: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GearWithMarkOut {
    pub gear_marks: Vec<GearMark>,
    pub quote: Option<bool>,
    pub dropped_events: Vec<&'static str>,
}

pub fn gear_with_mark(
    existing: &[GearMark],
    key: Option<f64>,
    quote: Option<&GearQuote>,
) -> Option<GearWithMarkOut> {
    let mut current_marks: Vec<GearMark> = existing.to_vec();
    let mut current_key = gear_key_of(key)?;
    let mut current_quote = quote.cloned();
    let mut dropped_events: Vec<&'static str> = Vec::new();

    for _ in 0..2 {
        let mark = match current_quote.as_ref() {
            Some(q) => GearMark {
                key: current_key,
                town: Some(q.town.clone()),
                price: Some(q.price),
            },
            None => GearMark {
                key: current_key,
                town: None,
                price: None,
            },
        };
        let mut marks: Vec<GearMark> = current_marks
            .into_iter()
            .filter(|row| row.key != current_key || row.town != mark.town || row.price != mark.price)
            .collect();
        marks.push(mark);

        let is_quote = current_quote.is_some();
        let kind_count = marks
            .iter()
            .filter(|row| row.town.is_some() == is_quote)
            .count();

        if is_quote && kind_count <= MAX_GEAR_QUOTES {
            return Some(GearWithMarkOut {
                gear_marks: marks,
                quote: Some(true),
                dropped_events,
            });
        }
        if !is_quote && kind_count <= MAX_GEAR_MARKS {
            return Some(GearWithMarkOut {
                gear_marks: marks,
                quote: None,
                dropped_events,
            });
        }

        dropped_events.push(if is_quote { "quote_mark" } else { "gear_mark" });

        if !is_quote {
            if let Some(first_item_idx) = marks.iter().position(|row| row.town.is_none()) {
                marks.remove(first_item_idx);
            }
            return Some(GearWithMarkOut {
                gear_marks: marks,
                quote: None,
                dropped_events,
            });
        }

        let Some(first_quote) = marks.iter().find(|row| row.town.is_some()) else {
            return Some(GearWithMarkOut {
                gear_marks: marks,
                quote: Some(true),
                dropped_events,
            });
        };
        let item_key = first_quote.key;
        current_marks = marks
            .into_iter()
            .filter(|row| row.key != item_key || row.town.is_none())
            .collect();
        current_key = item_key;
        current_quote = None;
    }
    None
}

pub fn gear_marked(marks: &[GearMark], key: Option<f64>) -> bool {
    let Some(id) = gear_key_of(key) else {
        return false;
    };
    marks
        .iter()
        .any(|mark| mark.key == id && mark.town.is_none())
}

pub fn gear_refused(
    marks: &[GearMark],
    offer_self_id: f64,
    offer_town: Option<&str>,
    offer_price: f64,
) -> bool {
    if marks.is_empty() {
        return false;
    }
    marks.iter().any(|mark| {
        mark.town.is_some()
            && mark.key == offer_self_id
            && mark.town.as_deref() == offer_town
            && mark.price == Some(offer_price)
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct GearForgetOut {
    pub gear_marks: Option<Vec<GearMark>>,
    pub forgot: Option<u32>,
    pub quote: Option<bool>,
}

pub fn gear_forget(marks: &[GearMark]) -> GearForgetOut {
    if marks.is_empty() {
        GearForgetOut {
            gear_marks: None,
            forgot: None,
            quote: None,
        }
    } else {
        GearForgetOut {
            gear_marks: Some(Vec::new()),
            forgot: Some(marks.len().min(u32::MAX as usize) as u32),
            quote: None,
        }
    }
}

pub fn gear_forget_quotes(marks: &[GearMark]) -> GearForgetOut {
    let items: Vec<GearMark> = marks
        .iter()
        .filter(|mark| mark.town.is_none())
        .cloned()
        .collect();
    if items.len() < marks.len() {
        let forgot = (marks.len() - items.len()).min(u32::MAX as usize) as u32;
        GearForgetOut {
            gear_marks: Some(items),
            forgot: Some(forgot),
            quote: Some(true),
        }
    } else {
        GearForgetOut {
            gear_marks: None,
            forgot: None,
            quote: None,
        }
    }
}

pub fn gear_keys(marks: &[GearMark]) -> Vec<f64> {
    marks
        .iter()
        .filter(|mark| mark.town.is_none())
        .map(|mark| mark.key)
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct GearQuoteMarkOut {
    pub key: f64,
    pub town: String,
    pub price: f64,
}

pub fn gear_quotes(marks: &[GearMark]) -> Vec<GearQuoteMarkOut> {
    marks
        .iter()
        .filter_map(|mark| {
            let town = mark.town.as_ref()?;
            Some(GearQuoteMarkOut {
                key: mark.key,
                town: town.clone(),
                price: mark.price.unwrap_or(f64::NAN),
            })
        })
        .collect()
}

// ============================================================================
// Unit tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_occ_state_key_and_occupied_spot() {
        assert_eq!(occ_state_key(Some("72"), Some("Bob"), None), "72");
        assert_eq!(occ_state_key(None, Some("Bob"), Some("3")), "Bob");
        assert_eq!(occ_state_key(Some(""), None, Some("3")), "3");
        assert_eq!(occ_state_key(None, None, None), "");

        assert_eq!(
            occ_occupied_spot_id(Some("traveling"), Some("A"), Some("B")),
            Some("A".to_string())
        );
        assert_eq!(
            occ_occupied_spot_id(Some("traveling"), None, Some("B")),
            None
        );
        assert_eq!(
            occ_occupied_spot_id(Some("merchant"), None, Some("B")),
            None
        );
        assert_eq!(
            occ_occupied_spot_id(Some("shopping"), None, Some("B")),
            None
        );
        assert_eq!(
            occ_occupied_spot_id(Some("crafting"), None, Some("B")),
            None
        );
        assert_eq!(
            occ_occupied_spot_id(Some("hunting"), None, Some("B")),
            Some("B".to_string())
        );
        assert_eq!(occ_occupied_spot_id(Some("hunting"), None, Some("")), None);
    }

    #[test]
    fn test_occupancy_index_lifecycle_and_revisions() {
        let mut idx = BotSpotOccupancyIndex::new();
        assert_eq!(idx.spot_version(Some("A")), 0.0);
        assert_eq!(idx.hunters_on(Some("A"), None), 1);

        idx.update_state("1".to_string(), Some("hunting"), None, Some("A"));
        idx.update_state("2".to_string(), Some("hunting"), None, Some("A"));
        idx.update_state("3".to_string(), Some("traveling"), Some("A"), Some("B"));
        idx.update_state("4".to_string(), Some("shopping"), None, Some("A"));

        assert_eq!(idx.physical_count(Some("A"), None, None, false), 3);
        assert_eq!(idx.physical_count(Some("A"), None, None, true), 2);
        assert_eq!(idx.physical_size(Some("A"), None), 3);
        assert_eq!(idx.physical_size(Some("A"), Some("1")), 2);
        assert_eq!(idx.hunters_on(Some("A"), Some("1")), 3);
        assert_eq!(idx.hunters_on(Some("A"), Some("99")), 4);
        assert_eq!(idx.owners_size(), 4);
        assert_eq!(idx.physical_spots_size(), 1);

        let rev_a = idx.spot_version(Some("A"));
        assert!(rev_a > 0.0);
        // Updating vitals on same spot does not bump revision.
        idx.update_state("1".to_string(), Some("hunting"), None, Some("A"));
        assert_eq!(idx.spot_version(Some("A")), rev_a);

        // Moving 1 to town bumps revision.
        idx.update_state("1".to_string(), Some("merchant"), None, Some("A"));
        assert!(idx.spot_version(Some("A")) > rev_a);
        assert_eq!(idx.physical_count(Some("A"), None, None, false), 2);

        // Removing 3 bumps revision monotonically.
        let before_rm = idx.spot_version(Some("A"));
        assert_eq!(idx.remove_place("3", true), Some(Some("A".to_string())));
        assert!(idx.spot_version(Some("A")) > before_rm);
        assert_eq!(idx.remove_place("3", true), None);

        idx.clear();
        assert_eq!(idx.owners_size(), 0);
        assert_eq!(idx.physical_spots_size(), 0);
        assert!(idx.spot_version(Some("A")) > before_rm + 1.0);
    }

    #[test]
    fn test_spot_index_lookup_floors_npcs_and_weights() {
        let rows = vec![
            SpotIndexRowIn {
                id: "7_18".to_string(),
                raid_boss: false,
                floor: Some(SpotPiece {
                    cell: Some("7_18".to_string()),
                    low: None,
                    high: Some(-2000.0),
                }),
                joins: vec![SpotJoinIn {
                    id: Some("13_10".to_string()),
                    piece: SpotPiece {
                        cell: Some("13_10".to_string()),
                        low: None,
                        high: None,
                    },
                }],
                npc_self_ids: vec![1.0, 1.0, 2.5, 0.0, -3.0, f64::NAN],
            },
            SpotIndexRowIn {
                id: "7_18_up".to_string(),
                raid_boss: false,
                floor: Some(SpotPiece {
                    cell: Some("7_18".to_string()),
                    low: Some(-2000.0),
                    high: None,
                }),
                joins: vec![],
                npc_self_ids: vec![1.0],
            },
            SpotIndexRowIn {
                id: "raid:10305".to_string(),
                raid_boss: true,
                floor: None,
                joins: vec![],
                npc_self_ids: vec![1.0],
            },
        ];

        let idx = BotSpotIndex::build(&rows);
        assert_eq!(idx.spot_by_id("7_18"), Some(0));
        assert_eq!(idx.spot_by_id("13_10"), Some(0));
        assert_eq!(idx.spot_by_id("raid:10305"), Some(2));
        assert_eq!(idx.spot_by_id("missing"), None);

        // Multi-floor cell resolution
        assert_eq!(idx.spot_at("7_18", Some(-3000.0)), Some(0));
        assert_eq!(idx.spot_at("7_18", Some(-2000.0)), Some(1));
        assert_eq!(idx.spot_at("7_18", None), Some(0));
        assert_eq!(idx.spot_at("7_18", Some(f64::NAN)), Some(0));
        assert_eq!(idx.spot_at("13_10", Some(100.0)), Some(0));

        // Raid boss excluded from cells, included in spots_for_npc
        assert_eq!(idx.spot_at("raid:10305", None), None);
        assert_eq!(idx.spots_for_npc(1.0), vec![0, 1, 2]);
        assert!(idx.spots_for_npc(2.5).is_empty());

        // Weights: -0.0 == +0.0, negatives/NaN ignored, fractional summed
        let weights =
            BotSpotNpcWeights::build(&[(0.0, 2.5), (-0.0, 1.5), (1.0, -5.0), (1.0, f64::NAN), (f64::NAN, 9.0)]);
        assert_eq!(weights.query(0.0), (4.0, 13.0));
        assert_eq!(weights.query(-0.0), (4.0, 13.0));
        assert_eq!(weights.query(1.0), (0.0, 13.0));
        assert_eq!(weights.query(f64::NAN), (0.0, 13.0));
        let (total, entries) = weights.entries();
        assert_eq!(total, 13.0);
        assert_eq!(entries, vec![(0.0, 4.0), (1.0, 0.0)]);
    }

    #[test]
    fn test_spot_piece_none_cell_never_matches_or_indexes() {
        let missing_floor = SpotPiece {
            cell: None,
            low: Some(-1000.0),
            high: Some(0.0),
        };
        let pieces = pieces_of("7_18", Some(&missing_floor), &[]);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].cell, None);
        assert!(!covers("7_18", Some(&missing_floor), &[], "\0__none__", Some(-500.0)));
        assert!(!covers("7_18", Some(&missing_floor), &[], "", Some(-500.0)));
        assert!(!covers("7_18", Some(&missing_floor), &[], "7_18", Some(-500.0)));

        let idx = BotSpotIndex::build(&[SpotIndexRowIn {
            id: "7_18".to_string(),
            raid_boss: false,
            floor: Some(missing_floor),
            joins: vec![],
            npc_self_ids: vec![],
        }]);
        assert_eq!(idx.spot_at("\0__none__", Some(-500.0)), None);
        assert_eq!(idx.spot_at("", Some(-500.0)), None);
        assert_eq!(idx.spot_at("7_18", Some(-500.0)), None);
    }

    #[test]
    fn test_hunting_ground_policy_gates_and_word_boundaries() {
        assert!(!ground_name_facts("catacombs_extra").dangerous);
        assert!(!ground_name_facts("my_catacomb").dangerous);
        assert!(ground_name_facts("Catacomb of the Branded").dangerous);
        assert!(ground_name_facts("Necropolis of Pilgrims").deep_party);
        assert_eq!(ground_name_facts("Cruma Tower").configured_grade, Some(2));
        assert_eq!(
            ground_name_facts("Tower of Insolence").configured_grade,
            Some(3)
        );
        assert_eq!(
            ground_name_facts("Antharas' Lair").configured_grade,
            Some(4)
        );
        assert_eq!(
            ground_name_facts("Lair of Antharas").configured_grade,
            Some(4)
        );

        let kit = |rank: &str| {
            vec![
                GroundEquipItem {
                    kind: "Weapon.Sword".to_string(),
                    rank: rank.to_string(),
                    slot: 7.0,
                },
                GroundEquipItem {
                    kind: "Armor.Wear".to_string(),
                    rank: rank.to_string(),
                    slot: 6.0,
                },
                GroundEquipItem {
                    kind: "Armor.Wear".to_string(),
                    rank: rank.to_string(),
                    slot: 9.0,
                },
                GroundEquipItem {
                    kind: "Armor.Chain".to_string(),
                    rank: rank.to_string(),
                    slot: 10.0,
                },
                GroundEquipItem {
                    kind: "Armor.Chain".to_string(),
                    rank: rank.to_string(),
                    slot: 11.0,
                },
            ]
        };

        assert!(has_exceptional_solo_readiness(
            Some(40.0),
            None,
            Some(50.0),
            Some(40.0),
            &["party_required".to_string()],
            "Cruma Tower",
            &kit("c"),
        ));
        assert!(!has_exceptional_solo_readiness(
            Some(40.0),
            None,
            Some(50.0),
            Some(39.0),
            &["party_required".to_string()],
            "Cruma Tower",
            &kit("c"),
        ));
        assert!(!has_exceptional_solo_readiness(
            Some(40.0),
            None,
            Some(50.0),
            Some(40.0),
            &["party_required".to_string()],
            "Cruma Tower",
            &kit("d"),
        ));
        // Fallback: level >= maxLevel + 6, own grade > ground grade
        assert!(has_exceptional_solo_readiness(
            Some(40.0),
            None,
            Some(46.0),
            Some(52.0),
            &["party_required".to_string()],
            "Dark room",
            &kit("B"),
        ));
        assert!(!has_exceptional_solo_readiness(
            Some(40.0),
            None,
            Some(46.0),
            Some(52.0),
            &["party_required".to_string()],
            "Dark room",
            &kit("c"),
        ));
        assert!(!has_exceptional_solo_readiness(
            Some(40.0),
            None,
            Some(46.0),
            Some(51.0),
            &["party_required".to_string()],
            "Dark room",
            &kit("a"),
        ));
        assert!(has_exceptional_solo_readiness_with_facts(
            Some(40.0),
            None,
            Some(50.0),
            Some(40.0),
            false,
            Some(2),
            &kit("c"),
        ));
        assert!(!has_exceptional_solo_readiness_with_facts(
            Some(40.0),
            None,
            Some(46.0),
            Some(52.0),
            true,
            None,
            &kit("a"),
        ));
    }

    #[test]
    fn test_class_policy_skills_modes_and_buffs() {
        assert!(is_supported_class(Some(0.0)));
        assert!(is_supported_class(Some(118.0)));
        assert!(!is_supported_class(Some(58.0)));
        assert!(!is_supported_class(None));

        assert!(has_learned_skill(Some(16.0), 1028.0, 40.0));
        assert!(!has_learned_skill(Some(43.0), 1028.0, 74.0));
        assert!(!has_learned_skill(Some(112.0), 1028.0, 78.0));
        assert!(has_learned_skill(Some(105.0), 1028.0, 78.0));
        assert!(!has_learned_skill(Some(21.0), 269.0, 48.0));
        assert!(has_learned_skill(Some(21.0), 269.0, 49.0));
        assert!(!has_learned_skill(Some(104.0), 1351.0, 78.0));
        assert!(has_learned_skill(Some(96.0), 1351.0, 78.0));
        assert!(!has_learned_skill(Some(16.0), 1028.0, f64::NAN));

        assert_eq!(
            mode_for(None, None, false, None, Some(true), Some(false)),
            "solo_pve"
        );
        assert_eq!(
            mode_for(None, None, false, None, Some(false), Some(true)),
            "party_pvp"
        );

        assert_eq!(buff_useful(Some(21.0), "buffer", Some("haste"), None), Some(true));
        assert_eq!(buff_useful(Some(21.0), "buffer", Some("empower"), None), Some(false));
        assert_eq!(
            buff_useful(Some(9.0), "archer", Some("vampiric_rage"), None),
            Some(false)
        );
        assert_eq!(
            buff_useful(Some(48.0), "dps", Some("vampiric_rage"), Some("Weapon.Bow")),
            Some(false)
        );
        assert_eq!(
            buff_useful(Some(48.0), "dps", Some("vampiric_rage"), Some("Weapon.Fist")),
            Some(true)
        );
        assert_eq!(buff_useful(Some(43.0), "healer", Some("unknown"), None), None);
    }

    #[test]
    fn test_gear_marks_eviction_and_refusals() {
        assert!(gear_seller_refused(Some("no_affordable_offer")));
        assert!(!gear_seller_refused(Some("funding_short")));
        assert!(gear_quote_refused(Some("funding_short")));
        assert!(gear_quote_refused(Some("trade_meeting_funding")));
        assert_eq!(
            gear_buy_refusal(Some("trade_meeting_funding"), false),
            "funding"
        );
        assert_eq!(
            gear_buy_refusal(Some("Store price changed."), false),
            "seller"
        );
        assert_eq!(
            gear_buy_refusal(Some("trade_meeting_cancelled"), false),
            "refused"
        );
        assert_eq!(
            gear_buy_refusal(Some("trade_meeting_preparation_changed"), false),
            "refused"
        );
        assert_eq!(gear_buy_refusal(Some("boom"), true), "refused");
        assert_eq!(gear_buy_refusal(Some("boom"), false), "failed");

        // 9 quote marks on different items promote oldest quote's item to item mark
        let mut marks = Vec::new();
        for key in 101..=109 {
            let out = gear_with_mark(
                &marks,
                Some(key as f64),
                Some(&GearQuote {
                    town: "Giran".to_string(),
                    price: 1000.0,
                }),
            )
            .unwrap();
            if key <= 108 {
                assert!(out.dropped_events.is_empty());
            } else {
                assert_eq!(out.dropped_events, vec!["quote_mark"]);
            }
            marks = out.gear_marks;
        }
        assert_eq!(gear_keys(&marks), vec![101.0]);
        assert_eq!(
            gear_quotes(&marks)
                .into_iter()
                .map(|q| q.key)
                .collect::<Vec<_>>(),
            vec![102.0, 103.0, 104.0, 105.0, 106.0, 107.0, 108.0, 109.0]
        );

        // 9 quotes for same item replace all its quotes with an item mark
        let mut one_item = Vec::new();
        for price in 1001..=1009 {
            let out = gear_with_mark(
                &one_item,
                Some(500.0),
                Some(&GearQuote {
                    town: "Giran".to_string(),
                    price: price as f64,
                }),
            )
            .unwrap();
            one_item = out.gear_marks;
        }
        assert!(gear_marked(&one_item, Some(500.0)));
        assert!(gear_quotes(&one_item).is_empty());

        let fg = gear_forget_quotes(&marks);
        assert_eq!(fg.forgot, Some(8));
        assert_eq!(fg.quote, Some(true));
        assert_eq!(gear_keys(&fg.gear_marks.unwrap()), vec![101.0]);
    }

    #[test]
    fn occupancy_preserves_insertion_order() {
        let mut idx = BotSpotOccupancyIndex::new();
        for id in ["101", "102", "103", "104", "105"] {
            idx.update_state(id.to_string(), Some("hunting"), None, Some("room"));
        }
        assert_eq!(
            idx.member_keys(Some("room")),
            vec!["101", "102", "103", "104", "105"]
        );
        idx.remove_place("102", true);
        idx.update_state("106".to_string(), Some("hunting"), None, Some("room"));
        idx.update_state("102".to_string(), Some("hunting"), None, Some("room"));
        assert_eq!(
            idx.member_keys(Some("room")),
            vec!["101", "103", "104", "105", "106", "102"]
        );
        idx.update_state("201".to_string(), Some("hunting"), None, Some("away"));
        assert_eq!(idx.spot_ids(), vec!["room", "away"]);
        idx.remove_place("201", true);
        assert_eq!(idx.spot_ids(), vec!["room"]);
    }
}
