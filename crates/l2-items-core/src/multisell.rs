//! Pure C4 multi-sell / luxury-shop exchange catalogs (`7097` Galladucci,
//! `7098` Alexandria, dual-sword blacksmiths via `crate::dual_swords`, and
//! `12617` Santa Trainee seasonal exchanges).

use crate::dual_swords;

pub const CRYSTAL_D_ID: u32 = 1458;
pub const CRYSTAL_C_ID: u32 = 1459;

pub const GALLADUCCI_NPC_ID: u32 = 7097;
pub const ALEXANDRIA_NPC_ID: u32 = 7098;
pub const SANTA_NPC_ID: u32 = 12617;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiSellItem {
    pub self_id: u32,
    pub amount: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiSellEntry {
    pub result: MultiSellItem,
    pub required: Vec<MultiSellItem>,
}

const fn item(self_id: u32, amount: i64) -> MultiSellItem {
    MultiSellItem { self_id, amount }
}

const LUXURY_WEAPONS_7097: &[(u32, i64, i64)] = &[
    (71, 573, 2865),
    (72, 573, 2865),
    (76, 1075, 5375),
    (161, 573, 2865),
    (162, 1075, 5375),
    (192, 573, 2865),
    (200, 1075, 5375),
    (226, 573, 2865),
    (233, 1075, 5375),
    (263, 573, 2865),
    (265, 1075, 5375),
    (281, 573, 2865),
    (283, 1075, 5375),
    (298, 573, 2865),
    (95, 1075, 5375),
];

const LUXURY_ARMOR_7098: &[(u32, i64, i64)] = &[
    (354, 127, 635),
    (381, 79, 395),
    (60, 360, 1800),
    (397, 95, 475),
    (2387, 59, 295),
    (400, 207, 1035),
    (420, 129, 645),
    (439, 95, 475),
    (441, 184, 920),
    (471, 59, 295),
    (472, 115, 575),
    (2429, 32, 160),
    (64, 62, 310),
    (2452, 32, 160),
    (608, 62, 310),
    (631, 34, 170),
    (103, 65, 325),
    (852, 39, 195),
    (854, 74, 370),
    (883, 26, 130),
    (885, 49, 245),
    (915, 52, 260),
    (917, 99, 495),
];

/// Returns `true` when `npc_self_id` is a dual-sword forging blacksmith (`7300/7846/7678`).
#[inline]
pub fn is_dual_sword_smith(npc_self_id: u32) -> bool {
    dual_swords::STATIONS
        .iter()
        .any(|s| s.npc_id as u32 == npc_self_id)
}

/// Returns the ordered C4 multi-sell exchange entries for `list_id` (which matches the NPC selfId).
pub fn fetch_for_npc(list_id: u32) -> Vec<MultiSellEntry> {
    match list_id {
        GALLADUCCI_NPC_ID => LUXURY_WEAPONS_7097
            .iter()
            .map(|&(prod, c_amt, d_amt)| MultiSellEntry {
                result: item(prod, 1),
                required: vec![item(CRYSTAL_C_ID, c_amt), item(CRYSTAL_D_ID, d_amt)],
            })
            .collect(),
        ALEXANDRIA_NPC_ID => LUXURY_ARMOR_7098
            .iter()
            .map(|&(prod, c_amt, d_amt)| MultiSellEntry {
                result: item(prod, 1),
                required: vec![item(CRYSTAL_C_ID, c_amt), item(CRYSTAL_D_ID, d_amt)],
            })
            .collect(),
        SANTA_NPC_ID => {
            const STAR: u32 = 5556;
            const BEAD: u32 = 5557;
            const BRANCH: u32 = 5558;
            const POT: u32 = 5559;
            const TREE: u32 = 5560;
            const SPECIAL_TREE: u32 = 5561;
            const SANTA_HAT: u32 = 7836;
            const CAROLS: &[u32] = &[5562, 5563, 5564, 5565, 5566, 5583, 5584, 5585, 5586, 5587];
            let mut out = Vec::with_capacity(3 + CAROLS.len());
            out.push(MultiSellEntry {
                result: item(TREE, 1),
                required: vec![item(STAR, 4), item(BEAD, 4), item(BRANCH, 10), item(POT, 1)],
            });
            out.push(MultiSellEntry {
                result: item(SPECIAL_TREE, 1),
                required: vec![item(TREE, 10)],
            });
            for &carol in CAROLS {
                out.push(MultiSellEntry {
                    result: item(carol, 1),
                    required: vec![item(STAR, 1), item(BEAD, 1), item(POT, 2)],
                });
            }
            out.push(MultiSellEntry {
                result: item(SANTA_HAT, 1),
                required: vec![item(TREE, 10)],
            });
            out
        }
        other if is_dual_sword_smith(other) => {
            let Some(station) = dual_swords::STATIONS
                .iter()
                .find(|s| s.npc_id as u32 == other)
            else {
                return Vec::new();
            };
            dual_swords::COMBINATIONS
                .iter()
                .filter(|c| c.station_key == station.key)
                .map(|c| {
                    let req = if c.left_id == c.right_id {
                        vec![item(c.left_id as u32, 2)]
                    } else {
                        vec![item(c.left_id as u32, 1), item(c.right_id as u32, 1)]
                    };
                    MultiSellEntry {
                        result: item(c.product_id as u32, 1),
                        required: req,
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Resolves a C4 multi-sell entry ID (`(index + 1) * 100_000`, +0 only).
pub fn resolve_entry(list_id: u32, entry_id: i32) -> Option<MultiSellEntry> {
    if entry_id <= 0 || entry_id % 100_000 != 0 {
        return None;
    }
    let idx = (entry_id / 100_000).checked_sub(1)? as usize;
    fetch_for_npc(list_id).into_iter().nth(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luxury_and_dual_sword_multisell_catalogs_resolve_canonically() {
        assert_eq!(fetch_for_npc(GALLADUCCI_NPC_ID).len(), 15);
        assert_eq!(fetch_for_npc(ALEXANDRIA_NPC_ID).len(), 23);
        let flamberge = resolve_entry(GALLADUCCI_NPC_ID, 100_000).expect("entry 1");
        assert_eq!(flamberge.result.self_id, 71);
        assert_eq!(
            flamberge.required,
            vec![item(CRYSTAL_C_ID, 573), item(CRYSTAL_D_ID, 2865)]
        );
        assert!(resolve_entry(GALLADUCCI_NPC_ID, 100_001).is_none());
        assert!(resolve_entry(GALLADUCCI_NPC_ID, 0).is_none());
        assert!(resolve_entry(GALLADUCCI_NPC_ID, -100_000).is_none());
        assert!(resolve_entry(GALLADUCCI_NPC_ID, 1_600_000).is_none());
        assert!(fetch_for_npc(99_999).is_empty());
        assert!(resolve_entry(99_999, 100_000).is_none());
        assert!(is_dual_sword_smith(7300));
        assert!(!is_dual_sword_smith(GALLADUCCI_NPC_ID));
        let pushkin = fetch_for_npc(7300);
        assert!(!pushkin.is_empty());
        assert_eq!(pushkin[0].result.self_id, 2516);
        assert_eq!(pushkin[0].required, vec![item(123, 2)]);
        assert_eq!(fetch_for_npc(SANTA_NPC_ID).len(), 13);
    }
}
