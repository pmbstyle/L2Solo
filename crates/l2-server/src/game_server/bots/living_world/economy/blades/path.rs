use super::*;
use crate::game_server::bots::companions::gifts;
use crate::persistence::ItemRecord;

pub(in crate::game_server::bots::living_world::economy) fn future_dualist(b: &BotState) -> bool {
    match b.class_id {
        1 | 32 if b.level >= 20 => matches!(resolve_profession_class(b.class_id, 40, b.id), 2 | 34),
        2 | 34 | 88 | 107 => true,
        _ => false,
    }
}

pub(in crate::game_server::bots::living_world::economy) fn ingredient(
    w: &LoadedWorldData,
    id: u32,
) -> bool {
    w.static_world
        .get_item_meta(id)
        .is_some_and(|m| m.rank.eq_ignore_ascii_case("d") && m.kind == "Weapon.Sword")
        && COMBINATIONS
            .iter()
            .any(|c| c.left_id as u32 == id || c.right_id as u32 == id)
}

fn usable(b: &BotState, row: &ItemRecord) -> bool {
    row.amount == 1
        && row.id > 0
        && row.enchant == 0
        && b.bag.amount(row.self_id) == 0
        && gifts::transferable(b, row.self_id, Some(row.id))
        && !materials::pledged(&b.extra_stats, row.self_id)
        && b.reserved_bag(row.self_id) == 0
        && !b
            .project_stock
            .as_deref()
            .is_some_and(|bill| bill.contains(row.self_id))
}

// Keep just one actual sword. Extra loot can still be sold under pressure.
pub(in crate::game_server::bots::living_world::economy) fn protected(
    w: &LoadedWorldData,
    b: &BotState,
) -> Option<i64> {
    if !future_dualist(b) {
        return None;
    }
    let p = b.profile.as_ref()?;
    if !matches!(p.ammo.rank, "d" | "none") {
        return None;
    }
    p.kit
        .items
        .iter()
        .filter(|i| i.enchant == 0 && ingredient(w, i.self_id) && usable(b, i))
        .min_by_key(|i| (!i.equipped, i.id))
        .map(|i| i.id)
}

impl Forges {
    pub(super) fn index_partners(&mut self, w: &LoadedWorldData) {
        for r in &self.rows {
            let [a, b] = r.swords;
            if r.rank != 2 || !ingredient(w, a) || !ingredient(w, b) {
                continue;
            }
            if let (Some(left), Some(right)) = (self.weapons.get(&a), self.weapons.get(&b))
                && left.npc == right.npc
                && left.at == right.at
            {
                let total = left.price.saturating_add(right.price);
                self.cheapest_pair =
                    Some(self.cheapest_pair.map_or(total, |prior| prior.min(total)));
            }
            for (first, other) in [(a, b), (b, a)] {
                if let Some(q) = self.weapons.get(&other) {
                    self.partners
                        .entry(first)
                        .and_modify(|v| *v = (*v).min(q.price))
                        .or_insert(q.price);
                }
            }
        }
    }

    pub(in crate::game_server::bots::living_world::economy) fn partner(
        &self,
        id: u32,
    ) -> Option<i64> {
        self.partners.get(&id).copied()
    }

    pub(super) fn worn(&self, b: &BotState) -> Option<Worn> {
        if b.level < 40
            || !matches!(b.class_id, 2 | 34 | 88 | 107)
            || b.bag.upgrade.is_some()
            || !b.bag.unseals.is_empty()
            || b.extra_stats.contains_key("nativeOrderItem")
        {
            return None;
        }
        let row = b
            .profile
            .as_ref()?
            .kit
            .items
            .iter()
            .find(|i| i.equipped && i.slot == SLOT_WEAPON)?;
        self.partner(row.self_id)?;
        usable(b, row).then_some(Worn {
            object: row.id,
            item: row.self_id,
            slot: row.slot,
        })
    }

    pub(in crate::game_server::bots::living_world::economy) fn reserve(&self, b: &BotState) -> i64 {
        if !future_dualist(b) {
            return 0;
        }
        let Some(p) = b.profile.as_ref() else {
            return 0;
        };
        // The purchase receipt and the profession promotion may land
        // before the next equip pass. Keep a bagged blade just as safe.
        if p.ammo.rank != "d" && !(b.level >= 40 && p.ammo.rank == "none") {
            return 0;
        }
        p.kit
            .items
            .iter()
            .filter_map(|i| {
                let price = self.partner(i.self_id)?;
                usable(b, i).then_some(price)
            })
            .min()
            .or_else(|| {
                // Existing D pairs cannot be split back into ingredients.
                // Save the cost of both blades for those legacy hunters.
                (b.level >= 40
                    && p.kit.items.iter().any(|i| {
                        i.equipped
                            && i.slot == l2_items_core::paperdoll::SLOT_DUAL
                            && self.rows.iter().any(|r| r.rank == 1 && r.id == i.self_id)
                    }))
                .then_some(self.cheapest_pair)
                .flatten()
            })
            .unwrap_or(0)
    }
}
