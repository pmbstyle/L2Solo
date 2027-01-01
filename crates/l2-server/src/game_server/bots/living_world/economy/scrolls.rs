//! ColdSafeEnchantService scrollPurchase and scrollRestock. Keep an
//! incremental seller queue for each active grade. A quote is never stock.
use super::*;
use l2_bot_economy_core::{
    craft_shop_enchant::{ENCHANT_WALLET_WEAPONS, NORMAL_WEAPON_SCROLLS},
    merchant_stock::MerchantCatalogEngine,
};
use l2_items_core::enchant_rules::{
    EnchantCategory, EnchantConfig, EnchantTarget, max_enchant_for, resolve_enchant_scroll,
};
use l2_items_core::paperdoll::{SLOT_DUAL, SLOT_WEAPON};
use std::collections::VecDeque;

pub(super) struct Venue {
    pub id: u32,
    pub level: i32,
    pub at: Point,
    pub grade: &'static str,
    pub town: String,
    pub ask: i64,
    sellers: VecDeque<i64>,
    indexed: HashSet<i64>,
}

#[derive(Default)]
pub(super) struct Exchange {
    pub venues: Vec<Venue>,
    pub config: EnchantConfig,
}

impl Exchange {
    pub fn build(w: &LoadedWorldData, catalog: &MerchantCatalogEngine) -> Self {
        let mut exchange = Self::default();
        for (grade, id) in NORMAL_WEAPON_SCROLLS {
            let id = id as u32;
            let Some(spec) = w
                .item_wire
                .get(&id)
                .filter(|s| !s.stackable && s.price > 0.)
            else {
                continue;
            };
            let Some(q) = catalog
                .offers(id, None, false, None)
                .into_iter()
                .find(|q| q.reserve && q.hourly_stock.is_some())
            else {
                continue;
            };
            exchange.venues.push(Venue {
                id,
                level: grade.level_for_grade(),
                at: (q.loc_x as i32, q.loc_y as i32, q.loc_z as i32),
                grade: grade.as_upper(),
                town: q.town,
                ask: spec.price.round().clamp(1., i32::MAX as f64) as i64,
                sellers: VecDeque::new(),
                indexed: HashSet::new(),
            });
        }
        exchange
    }
    pub fn venue(&self, id: u32) -> Option<&Venue> {
        self.venues.iter().find(|v| v.id == id)
    }
    pub fn ask(&self, id: u32) -> Option<i64> {
        self.venue(id).map(|v| v.ask)
    }
    /// Count all suitable held variants before paying for normal scrolls.
    /// Own and reserved items never appear on both sides of the book.
    fn demand(&self, w: &LoadedWorldData, b: &BotState) -> Option<(u32, i64, i64)> {
        let items = &b.profile.as_ref()?.kit.items;
        let weapon = items
            .iter()
            .find(|r| r.equipped && matches!(r.slot, SLOT_WEAPON | SLOT_DUAL))?;
        let safe = self
            .config
            .safe_max
            .min(max_enchant_for(EnchantCategory::Weapon, &self.config));
        let n = i64::from(safe) - i64::from(weapon.enchant.max(0));
        if n <= 0 || !gear::validated(w, weapon.self_id) {
            return None;
        }
        let meta = w.static_world.get_item_meta(weapon.self_id)?;
        let v = self
            .venues
            .iter()
            .find(|v| v.grade.eq_ignore_ascii_case(&meta.rank))?;
        let base = w.item_wire.get(&weapon.self_id)?.price.round() as i64;
        if base <= 0 {
            return None;
        }
        let held = items
            .iter()
            .filter(|r| {
                !r.equipped
                    && r.amount > 0
                    && resolve_enchant_scroll(r.self_id)
                        .is_some_and(|s| s.grade == v.grade && s.target == EnchantTarget::Weapon)
                    && !materials::pledged(&b.extra_stats, r.self_id)
            })
            .map(|r| r.amount)
            .sum::<i64>();
        let pending = b
            .bag
            .edits
            .iter()
            .filter(|r| {
                resolve_enchant_scroll(r.self_id)
                    .is_some_and(|s| s.grade == v.grade && s.target == EnchantTarget::Weapon)
                    && !materials::pledged(&b.extra_stats, r.self_id)
            })
            .map(|r| r.amount)
            .sum::<i64>();
        Some((v.id, n - held - pending, base))
    }
    pub fn buy(&self, w: &LoadedWorldData, b: &BotState, fee: i64) -> Option<(u32, i64, i64)> {
        let (id, n, base) = self.demand(w, b)?;
        let cash = b
            .adena
            .checked_sub(base.checked_mul(ENCHANT_WALLET_WEAPONS)?)?
            .checked_sub(1)?
            .checked_sub(fee)?;
        (n > 0 && cash > 0).then_some((id, n, cash))
    }
    pub fn spare(&self, w: &LoadedWorldData, b: &BotState, id: u32) -> i64 {
        if b.bag.amount(id) != 0 || materials::pledged(&b.extra_stats, id) {
            return 0;
        }
        let Some(p) = &b.profile else {
            return 0;
        };
        let held = p
            .kit
            .items
            .iter()
            .filter(|r| r.self_id == id && sellable(r))
            .count() as i64;
        if held == 0 {
            return 0;
        }
        let free = match self.demand(w, b) {
            Some((need, n, _)) if need == id => held.min(-n),
            _ => held,
        };
        free.max(0)
    }
    pub fn review(&mut self, w: &LoadedWorldData, b: &BotState) {
        let Some(p) = &b.profile else {
            return;
        };
        for v in &self.venues {
            if v.indexed.contains(&b.id) {
                continue;
            }
            if p.kit.items.iter().any(|r| r.self_id == v.id && sellable(r))
                && self.spare(w, b, v.id) > 0
            {
                let id = v.id;
                self.post(id, b.id);
                // Other grades can be announced at the next review.
                return;
            }
        }
    }
    pub fn post(&mut self, id: u32, owner: i64) {
        if let Some(v) = self.venues.iter_mut().find(|q| q.id == id)
            && v.indexed.insert(owner)
        {
            v.sellers.push_back(owner);
        }
    }
    pub fn len(&self, id: u32) -> usize {
        self.venue(id).map_or(0, |v| v.sellers.len())
    }
    pub fn next(&mut self, id: u32) -> Option<i64> {
        let v = self.venues.iter_mut().find(|v| v.id == id)?;
        let owner = v.sellers.pop_front()?;
        v.indexed.remove(&owner);
        Some(owner)
    }
}

pub(super) fn sellable(r: &crate::persistence::ItemRecord) -> bool {
    r.id > 0 && r.amount == 1 && r.enchant == 0 && !r.equipped
}
