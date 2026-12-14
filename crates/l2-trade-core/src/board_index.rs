//! AFK trade board offer index (SELL & BUY sides, per-item & per-town sorted lists,
//! FNV-1a content fingerprints, item revision counters, and buy-interest tracking).

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::board_rules::{BUY, SELL};
use crate::buy_interest::{BuyInterestIndex, BuyInterestLine, DemandSnapshot};
use crate::fnv1a::{fnv1a32, push_json_num, push_json_str};

const MAX_SAFE_INT: u64 = 9_007_199_254_740_991;

#[derive(Clone, Debug)]
pub struct BoardLineInput {
    pub line_id: i64,
    pub self_id: i32,
    pub enchant: i32,
    pub count: i64,
    pub price: f64,
    pub pricing_json: Option<String>,
    pub fills: i64,
    pub group: Option<String>,
}

#[derive(Clone, Debug)]
pub struct BoardRecordInput {
    pub id: i64,
    pub kind: String,
    pub store_type: i32,
    pub owner_id: i64,
    pub town: Option<String>,
    pub bot_owned: bool,
    pub revision: Option<i64>,
    pub custody_policy: i32,
    pub lines: Vec<BoardLineInput>,
}

#[derive(Clone, Debug)]
pub struct BoardLine {
    pub record_id: i64,
    pub revision: Option<i64>,
    pub custody_policy: i32,
    pub line_id: i64,
    pub kind: String,
    pub store_type: i32,
    pub owner_id: i64,
    pub town: Option<String>,
    pub bot_owned: bool,
    pub self_id: i32,
    pub enchant: i32,
    pub count: i64,
    pub price: f64,
    pub pricing_json: Option<String>,
    pub fills: i64,
    pub group: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fingerprint {
    pub xor: u32,
    pub sum: u32,
    pub count: i64,
}

impl Fingerprint {
    fn apply(&mut self, hash: u32, step: i64) {
        self.xor ^= hash;
        if step >= 0 {
            self.sum = self.sum.wrapping_add((step as u32).wrapping_mul(hash));
        } else {
            self.sum = self.sum.wrapping_sub(((-step) as u32).wrapping_mul(hash));
        }
        self.count += step;
    }

