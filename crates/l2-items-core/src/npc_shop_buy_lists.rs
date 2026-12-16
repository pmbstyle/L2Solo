//! Pure-safe C4 NPC shop buy-list lookup and deduplication.

use crate::npc_shop_buy_lists_data::{
    RawShopEntry, ALL_LISTS, FALLBACK_SHOPS, NPC_SHOPS,
};
use std::collections::HashSet;

fn flatten_indices(list_indices: &[u16]) -> Vec<RawShopEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &idx in list_indices {
        if let Some(entries) = ALL_LISTS.get(idx as usize) {
            for &entry in *entries {
                if seen.insert(entry.self_id) {
                    out.push(entry);
                }
            }
        }
    }
    out
}

pub fn npc_ids() -> Vec<i32> {
    NPC_SHOPS.iter().map(|s| s.npc_id).collect()
}

pub fn fetch_for_npc(npc_id: i32) -> Vec<RawShopEntry> {
    match NPC_SHOPS.binary_search_by_key(&npc_id, |s| s.npc_id) {
        Ok(idx) => flatten_indices(NPC_SHOPS[idx].list_indices),
        Err(_) => Vec::new(),
    }
}

pub fn fetch_fallback(key: &str) -> Vec<RawShopEntry> {
    match FALLBACK_SHOPS.binary_search_by_key(&key, |s| s.key) {
        Ok(idx) => flatten_indices(FALLBACK_SHOPS[idx].list_indices),
        Err(_) => Vec::new(),
    }
}

pub fn all_entries() -> Vec<RawShopEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for shop in NPC_SHOPS {
        for &idx in shop.list_indices {
            if let Some(entries) = ALL_LISTS.get(idx as usize) {
                for &entry in *entries {
                    if seen.insert(entry.self_id) {
                        out.push(entry);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_npc_shop_and_fallback_lists() {
        assert_eq!(npc_ids().len(), 100);
        assert!(!fetch_for_npc(7315).is_empty());
        assert!(!fetch_fallback("grocer").is_empty());
        assert_eq!(all_entries().len(), 542);
        // Pet Managers stock the C4 beast shots alongside pet food.
        let pet_supplies = fetch_for_npc(7827);
        assert!(pet_supplies.iter().any(|entry| entry.self_id == 6645));
        assert!(pet_supplies.iter().any(|entry| entry.self_id == 6646));
        assert!(pet_supplies.iter().any(|entry| entry.self_id == 6647));
    }
}
