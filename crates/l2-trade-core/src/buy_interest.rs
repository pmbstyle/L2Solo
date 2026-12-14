//! Aggregated public BUY-side demand curves and snapshot revisions.

use std::collections::HashMap;

use crate::board_rules::BUY;
use crate::fnv1a::{fnv1a32, push_json_num, push_json_str};

const MAX_SAFE_INT: f64 = 9_007_199_254_740_991.0;

#[derive(Clone, Debug)]
pub struct BuyInterestLine {
    pub record_id: i64,
    pub line_id: i64,
    pub revision: Option<i64>,
    pub owner_id: i64,
    pub self_id: i32,
    pub enchant: i32,
    pub town: String,
    pub store_type: i32,
    pub count: i64,
    pub price: f64,
    pub custody_policy: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CurvePoint {
    pub price: f64,
    pub backed: i64,
    pub conditional: i64,
    pub buyers: i64,
}

#[derive(Clone, Debug)]
pub struct DemandSnapshot {
    pub points: Vec<CurvePoint>,
    pub own: Vec<CurvePoint>,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Quantities {
    pub applicable_units: i64,
    pub backed_units: i64,
    pub conditional_units: i64,
    pub buyers: i64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Digest {
    xor: u32,
    sum: u32,
    count: i64,
}

impl Digest {
    fn change(&mut self, hash: u32, step: i64) {
        self.xor ^= hash;
        if step >= 0 {
            self.sum = self.sum.wrapping_add((step as u32).wrapping_mul(hash));
        } else {
            self.sum = self.sum.wrapping_sub(((-step) as u32).wrapping_mul(hash));
        }
        self.count += step;
    }
}

#[derive(Default)]
struct OwnerState {
    lines: HashMap<(i64, i64), BuyInterestLine>,
    points: Vec<CurvePoint>,
    digest: Digest,
}

#[derive(Default)]
struct GroupState {
    owners: HashMap<i64, OwnerState>,
    /// Price in bits (f64::to_bits of canonical positive finite f64) -> [backed, conditional, buyers] delta.
    levels: HashMap<u64, (f64, [i64; 3])>,
    digest: Digest,
    curve: Option<Vec<CurvePoint>>,
}

fn is_safe_pos_int(v: i64) -> bool {
    v > 0 && (v as f64) <= MAX_SAFE_INT
}

fn line_hash(line: &BuyInterestLine) -> u32 {
    let mut s = String::with_capacity(96);
    s.push('[');
    push_json_num(&mut s, line.record_id as f64);
    s.push(',');
    push_json_num(&mut s, line.line_id as f64);
    s.push(',');
    match line.revision {
        Some(r) => push_json_num(&mut s, r as f64),
        None => s.push_str("null"),
    }
    s.push(',');
    push_json_num(&mut s, line.owner_id as f64);
    s.push(',');
    push_json_num(&mut s, line.self_id as f64);
    s.push(',');
    push_json_str(&mut s, &line.town);
    s.push(',');
    push_json_num(&mut s, line.count as f64);
    s.push(',');
    push_json_num(&mut s, line.price);
    s.push(',');
    push_json_num(&mut s, line.custody_policy as f64);
    s.push(']');
    fnv1a32(&s)
}

fn snapshot_revision(self_id: i32, town: &str, digest: Digest) -> u64 {
    let mut s = String::with_capacity(64);
    s.push('[');
    push_json_num(&mut s, self_id as f64);
    s.push(',');
    push_json_str(&mut s, town);
    s.push_str(",[");
    push_json_num(&mut s, digest.xor as f64);
    s.push(',');
    push_json_num(&mut s, digest.sum as f64);
    s.push(',');
    push_json_num(&mut s, digest.count as f64);
    s.push_str("]]");
    (fnv1a32(&s) as u64) + 1
}

fn owner_curve(lines: &HashMap<(i64, i64), BuyInterestLine>) -> Vec<CurvePoint> {
    let mut ordered: Vec<&BuyInterestLine> = lines.values().collect();
    ordered.sort_by(|a, b| b.price.total_cmp(&a.price));
    let mut points = Vec::new();
    let mut backed = 0_i64;
    let mut total = 0_i64;
    let mut at = 0_usize;
    while at < ordered.len() {
        let price = ordered[at].price;
        loop {
            let line = ordered[at];
            at += 1;
            total = total.max(line.count);
            if line.custody_policy != 1 {
                backed = backed.max(line.count);
            }
            if at >= ordered.len() || ordered[at].price != price {
                break;
            }
        }
        points.push(CurvePoint {
            price,
            backed,
            conditional: total - backed,
            buyers: 1,
        });
    }
    points
}

pub fn at_price(points: &[CurvePoint], price: f64) -> CurvePoint {
    let mut lo = 0_usize;
    let mut hi = points.len();
    while lo < hi {
        let mid = (lo + hi) >> 1;
        if points[mid].price >= price {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo > 0 {
        points[lo - 1].clone()
    } else {
        CurvePoint {
            price: 0.0,
            backed: 0,
            conditional: 0,
            buyers: 0,
        }
    }
}

pub fn quantities(points: &[CurvePoint], own: &[CurvePoint], price: f64) -> Option<Quantities> {
    if !price.is_finite() || price <= 0.0 {
        return None;
    }
    let all = at_price(points, price);
    let mine = at_price(own, price);
    let backed_units = all.backed - mine.backed;
    let conditional_units = all.conditional - mine.conditional;
    let buyers = all.buyers - mine.buyers;
    let applicable_units = backed_units + conditional_units;
    if buyers >= 2
        && backed_units >= 0
        && conditional_units >= 0
        && applicable_units >= 0
        && (backed_units as f64) <= MAX_SAFE_INT
        && (conditional_units as f64) <= MAX_SAFE_INT
        && (applicable_units as f64) <= MAX_SAFE_INT
    {
        Some(Quantities {
            applicable_units,
            backed_units,
            conditional_units,
            buyers,
        })
    } else {
        None
    }
}

#[derive(Default)]
pub struct BuyInterestIndex {
    items: HashMap<i32, HashMap<String, GroupState>>,
}

impl BuyInterestIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn change(&mut self, line: &BuyInterestLine, step: i64) {
        if line.store_type != BUY
            || line.enchant != 0
            || line.town.is_empty()
            || !line.price.is_finite()
            || line.price <= 0.0
            || !is_safe_pos_int(line.count)
            || !is_safe_pos_int(line.owner_id)
        {
            return;
        }

        if step < 0
            && !self
                .items
                .get(&line.self_id)
                .is_some_and(|towns| towns.contains_key(&line.town))
        {
            return;
        }

        let towns = self.items.entry(line.self_id).or_default();
        let group = towns.entry(line.town.clone()).or_default();
        let owner = group.owners.entry(line.owner_id).or_default();

        fn apply_levels(
            levels: &mut HashMap<u64, (f64, [i64; 3])>,
            points: &[CurvePoint],
            direction: i64,
        ) {
            let mut prev = [0_i64; 3];
            for pt in points {
                let key = pt.price.to_bits();
                let entry = levels.entry(key).or_insert((pt.price, [0, 0, 0]));
                entry.1[0] += direction * (pt.backed - prev[0]);
                entry.1[1] += direction * (pt.conditional - prev[1]);
                entry.1[2] += direction * (pt.buyers - prev[2]);
                if entry.1 == [0, 0, 0] {
                    levels.remove(&key);
                }
                prev = [pt.backed, pt.conditional, pt.buyers];
            }
        }

        apply_levels(&mut group.levels, &owner.points, -1);

        let line_key = (line.record_id, line.line_id);
        if step > 0 {
            owner.lines.insert(line_key, line.clone());
        } else {
            owner.lines.remove(&line_key);
        }

        let hash = line_hash(line);
        group.digest.change(hash, step);
        owner.digest.change(hash, step);
        owner.points = owner_curve(&owner.lines);
        apply_levels(&mut group.levels, &owner.points, 1);
        group.curve = None;

        if owner.lines.is_empty() {
            group.owners.remove(&line.owner_id);
        }
        if group.owners.is_empty() {
            towns.remove(&line.town);
        }
        if towns.is_empty() {
            self.items.remove(&line.self_id);
        }
    }

    pub fn towns(&self, self_id: i32) -> Vec<String> {
        self.items
            .get(&self_id)
            .map(|t| t.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    pub fn snapshot(
        &mut self,
        self_id: i32,
        town: &str,
        exclude_owner: i64,
    ) -> Option<DemandSnapshot> {
        let group = self.items.get_mut(&self_id)?.get_mut(town)?;
        if group.curve.is_none() {
            // Sort descending by price using BTreeMap or Vec sort.
            let mut entries: Vec<(f64, [i64; 3])> = group.levels.values().copied().collect();
            entries.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut backed = 0_i64;
            let mut conditional = 0_i64;
            let mut buyers = 0_i64;
            let mut curve = Vec::with_capacity(entries.len());
            for (price, delta) in entries {
                backed += delta[0];
                conditional += delta[1];
                buyers += delta[2];
                curve.push(CurvePoint {
                    price,
                    backed,
                    conditional,
                    buyers,
                });
            }
            group.curve = Some(curve);
        }
        let points = group.curve.as_ref().cloned().unwrap_or_default();
        let own_state = group.owners.get(&exclude_owner);
        let mut digest = group.digest;
        if let Some(own) = own_state {
            digest.xor ^= own.digest.xor;
            digest.sum = digest.sum.wrapping_sub(own.digest.sum);
            digest.count -= own.digest.count;
        }
        let own = own_state.map(|o| o.points.clone()).unwrap_or_default();
        let revision = snapshot_revision(self_id, town, digest);
        Some(DemandSnapshot {
            points,
            own,
            revision,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_line(record_id: i64, owner_id: i64, price: f64, count: i64, custody: i32) -> BuyInterestLine {
        BuyInterestLine {
            record_id,
            line_id: 1,
            revision: Some(1),
            owner_id,
            self_id: 1880,
            enchant: 0,
            town: "Giran".to_string(),
            store_type: BUY,
            count,
            price,
            custody_policy: custody,
        }
    }

    #[test]
    fn buy_interest_curve_and_quantities() {
        let mut idx = BuyInterestIndex::new();
        let l1 = mk_line(1, 100, 500.0, 10, 0);
        let l2 = mk_line(2, 200, 450.0, 20, 1);
        let l3 = mk_line(3, 300, 400.0, 5, 0);
        idx.change(&l1, 1);
        idx.change(&l2, 1);
        idx.change(&l3, 1);

        let snap = idx.snapshot(1880, "Giran", 300).unwrap();
        let q = quantities(&snap.points, &snap.own, 450.0).unwrap();
        assert_eq!(q.buyers, 2);
        assert_eq!(q.backed_units, 10);
        assert_eq!(q.conditional_units, 20);
        assert_eq!(q.applicable_units, 30);

        idx.change(&l2, -1);
        let snap2 = idx.snapshot(1880, "Giran", 300).unwrap();
        assert!(quantities(&snap2.points, &snap2.own, 450.0).is_none());
    }
}
