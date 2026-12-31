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
        assert_eq!(npc_ids().len(), 228);
        assert!(!fetch_for_npc(7315).is_empty());
        assert!(!fetch_fallback("grocer").is_empty());
        assert_eq!(all_entries().len(), 1085);
        // Pet Managers stock the C4 beast shots alongside pet food.
        let pet_supplies = fetch_for_npc(7827);
        assert!(pet_supplies.iter().any(|entry| entry.self_id == 6645));
        assert!(pet_supplies.iter().any(|entry| entry.self_id == 6646));
        assert!(pet_supplies.iter().any(|entry| entry.self_id == 6647));
        // Lector (7001) includes Zweihander (5284) at +15% markup alongside Short Sword (1).
        let lector = fetch_for_npc(7001);
        assert_eq!(lector.len(), 30);
        assert_eq!(
            lector.iter().find(|e| e.self_id == 5284).and_then(|e| e.base_price),
            Some(280600.0)
        );
        assert_eq!(
            lector.iter().find(|e| e.self_id == 1).and_then(|e| e.base_price),
            Some(883.0)
        );
        // Jackson (7002) and Kunai (7559) use canonical +15% markup without stray items 39/51.
        for npc_id in [7002, 7559] {
            let entries = fetch_for_npc(npc_id);
            assert_eq!(entries.len(), 40);
            assert_eq!(
                entries.iter().find(|e| e.self_id == 38).and_then(|e| e.base_price),
                Some(7785.0)
            );
            assert!(!entries.iter().any(|e| e.self_id == 39 || e.self_id == 51));
        }
        // Cema (7834) and Payel (7893) carry canonical +20% markups.
        assert_eq!(
            fetch_for_npc(7834)
                .iter()
                .find(|e| e.self_id == 2508)
                .and_then(|e| e.base_price),
            Some(288.0)
        );
        assert_eq!(
            fetch_for_npc(7893)
                .iter()
                .find(|e| e.self_id == 4625)
                .and_then(|e| e.base_price),
            Some(600.0)
        );
        // Goddard/Rune pet managers stock full 51-item lists.
        assert_eq!(fetch_for_npc(8265).len(), 51);
        assert_eq!(fetch_for_npc(8309).len(), 51);
        // Previously missing chamberlain, mercenary manager, custodian, scroll seller, and fisher shops resolve.
        for npc_id in [12121, 12316, 12833, 12846, 8413, 8562] {
            assert!(
                !fetch_for_npc(npc_id).is_empty(),
                "expected canonical shop for npc {npc_id}"
            );
        }
        // Negative control: unknown NPC returns empty.
        assert!(fetch_for_npc(99_999).is_empty());
    }
}
