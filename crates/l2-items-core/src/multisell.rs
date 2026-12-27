//! Pure C4 multi-sell / luxury-shop exchange catalogs (`7097` Galladucci,
//! `7098` Alexandria, dual-sword blacksmiths via `crate::dual_swords`, and
//! `12617` Santa Trainee seasonal exchanges).

use crate::dual_swords;

pub const CRYSTAL_D_ID: u32 = 1458;
pub const CRYSTAL_C_ID: u32 = 1459;

pub const GALLADUCCI_NPC_ID: u32 = 7097;
pub const ALEXANDRIA_NPC_ID: u32 = 7098;
pub const SANTA_NPC_ID: u32 = 12617;
/// Canonical C4 town-blacksmith equal-tier D-grade weapon exchange list:
/// taxable (`duty_free = false`, Adena fee) and preserves enchantment (`keep_enchanted = true`).
pub const BLACKSMITH_D_EXCHANGE_LIST_ID: u32 = 1001;
pub const ADENA_ITEM_ID: u32 = 57;
/// Entry ID stride encoding `(index + 1) * 100_000 + enchant` on C4 protocol 656.
pub const MULTISELL_ENTRY_STRIDE: i32 = 100_000;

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

/// Complete C4 multi-sell list metadata (`applyTaxes` = `!duty_free`, `maintainEnchantment` = `keep_enchanted`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiSellListDef {
    pub list_id: u32,
    pub duty_free: bool,
    pub keep_enchanted: bool,
    pub entries: Vec<MultiSellEntry>,
}

/// Equal-tier D-grade weapon swaps (409,000 Adena tier) with a 1,000 Adena blacksmith fee.
/// Because the fee is Adena and `duty_free` is `false`, castle residence tax applies.
const D_GRADE_EXCHANGE_FEE: i64 = 1_000;
const D_GRADE_EXCHANGE_1001: &[(u32, u32)] = &[
    (123, 156), // Saber -> Hand Axe
    (156, 220), // Hand Axe -> Crafted Dagger
    (220, 221), // Crafted Dagger -> Assassin Knife
    (221, 123), // Assassin Knife -> Saber
    (69, 125),  // Bastard Sword -> Spinebone Sword (644,000 tier)
    (125, 128), // Spinebone Sword -> Knight's Sword
    (128, 69),  // Knight's Sword -> Bastard Sword
];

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