    pub fn format_token(&self) -> String {
        format!("{}.{}.{}", self.xor, self.sum, self.count)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemChangeCounter {
    pub generation: u64,
    pub changes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum TownKey {
    All,
    Unplaced,
    Named(String),
}

#[derive(Default)]
struct ItemLists {
    all: Vec<BoardLine>,
    towns: HashMap<Option<String>, Vec<BoardLine>>,
}

pub fn compare_lines(left: &BoardLine, right: &BoardLine) -> Ordering {
    let price_cmp = if left.store_type == BUY {
        right.price.total_cmp(&left.price)
    } else {
        left.price.total_cmp(&right.price)
    };
    if price_cmp != Ordering::Equal {
        return price_cmp;
    }
    (left.bot_owned as u8)
        .cmp(&(right.bot_owned as u8))
        .then_with(|| left.record_id.cmp(&right.record_id))
        .then_with(|| left.line_id.cmp(&right.line_id))
}

fn position(list: &[BoardLine], line: &BoardLine) -> usize {
    let mut low = 0_usize;
    let mut high = list.len();
    while low < high {
        let mid = (low + high) >> 1;
        if compare_lines(&list[mid], line) == Ordering::Less {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

fn insert_line(list: &mut Vec<BoardLine>, line: BoardLine) {
    let idx = position(list, &line);
    list.insert(idx, line);
}

fn remove_line(list: &mut Vec<BoardLine>, line: &BoardLine) {
    let idx = position(list, line);
    if idx < list.len()
        && list[idx].record_id == line.record_id
        && list[idx].line_id == line.line_id
    {
        list.remove(idx);
    }
}

fn item_position(list: &[i32], id: i32) -> usize {
    let mut low = 0_usize;
    let mut high = list.len();
    while low < high {
        let mid = (low + high) >> 1;
        if list[mid] < id {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

pub fn merged_position(left: &[BoardLine], right: &[BoardLine], n: usize) -> (usize, usize) {
    let target = n.min(left.len() + right.len());
    let mut low = target.saturating_sub(right.len());
    let mut high = target.min(left.len());
    while low <= high {
        let a = (low + high) >> 1;
        let b = target - a;
        if a > 0 && b < right.len() && compare_lines(&left[a - 1], &right[b]) == Ordering::Greater {
            high = a - 1;
        } else if b > 0 && a < left.len() && compare_lines(&right[b - 1], &left[a]) == Ordering::Greater
        {
            low = a + 1;
        } else {
            return (a, b);
        }
    }
    (left.len(), right.len())
}

fn line_fingerprint_hash(line: &BoardLine) -> u32 {
    let mut s = String::with_capacity(160);
    s.push('[');
    push_json_num(&mut s, line.record_id as f64);
    s.push(',');
    push_json_num(&mut s, line.revision.unwrap_or(0) as f64);
    s.push(',');
    push_json_num(&mut s, line.custody_policy as f64);
    s.push(',');
    push_json_num(&mut s, line.line_id as f64);
    s.push(',');
    push_json_str(&mut s, &line.kind);
    s.push(',');
    push_json_num(&mut s, line.store_type as f64);
    s.push(',');
    push_json_num(&mut s, line.owner_id as f64);
    s.push(',');
    match &line.town {
        Some(t) => push_json_str(&mut s, t),
        None => s.push_str("null"),
    }
    s.push(',');
    s.push_str(if line.bot_owned { "true" } else { "false" });
    s.push(',');
    push_json_num(&mut s, line.self_id as f64);
    s.push(',');
    push_json_num(&mut s, line.enchant as f64);
    s.push(',');
    push_json_num(&mut s, line.count as f64);
    s.push(',');
    push_json_num(&mut s, line.price);
    s.push(',');
    match &line.pricing_json {
        Some(p) => s.push_str(p),
        None => s.push_str("null"),
    }
    s.push(',');
    push_json_num(&mut s, line.fills as f64);
    s.push(']');
    fnv1a32(&s)
}

#[derive(Clone, Debug)]
pub struct PageItem {
    pub line: BoardLine,
    pub self_id: i32,
    pub n: usize,
}

pub struct BoardIndex {
    serial: u64,
    epoch: u64,
    has_group_fn: bool,
    item_changes: HashMap<i32, ItemChangeCounter>,
    item_fingerprints: HashMap<i32, Fingerprint>,
    item_id_fingerprints: HashMap<i32, Fingerprint>,
    group_fingerprints: HashMap<String, Fingerprint>,
    sides: HashMap<i32, HashMap<i32, ItemLists>>,
    backed_buys: HashMap<i32, Vec<BoardLine>>,
    buy_interest: BuyInterestIndex,
    town_items: HashMap<i32, HashMap<TownKey, Vec<i32>>>,
    records: HashMap<i64, Vec<BoardLine>>,
    owners: HashMap<i64, HashSet<i64>>,
    group_lines: HashMap<String, i64>,
    counter_owners: HashMap<String, HashMap<i64, i64>>,
}

impl BoardIndex {
    pub fn new(serial: u64, has_group_fn: bool) -> Self {
        let mut sides = HashMap::new();
        sides.insert(SELL, HashMap::new());
        sides.insert(BUY, HashMap::new());
        let mut town_items = HashMap::new();
        town_items.insert(SELL, HashMap::new());
        town_items.insert(BUY, HashMap::new());
        Self {
            serial,
            epoch: 0,
            has_group_fn,
            item_changes: HashMap::new(),
            item_fingerprints: HashMap::new(),
            item_id_fingerprints: HashMap::new(),
            group_fingerprints: HashMap::new(),
            sides,
            backed_buys: HashMap::new(),
            buy_interest: BuyInterestIndex::new(),
            town_items,
            records: HashMap::new(),
            owners: HashMap::new(),
            group_lines: HashMap::new(),
            counter_owners: HashMap::new(),
        }
    }

    pub fn clear(&mut self, next_serial: Option<u64>) {
        if let Some(s) = next_serial {
            self.serial = s;
            self.epoch = 0;
        } else {
            self.epoch += 1;
        }
        self.item_changes.clear();
        self.item_fingerprints.clear();
        self.item_id_fingerprints.clear();
        self.group_fingerprints.clear();
        for items in self.sides.values_mut() {
            items.clear();
        }
        self.backed_buys.clear();
        self.buy_interest.clear();
        for towns in self.town_items.values_mut() {
            towns.clear();
        }
        self.records.clear();
        self.owners.clear();
        self.group_lines.clear();
        self.counter_owners.clear();
    }

    pub fn item_revision(&self, self_id: i32) -> String {
        let counter = self.item_changes.get(&self_id).copied().unwrap_or_default();
        if counter.generation == 0 {
            format!("{}.{}.{}", self.serial, self.epoch, counter.changes)
        } else {
            format!(
                "{}.{}.{}.{}",
                self.serial, self.epoch, counter.generation, counter.changes
            )
        }
    }

    pub fn item_revision_parts(&self, self_id: i32) -> [u64; 4] {
        let counter = self.item_changes.get(&self_id).copied().unwrap_or_default();
        [self.serial, self.epoch, counter.generation, counter.changes]
    }

    pub fn item_fingerprint(&self, self_id: i32) -> String {
        self.item_fingerprints
            .get(&self_id)
            .copied()
            .unwrap_or_default()
            .format_token()
    }

    pub fn item_ids_fingerprint(&self, store_type: i32) -> String {
        self.item_id_fingerprints
            .get(&store_type)
            .copied()
            .unwrap_or_default()
            .format_token()
    }

    pub fn group_fingerprint(&self, scope: &str) -> String {
        self.group_fingerprints
            .get(scope)
            .copied()
            .unwrap_or_default()
            .format_token()
    }

    fn change_item_fingerprint(&mut self, self_id: i32, hash: u32, step: i64) {
        let fp = self.item_fingerprints.entry(self_id).or_default();
        fp.apply(hash, step);
        if fp.count == 0 {
            self.item_fingerprints.remove(&self_id);
        }
    }

    fn change_item_id_fingerprint(&mut self, store_type: i32, hash: u32, step: i64) {
        let fp = self.item_id_fingerprints.entry(store_type).or_default();
        fp.apply(hash, step);
        if fp.count == 0 {
            self.item_id_fingerprints.remove(&store_type);
        }
    }

    fn change_group_fingerprint(&mut self, group: &str, hash: u32, step: i64) {
        if let Some(fp) = self.group_fingerprints.get_mut(group) {
            fp.apply(hash, step);
            if fp.count == 0 {
                self.group_fingerprints.remove(group);
            }
            return;
        }
        let mut fp = Fingerprint::default();
        fp.apply(hash, step);
        if fp.count != 0 {
            self.group_fingerprints.insert(group.to_string(), fp);
        }
    }

    fn fingerprint_line(&mut self, line: &BoardLine, step: i64) {
        let hash = line_fingerprint_hash(line);
        self.change_item_fingerprint(line.self_id, hash, step);
        if self.has_group_fn {
            if let Some(group) = &line.group {
                self.change_group_fingerprint(group, hash, step);
            }
        }
    }

    fn item_changed(&mut self, self_id: i32, increments: u64) -> Result<(), &'static str> {
        let counter = self.item_changes.entry(self_id).or_default();
        if counter.changes > MAX_SAFE_INT.saturating_sub(increments) {
            if counter.generation == MAX_SAFE_INT {
                return Err("board_revision_exhausted");
            }
            counter.generation += 1;
            counter.changes = increments;
        } else {
            counter.changes += increments;
        }
        Ok(())
    }

    fn change_items(
        &mut self,
        previous: &[BoardLine],
        next: &[BoardLineInput],
    ) -> Result<(), &'static str> {
        let mut increments: HashMap<i32, u64> = HashMap::new();
        for line in previous {
            if line.count > 0 {
                *increments.entry(line.self_id).or_insert(0) += 1;
            }
        }
        for line in next {
            if line.count > 0 {
                *increments.entry(line.self_id).or_insert(0) += 1;
            }
        }
        for (&id, &count) in &increments {
            if let Some(counter) = self.item_changes.get(&id) {
                if counter.generation == MAX_SAFE_INT
                    && counter.changes > MAX_SAFE_INT.saturating_sub(count)
                {
                    return Err("board_revision_exhausted");
                }
            }
        }
        for (id, count) in increments {
            self.item_changed(id, count)?;
        }
        Ok(())
    }

    fn town_item(&mut self, store_type: i32, town: TownKey, self_id: i32, present: bool) {
        let Some(towns) = self.town_items.get_mut(&store_type) else {
            return;
        };
        if !towns.contains_key(&town) {
            if !present {
                return;
            }
            towns.insert(town.clone(), Vec::new());
        }
        let ids = towns.get_mut(&town).expect("inserted above");
        let at = item_position(ids, self_id);
        let matches = at < ids.len() && ids[at] == self_id;
        let is_all = town == TownKey::All;
        let empty = if present && !matches {
            ids.insert(at, self_id);
            false
        } else if !present && matches {
            ids.remove(at);
            ids.is_empty()
        } else {
            ids.is_empty()
        };
        if empty {
            towns.remove(&town);
        }
        if is_all && ((present && !matches) || (!present && matches)) {
            let hash = fnv1a32(&self_id.to_string());
            self.change_item_id_fingerprint(store_type, hash, if present { 1 } else { -1 });
        }
    }

    fn count_group(&mut self, line: &BoardLine, step: i64) {
        if !self.has_group_fn || line.store_type != SELL {
            return;
        }
        if let Some(group) = &line.group {
            let next = self.group_lines.get(group).copied().unwrap_or(0) + step;
            self.group_lines.insert(group.clone(), next);
        }
    }

    fn count_priced_owner(&mut self, line: &BoardLine, step: i64) {
        if !self.has_group_fn || !line.bot_owned || line.pricing_json.is_none() {
            return;
        }
        let Some(counter) = &line.group else {
            return;
        };
        if !self.counter_owners.contains_key(counter) && step < 0 {
            return;
        }
        let owners = self.counter_owners.entry(counter.clone()).or_default();
        let next = owners.get(&line.owner_id).copied().unwrap_or(0) + step;
        if next > 0 {
            owners.insert(line.owner_id, next);
        } else {
            owners.remove(&line.owner_id);
        }
        if owners.is_empty() {
            self.counter_owners.remove(counter);
        }
    }

    pub fn put(
        &mut self,
        record: BoardRecordInput,
    ) -> Result<(Vec<BoardLine>, Vec<BoardLine>), &'static str> {
        let id = record.id;
        let previous = self.records.get(&id).cloned().unwrap_or_default();
        let store_type = record.store_type;
        let valid_side = self.sides.contains_key(&store_type);
        let next_inputs = if valid_side { &record.lines[..] } else { &[] };
        self.change_items(&previous, next_inputs)?;
        self.remove(id, true)?;
        if !valid_side {
            return Ok((previous, Vec::new()));
        }

        let mut indexed = Vec::new();
        for source in record.lines {
            if source.count <= 0 {
                continue;
            }
            let line = BoardLine {
                record_id: id,
                revision: record.revision,
                custody_policy: record.custody_policy,
                line_id: source.line_id,
                kind: record.kind.clone(),
                store_type,
                owner_id: record.owner_id,
                town: record.town.clone(),
                bot_owned: record.bot_owned,
                self_id: source.self_id,
                enchant: source.enchant,
                count: source.count,
                price: source.price,
                pricing_json: source.pricing_json,
                fills: source.fills,
                group: source.group,
            };

            let mut need_all_item = false;
            let mut need_town_item = false;
            {
                let items = self.sides.get_mut(&store_type).expect("valid side");
                if let std::collections::hash_map::Entry::Vacant(e) = items.entry(line.self_id) {
                    e.insert(ItemLists::default());
                    need_all_item = true;
                }
                let item = items.get_mut(&line.self_id).expect("inserted above");
                if let std::collections::hash_map::Entry::Vacant(e) = item.towns.entry(line.town.clone()) {
                    e.insert(Vec::new());
                    need_town_item = true;
                }
                insert_line(&mut item.all, line.clone());
                let town_vec = item.towns.get_mut(&line.town).expect("inserted above");
                insert_line(town_vec, line.clone());
            }
            if need_all_item {
                self.town_item(store_type, TownKey::All, line.self_id, true);
            }
            if need_town_item {
                let tk = match &line.town {
                    Some(t) => TownKey::Named(t.clone()),
                    None => TownKey::Unplaced,
                };
                self.town_item(store_type, tk, line.self_id, true);
            }
            if store_type == BUY && line.custody_policy != 1 {
                let backed = self.backed_buys.entry(line.self_id).or_default();
                insert_line(backed, line.clone());
            }
            if let Some(town_str) = &line.town {
                self.buy_interest.change(
                    &BuyInterestLine {
                        record_id: line.record_id,
                        line_id: line.line_id,
                        revision: line.revision,
                        owner_id: line.owner_id,
                        self_id: line.self_id,
                        enchant: line.enchant,
                        town: town_str.clone(),
                        store_type: line.store_type,
                        count: line.count,
                        price: line.price,
                        custody_policy: line.custody_policy,
                    },
                    1,
                );
            }
            self.fingerprint_line(&line, 1);
            self.count_group(&line, 1);
            self.count_priced_owner(&line, 1);
            indexed.push(line);
        }

        if indexed.is_empty() {
            return Ok((previous, indexed));
        }
        self.records.insert(id, indexed.clone());
        self.owners.entry(record.owner_id).or_default().insert(id);
        Ok((previous, indexed))
    }

    pub fn remove(
        &mut self,
        record_id: i64,
        replacing: bool,
    ) -> Result<Option<Vec<BoardLine>>, &'static str> {
        let Some(indexed) = self.records.remove(&record_id) else {
            return Ok(None);
        };
        if !replacing {
            self.change_items(&indexed, &[])?;
        }
        if let Some(first) = indexed.first() {
            if let Some(owned) = self.owners.get_mut(&first.owner_id) {
                owned.remove(&record_id);
                if owned.is_empty() {
                    self.owners.remove(&first.owner_id);
                }
            }
        }
        for line in &indexed {
            if let Some(town_str) = &line.town {
                self.buy_interest.change(
                    &BuyInterestLine {
                        record_id: line.record_id,
                        line_id: line.line_id,
                        revision: line.revision,
                        owner_id: line.owner_id,
                        self_id: line.self_id,
                        enchant: line.enchant,
                        town: town_str.clone(),
                        store_type: line.store_type,
                        count: line.count,
                        price: line.price,
                        custody_policy: line.custody_policy,
                    },
                    -1,
                );
            }
            if line.store_type == BUY && line.custody_policy != 1 {
                if let Some(backed) = self.backed_buys.get_mut(&line.self_id) {
                    remove_line(backed, line);
                    if backed.is_empty() {
                        self.backed_buys.remove(&line.self_id);
                    }
                }
            }
            self.fingerprint_line(line, -1);
            self.count_group(line, -1);
            self.count_priced_owner(line, -1);

            let mut drop_town = false;
            let mut drop_item = false;
            if let Some(items) = self.sides.get_mut(&line.store_type) {
                if let Some(item) = items.get_mut(&line.self_id) {
                    remove_line(&mut item.all, line);
                    if let Some(town_vec) = item.towns.get_mut(&line.town) {
                        remove_line(town_vec, line);
                        if town_vec.is_empty() {
                            item.towns.remove(&line.town);
                            drop_town = true;
                        }
                    }
                    if item.all.is_empty() {
                        items.remove(&line.self_id);
                        drop_item = true;
                    }
                }
            }
            if drop_town {
                let tk = match &line.town {
                    Some(t) => TownKey::Named(t.clone()),
                    None => TownKey::Unplaced,
                };
                self.town_item(line.store_type, tk, line.self_id, false);
            }
            if drop_item {
                self.town_item(line.store_type, TownKey::All, line.self_id, false);
            }
        }
        Ok(Some(indexed))
    }

    pub fn list(&self, self_id: i32, store_type: i32, town: Option<&str>) -> Vec<BoardLine> {
        let Some(item) = self.sides.get(&store_type).and_then(|m| m.get(&self_id)) else {
            return Vec::new();
        };
        let Some(town_name) = town.filter(|t| !t.is_empty()) else {
            return item.all.clone();
        };
        let key = Some(town_name.to_string());
        let own = item.towns.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        let unplaced = item.towns.get(&None).map(Vec::as_slice).unwrap_or(&[]);
        if unplaced.is_empty() {
            return own.to_vec();
        }
        if own.is_empty() {
            return unplaced.to_vec();
        }
        let mut merged = Vec::with_capacity(own.len() + unplaced.len());
        let (mut a, mut b) = (0_usize, 0_usize);
        while a < own.len() || b < unplaced.len() {
            if b >= unplaced.len()
                || (a < own.len() && compare_lines(&own[a], &unplaced[b]) != Ordering::Greater)
            {
                merged.push(own[a].clone());
                a += 1;
            } else {
                merged.push(unplaced[b].clone());
                b += 1;
            }
        }
        merged
    }

    pub fn town_lines(&self, self_id: i32, store_type: i32, town: Option<&str>) -> Vec<BoardLine> {
        let Some(item) = self.sides.get(&store_type).and_then(|m| m.get(&self_id)) else {
            return Vec::new();
        };
        let key = town.filter(|t| !t.is_empty()).map(str::to_string);
        item.towns.get(&key).cloned().unwrap_or_default()
    }

    pub fn line_lists<'a>(
        &'a self,
        self_id: i32,
        store_type: i32,
        town: Option<&str>,
    ) -> (&'a [BoardLine], &'a [BoardLine]) {
        let Some(item) = self.sides.get(&store_type).and_then(|m| m.get(&self_id)) else {
            return (&[], &[]);
        };
        let Some(town_name) = town.filter(|t| !t.is_empty()) else {
            return (&item.all, &[]);
        };
        let key = Some(town_name.to_string());
        let own = item.towns.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        let unplaced = item.towns.get(&None).map(Vec::as_slice).unwrap_or(&[]);
        (own, unplaced)
    }

    pub fn item_ids(
        &self,
        store_type: i32,
        town: Option<&str>,
        start: i32,
        reverse: bool,
    ) -> Vec<i32> {
        let Some(towns) = self.town_items.get(&store_type) else {
            return Vec::new();
        };
        let primary_key = match town.filter(|t| !t.is_empty()) {
            Some(t) => TownKey::Named(t.to_string()),
            None => TownKey::All,
        };
        let left = towns.get(&primary_key).map(Vec::as_slice).unwrap_or(&[]);
        let right = if town.is_some_and(|t| !t.is_empty()) {
            towns.get(&TownKey::Unplaced).map(Vec::as_slice).unwrap_or(&[])
        } else {
            &[]
        };

        let mut a = item_position(left, start) as isize;
        let mut b = item_position(right, start) as isize;
        let step: isize = if reverse { -1 } else { 1 };
        if reverse {
            if a as usize >= left.len() || left[a as usize] != start {
                a -= 1;
            }
            if b as usize >= right.len() || right[b as usize] != start {
                b -= 1;
            }
        }
        let valid = |list: &[i32], idx: isize| idx >= 0 && (idx as usize) < list.len();
        let mut out = Vec::new();
        while valid(left, a) || valid(right, b) {
            let id = if !valid(left, a) {
                right[b as usize]
            } else if !valid(right, b) {
                left[a as usize]
            } else if reverse {
                left[a as usize].max(right[b as usize])
            } else {
                left[a as usize].min(right[b as usize])
            };
            if valid(left, a) && left[a as usize] == id {
                a += step;
            }
            if valid(right, b) && right[b as usize] == id {
                b += step;
            }
            out.push(id);
        }
        out
    }

    pub fn page_slice(
        &self,
        store_type: i32,
        town: Option<&str>,
        self_id: i32,
        cursor_self_id: i32,
        cursor_n: usize,
        limit: usize,
    ) -> Vec<PageItem> {
        let start_id = if cursor_self_id != 0 {
            cursor_self_id
        } else {
            self_id
        }
        .max(0);
        let ids = if self_id > 0 {
            vec![self_id]
        } else {
            self.item_ids(store_type, town, start_id, false)
        };
        let mut out = Vec::new();
        for id in ids {
            if id < start_id {
                continue;
            }
            let (left, right) = self.line_lists(id, store_type, town);
            let mut n = if id == start_id { cursor_n } else { 0 };
            let (mut a, mut b) = merged_position(left, right, n);
            while a < left.len() || b < right.len() {
                let line = if b >= right.len()
                    || (a < left.len() && compare_lines(&left[a], &right[b]) != Ordering::Greater)
                {
                    let l = left[a].clone();
                    a += 1;
                    l
                } else {
                    let l = right[b].clone();
                    b += 1;
                    l
                };
                out.push(PageItem {
                    line,
                    self_id: id,
                    n,
                });
                n += 1;
                if limit > 0 && out.len() >= limit {
                    return out;
                }
            }
        }
        out
    }

    pub fn previous_cursor(
        &self,
        store_type: i32,
        town: Option<&str>,
        self_id: i32,
        cursor_self_id: i32,
        cursor_n: usize,
        count: usize,
    ) -> Option<(i32, usize)> {
        let mut remaining = count.max(1);
        let ids = if self_id > 0 {
            vec![self_id]
        } else {
            self.item_ids(store_type, town, cursor_self_id, true)
        };
        let mut earliest = None;
        for id in ids {
            let (left, right) = self.line_lists(id, store_type, town);
            let total = left.len() + right.len();
            let end = if id == cursor_self_id {
                total.min(cursor_n)
            } else {
                total
            };
            earliest = Some((id, end.saturating_sub(remaining)));
            if end >= remaining {
                return earliest;
            }
            remaining -= end;
        }
        earliest
    }

    pub fn first_filtered(
        &self,
        self_id: i32,
        store_type: i32,
        town: Option<&str>,
        exclude_owner: i64,
        enchant: Option<i32>,
    ) -> Option<BoardLine> {
        let (left, right) = self.line_lists(self_id, store_type, town);
        let mut a = 0_usize;
        let mut b = 0_usize;
        while a < left.len() || b < right.len() {
            let line = if b >= right.len()
                || (a < left.len() && compare_lines(&left[a], &right[b]) != Ordering::Greater)
            {
                let l = &left[a];
                a += 1;
                l
            } else {
                let l = &right[b];
                b += 1;
                l
            };
            if exclude_owner != 0 && line.owner_id == exclude_owner {
                continue;
            }
            if let Some(ench) = enchant {
                if line.enchant != ench {
                    continue;
                }
            }
            return Some(line.clone());
        }
        None
    }

    pub fn heads_filtered(
        &self,
        self_id: i32,
        store_type: i32,
        towns: Option<&[String]>,
        exclude_owner: i64,
        max_inspected: Option<usize>,
    ) -> Vec<BoardLine> {
        let Some(item) = self.sides.get(&store_type).and_then(|m| m.get(&self_id)) else {
            return Vec::new();
        };
        let keys: Vec<Option<String>> = if let Some(town_list) = towns {
            let mut seen = BTreeSet::new();
            let mut out = Vec::with_capacity(town_list.len() + 1);
            for t in town_list {
                let k = Some(t.clone());
                if seen.insert(k.clone()) {
                    out.push(k);
                }
            }
            if seen.insert(None) {
                out.push(None);
            }
            out
        } else {
            item.towns.keys().cloned().collect()
        };
        let limit = max_inspected.unwrap_or(usize::MAX);
        let mut heads = Vec::new();
        let mut inspected = 0_usize;
        for key in keys {
            if let Some(lines) = item.towns.get(&key) {
                for line in lines {
                    if inspected >= limit {
                        return heads;
                    }
                    inspected += 1;
                    if exclude_owner != 0 && line.owner_id == exclude_owner {
                        continue;
                    }
                    heads.push(line.clone());
                    break;
                }
            }
        }
        heads
    }

    pub fn backed_bids(&self, self_id: i32) -> Vec<BoardLine> {
        self.backed_buys.get(&self_id).cloned().unwrap_or_default()
    }

    pub fn demand_snapshot(
        &mut self,
        self_id: i32,
        town: &str,
        exclude_owner: i64,
    ) -> Option<DemandSnapshot> {
        self.buy_interest.snapshot(self_id, town, exclude_owner)
    }

    pub fn demand_towns(&self, self_id: i32) -> Vec<String> {
        self.buy_interest.towns(self_id)
    }

    pub fn self_ids(&self, store_type: i32) -> Vec<i32> {
        self.sides
            .get(&store_type)
            .map(|m| m.keys().copied().collect())
            .unwrap_or_default()
    }

    pub fn towns(&self, self_id: i32, store_type: i32) -> Vec<Option<String>> {
        self.sides
            .get(&store_type)
            .and_then(|m| m.get(&self_id))
            .map(|item| item.towns.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn size(&self) -> usize {
        self.records.len()
    }

    pub fn owner_lines(&self, owner_id: i64) -> Vec<BoardLine> {
        let Some(record_ids) = self.owners.get(&owner_id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for id in record_ids {
            if let Some(lines) = self.records.get(id) {
                out.extend(lines.iter().cloned());
            }
        }
        out
    }

    pub fn lines_in(&self, group: &str) -> i64 {
        self.group_lines.get(group).copied().unwrap_or(0)
    }

    pub fn owners_for_counter(&self, counter: &str) -> Vec<i64> {
        self.counter_owners
            .get(counter)
            .map(|m| m.keys().copied().collect())
            .unwrap_or_default()
    }

    pub fn record_lines(&self, record_id: i64) -> Option<Vec<BoardLine>> {
        self.records.get(&record_id).cloned()
    }

    pub fn record_ids(&self) -> Vec<i64> {
        self.records.keys().copied().collect()
    }

    pub fn has_owner(&self, owner_id: i64) -> bool {
        self.owners.contains_key(&owner_id)
    }

    pub fn owner_record_ids(&self, owner_id: i64) -> Option<Vec<i64>> {
        self.owners.get(&owner_id).map(|s| s.iter().copied().collect())
    }

    pub fn owner_count(&self) -> usize {
        self.owners.len()
    }

    pub fn backed_buys_size(&self) -> usize {
        self.backed_buys.len()
    }

    pub fn buy_interest_item_count(&self) -> usize {
        self.buy_interest.item_count()
    }

    pub fn town_item_keys(&self, store_type: i32) -> Vec<Option<String>> {
        let Some(towns) = self.town_items.get(&store_type) else {
            return Vec::new();
        };
        towns
            .keys()
            .map(|k| match k {
                TownKey::All => Some("*".to_string()),
                TownKey::Unplaced => None,
                TownKey::Named(name) => Some(name.clone()),
            })
            .collect()
    }

    pub fn town_item_ids_exact(&self, store_type: i32, town: Option<&str>) -> Vec<i32> {
        let Some(towns) = self.town_items.get(&store_type) else {
            return Vec::new();
        };
        let key = match town {
            Some("*") => TownKey::All,
            Some(t) => TownKey::Named(t.to_string()),
            None => TownKey::Unplaced,
        };
        towns.get(&key).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_rec(id: i64, store_type: i32, owner_id: i64, town: Option<&str>, bot: bool, price: f64) -> BoardRecordInput {
        BoardRecordInput {
            id,
            kind: "shop".to_string(),
            store_type,
            owner_id,
            town: town.map(str::to_string),
            bot_owned: bot,
            revision: Some(1),
            custody_policy: 0,
            lines: vec![BoardLineInput {
                line_id: 1,
                self_id: 1880,
                enchant: 0,
                count: 5,
                price,
                pricing_json: Some("\"auto\"".to_string()),
                fills: 0,
                group: Some("mats".to_string()),
            }],
        }
    }

    #[test]
    fn sell_and_buy_ordering_and_fingerprints() {
        let mut idx = BoardIndex::new(1, true);
        idx.put(mk_rec(10, SELL, 100, Some("Giran"), true, 500.0)).unwrap();
        idx.put(mk_rec(11, SELL, 101, Some("Giran"), false, 500.0)).unwrap();
        idx.put(mk_rec(12, SELL, 102, None, true, 400.0)).unwrap();

        let list = idx.list(1880, SELL, Some("Giran"));
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].record_id, 12); // cheaper 400
        assert_eq!(list[1].record_id, 11); // player before bot at 500
        assert_eq!(list[2].record_id, 10);
        assert_eq!(idx.lines_in("mats"), 3);
        assert_eq!(idx.owners_for_counter("mats").len(), 2);

        idx.remove(12, false).unwrap();
        assert_eq!(idx.list(1880, SELL, Some("Giran")).len(), 2);
        assert_eq!(idx.town_lines(1880, SELL, None).len(), 0);
        assert_eq!(idx.town_lines(1880, SELL, Some("Giran")).len(), 2);
        assert_eq!(idx.page_slice(SELL, None, 1880, 50, 5, 10).len(), 2);
        assert_eq!(idx.size(), 2);
    }
}
