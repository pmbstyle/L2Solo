//! JS ItemDisposition.saleSeen / openSaleKinds and SurvivalFloor.saleRetryWaits.
//! One compact receipt per visit. Read live bids in place: no wallet access,
//! seller scan, timer or per-candidate allocation during party formation.
use super::*;
use l2_bot_party_core::stay::Bag as Need;
const SEEN: &str = "marketSellSeen";

#[derive(Clone, Copy)]
struct Visit<'a> {
    items: &'a [Value],
    buyers: Option<&'a [Value]>,
}
impl<'a> Visit<'a> {
    fn read(b: &'a BotState) -> Option<Self> {
        let v = b.extra_stats.get(SEEN)?;
        Some(Self {
            items: v.get("items")?.as_array()?,
            buyers: v.get("buyers").and_then(Value::as_array).map(Vec::as_slice),
        })
    }
    fn index(self, id: u32) -> Option<usize> {
        // The JS snapshot is sorted, including on database import.
        self.items
            .binary_search_by_key(&u64::from(id), |v| v.as_u64().unwrap_or(0))
            .ok()
    }
    fn open(self, bids: &demand::Board, owner: i64, id: u32, buyback: i64) -> bool {
        let Some(i) = self.index(id) else {
            return true;
        };
        let Some(saved) = self.buyers else {
            return false;
        };
        let current = bids.buyers(owner, id, buyback);
        let was = |k: usize| {
            saved
                .get(i)
                .and_then(|r| r.get(k))
                .and_then(Value::as_f64)
                .unwrap_or_default()
        };
        current[0] as f64 > was(0) || current[1] as f64 > was(1)
    }
}

impl Clearance {
    fn candidate(&self, b: &BotState, keep: Keep, row: &ItemRecord) -> Option<Lot> {
        let q = self.lot(row, keep, true, false, &b.extra_stats)?;
        if q.price > i64::from(i32::MAX) - b.adena
            || (q.stack && b.bag.amount(row.self_id) < 0 && b.spare(row.self_id) <= 0)
            || (b.project_stock.is_some()
                && b.reserved_bag(row.self_id) >= row.amount + b.bag.amount(row.self_id))
        {
            return None;
        }
        Some(q)
    }
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world::economy) fn remember_sale(
        &self,
        b: &mut BotState,
    ) {
        let Some(keep) = Keep::of(b) else {
            return;
        };
        let mut items = Vec::new();
        for row in &b.loaded_profile().kit.items {
            if self.clearance.candidate(b, keep, row).is_some() {
                items.push(row.self_id);
            }
        }
        items.sort_unstable();
        items.dedup();
        let buyers = items
            .iter()
            .map(|id| self.bids.buyers(b.id, *id, self.clearance.0[id].price))
            .collect::<Vec<_>>();
        b.extra_stats.insert(
            SEEN.into(),
            serde_json::json!({"items":items,"buyers":buyers}),
        );
    }

    /// First result is the admission constraint. The second is whether a
    /// trip to the NPC could free space. A full bag containing only protected
    /// objects must not cause an endless trip to a counter that cannot help.
    pub(in crate::game_server::bots::living_world::economy) fn sale_need(
        &self,
        b: &BotState,
        slots: i64,
        load: f64,
        limit: usize,
        max: f64,
    ) -> (Need, bool) {
        let full = slots >= limit as i64;
        let ratio = if max > 0. { load / max } else { 0. };
        let overweight = ratio >= 0.5;
        if !full && !overweight && slots < rules::NPC_ONLY_CLEANUP_MIN_SLOTS as i64 {
            return (Need::Free, false);
        }
        let Some(keep) = Keep::of(b) else {
            return (Need::Free, false);
        };
        // Repeated visits do not help when all goods are protected.
        // A new duplicate, however, can free real capacity immediately.
        if (full || overweight) && !self.clearance.surplus_gear(b, keep, true).is_empty() {
            return (Need::Floor, true);
        }
        let in_party = b.party_id.is_some();
        let seen = Visit::read(b);
        let mut retry = seen.is_some();
        let mut counts = rules::CleanupCounts {
            slots: slots as f64,
            limit: limit as f64,
            fresh_slots: slots as f64,
            ..Default::default()
        };
        let mut arrows = false;
        for row in &b.loaded_profile().kit.items {
            if !in_party
                && slots >= rules::SOLO_BAG_SLOTS as i64
                && row.self_id != 57
                && row.amount > 0
                && seen.is_some_and(|v| v.index(row.self_id).is_some())
                && (b.bag.amount(row.self_id) >= 0 || b.spare(row.self_id) > 0)
            {
                counts.fresh_slots -= 1.;
            }
            let Some(q) = self.clearance.candidate(b, keep, row) else {
                continue;
            };
            counts.has_candidates = true;
            if full || ratio >= 2. / 3. {
                return (Need::Floor, true);
            }
            if retry && seen.is_some_and(|v| v.open(&self.bids, b.id, row.self_id, q.price)) {
                retry = false;
            }
            match q.kind {
                Kind::Book | Kind::Recipe => counts.npc_only_slots += 1.,
                Kind::Arrow => {
                    counts.npc_only_slots += 1.;
                    arrows = true;
                }
                Kind::Gear(_) => counts.surplus_gear_slots += 1.,
                _ => {}
            }
        }
        if full || (overweight && (ratio >= 2. / 3. || !retry || arrows)) {
            return (Need::Floor, counts.has_candidates);
        }
        if counts.need(in_party, retry).is_some() {
            return (Need::Cleanup, counts.has_candidates);
        }
        (Need::Free, false)
    }
}

#[cfg(test)]
mod tests;