/// Returns canonical C4 town-blacksmith dual-sword combination entries
/// (Pushkin's low/mid dual-sword catalog) without widening `is_dual_sword_smith`.
pub fn town_blacksmith_dual_swords() -> Vec<MultiSellEntry> {
    dual_swords::COMBINATIONS
        .iter()
        .filter(|c| c.station_key == "pushkin")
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

/// Encodes a C4 multi-sell wire entry ID as `(entry_idx + 1) * 100_000 + enchant`,
/// bounded to `0..=i16::MAX` to match the protocol `h` enchant field.
pub fn encode_entry_id(entry_idx_zero_based: usize, enchant: i32) -> Option<i32> {
    if !(0..=i32::from(i16::MAX)).contains(&enchant) {
        return None;
    }
    let slot = i32::try_from(entry_idx_zero_based.checked_add(1)?).ok()?;
    slot.checked_mul(MULTISELL_ENTRY_STRIDE)?.checked_add(enchant)
}

/// Decodes a C4 multi-sell wire entry ID into `(entry_idx_zero_based, enchant)`.
/// Rejects non-zero enchant offsets whenever `keep_enchanted` is `false`, and
/// rejects enchant offsets above `i16::MAX` to match the wire format.
pub fn decode_entry_id(entry_id: i32, keep_enchanted: bool) -> Option<(usize, i32)> {
    if entry_id <= 0 {
        return None;
    }
    let slot = entry_id / MULTISELL_ENTRY_STRIDE;
    let enchant = entry_id % MULTISELL_ENTRY_STRIDE;
    if slot < 1 || enchant > i32::from(i16::MAX) || (!keep_enchanted && enchant != 0) {
        return None;
    }
    Some(((slot - 1) as usize, enchant))
}

/// Returns `true` when castle residence tax applies to an ingredient line.
#[inline]
pub const fn is_taxable_ingredient(duty_free: bool, self_id: u32) -> bool {
    !duty_free && self_id == ADENA_ITEM_ID
}

/// Per-NPC multi-sell authorization allowlist preventing cross-town list spoofing
/// and castle-tax arbitrage:
/// - `BLACKSMITH_D_EXCHANGE_LIST_ID` (`1001`) is authorized on Blacksmith NPCs only
///   (taxed against that blacksmith's local castle territory).
/// - Every other catalog list (`7097`, `7098`, `12617`, dual-sword stations) is
///   authorized only on its owning NPC `self_id`, and town blacksmiths may open
///   their own `npc_self_id` fallback dual-sword list.
pub fn npc_allows_list(npc_self_id: u32, is_blacksmith: bool, list_id: u32) -> bool {
    if list_id == BLACKSMITH_D_EXCHANGE_LIST_ID {
        return is_blacksmith;
    }
    list_id == npc_self_id && (!fetch_for_npc(npc_self_id).is_empty() || is_blacksmith)
}

/// Fetches a multi-sell list definition by independent `list_id`.
pub fn fetch_list(list_id: u32) -> Option<MultiSellListDef> {
    if list_id == BLACKSMITH_D_EXCHANGE_LIST_ID {
        let entries = D_GRADE_EXCHANGE_1001
            .iter()
            .map(|&(src, dst)| MultiSellEntry {
                result: item(dst, 1),
                required: vec![item(src, 1), item(ADENA_ITEM_ID, D_GRADE_EXCHANGE_FEE)],
            })
            .collect();
        return Some(MultiSellListDef {
            list_id,
            duty_free: false,
            keep_enchanted: true,
            entries,
        });
    }
    let entries = fetch_for_npc(list_id);
    if entries.is_empty() {
        return None;
    }
    Some(MultiSellListDef {
        list_id,
        duty_free: true,
        keep_enchanted: false,
        entries,
    })
}

/// Resolves a C4 multi-sell entry ID (`(index + 1) * 100_000 + enchant`) for a
/// catalog list, returning `(entry, enchant)`. Enforces `+0` only when the list
/// has `keep_enchanted == false`, and caps enchant at `i16::MAX`.
pub fn resolve_entry(list_id: u32, entry_id: i32) -> Option<(MultiSellEntry, i16)> {
    let list = fetch_list(list_id)?;
    let (idx, enchant) = decode_entry_id(entry_id, list.keep_enchanted)?;
    let enchant_i16 = i16::try_from(enchant).ok()?;
    let entry = list.entries.into_iter().nth(idx)?;
    Some((entry, enchant_i16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luxury_and_dual_sword_multisell_catalogs_resolve_canonically() {
        assert_eq!(fetch_for_npc(GALLADUCCI_NPC_ID).len(), 15);
        assert_eq!(fetch_for_npc(ALEXANDRIA_NPC_ID).len(), 23);
        let (flamberge, ench0) = resolve_entry(GALLADUCCI_NPC_ID, 100_000).expect("entry 1");
        assert_eq!(ench0, 0);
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

        // Catalog metadata: 1001 is taxable + keep_enchanted; 7097/7098/7300/12617 are duty-free + +0 only.
        let exch = fetch_list(BLACKSMITH_D_EXCHANGE_LIST_ID).expect("list 1001");
        assert!(!exch.duty_free);
        assert!(exch.keep_enchanted);
        assert_eq!(exch.entries[0].result.self_id, 156);
        assert_eq!(
            exch.entries[0].required,
            vec![item(123, 1), item(ADENA_ITEM_ID, D_GRADE_EXCHANGE_FEE)]
        );
        let (exch_e3, ench3) = resolve_entry(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_003).expect("1001 +3");
        assert_eq!(exch_e3.result.self_id, 156);
        assert_eq!(ench3, 3);
        let g = fetch_list(GALLADUCCI_NPC_ID).expect("list 7097");
        assert!(g.duty_free && !g.keep_enchanted);
        assert_eq!(encode_entry_id(0, 3), Some(100_003));
        assert_eq!(encode_entry_id(0, -1), None);
        assert_eq!(encode_entry_id(0, i32::from(i16::MAX) + 1), None);
        assert_eq!(decode_entry_id(100_003, true), Some((0, 3)));
        assert_eq!(decode_entry_id(100_003, false), None);
        assert_eq!(decode_entry_id(100_000, false), Some((0, 0)));
        assert_eq!(decode_entry_id(100_000 + i32::from(i16::MAX) + 1, true), None);
        assert_eq!(decode_entry_id(99_999, true), None);
        assert!(is_taxable_ingredient(false, ADENA_ITEM_ID));
        assert!(!is_taxable_ingredient(true, ADENA_ITEM_ID));
        assert!(!is_taxable_ingredient(false, CRYSTAL_D_ID));
        // Per-NPC authorization allowlist prevents cross-town spoofing and tax arbitrage.
        assert!(npc_allows_list(GALLADUCCI_NPC_ID, false, GALLADUCCI_NPC_ID));
        assert!(!npc_allows_list(GALLADUCCI_NPC_ID, false, ALEXANDRIA_NPC_ID));
        assert!(!npc_allows_list(GALLADUCCI_NPC_ID, false, BLACKSMITH_D_EXCHANGE_LIST_ID));
        assert!(npc_allows_list(7300, true, 7300));
        assert!(npc_allows_list(7300, true, BLACKSMITH_D_EXCHANGE_LIST_ID));
        assert!(!npc_allows_list(7300, true, GALLADUCCI_NPC_ID));
        assert!(!npc_allows_list(7300, true, 7846));
        assert!(npc_allows_list(7283, true, BLACKSMITH_D_EXCHANGE_LIST_ID));
        assert!(!npc_allows_list(7283, true, GALLADUCCI_NPC_ID));
        // `fetch_for_npc(1001)` stays empty so NPC talk routing only marks real NPC IDs.
        assert!(fetch_for_npc(BLACKSMITH_D_EXCHANGE_LIST_ID).is_empty());
    }
}
