//! Pure C4 multi-sell / luxury-shop exchange catalogs (`7097` Galladucci,
//! `7098` Alexandria, dual-sword blacksmiths via `crate::dual_swords`,
//! `12617` Santa Trainee seasonal exchanges, and the static numbered C4
//! exchange catalog in `multisell_data`).

use crate::dual_swords;
use crate::multisell_data;

pub const CRYSTAL_D_ID: u32 = 1458;
pub const CRYSTAL_C_ID: u32 = 1459;

pub const GALLADUCCI_NPC_ID: u32 = 7097;
pub const ALEXANDRIA_NPC_ID: u32 = 7098;
pub const SANTA_NPC_ID: u32 = 12617;
const PUSHKIN_NPC_ID: u32 = 7300;
/// Duty-free Seven Signs A/S dual-sword products served strictly by lists `211` and `216`
/// (excluded from taxable Pushkin list `7300` so castle tax never hits duty-free SSQ crafts).
const SSQ_DUTY_FREE_DUAL_IDS: &[u32] = &[5233, 5705, 5706, 6580];
/// Canonical C4 town-blacksmith equal-tier D-grade weapon exchange list:
/// taxable (`duty_free = false`, Adena fee) and preserves enchantment (`keep_enchanted = true`).
pub const BLACKSMITH_D_EXCHANGE_LIST_ID: u32 = 1001;
pub const ADENA_ITEM_ID: u32 = 57;
/// Entry ID stride encoding `(index + 1) * 100_000 + enchant` on C4 protocol 656.
pub const MULTISELL_ENTRY_STRIDE: i32 = 100_000;

/// Sorted catalog of all canonical C4 multi-sell list IDs served by [`fetch_list`].
pub const CATALOG_LIST_IDS: &[u32] = &[
    4, 101, 102, 103, 104, 105, 106, 107, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211,
    212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 251, 252, 500, 501, 502, 503, 504, 505, 506,
    507, 508, 509, 510, 511, 512, 513, 514, 515, 516, 517, 518, 519, 520, 521, 522, 523, 524, 525,
    526, 527, 528, 529, 530, 531, 532, 549, 599, 1001, 7097, 7098, 7300, 7678, 7846, 12617,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiSellItem {
    pub self_id: u32,
    pub amount: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiSellEntry {
    pub result: MultiSellItem,
    /// Additional products granted alongside `result` (e.g. bonus Adena in list 511).
    pub extra_results: Vec<MultiSellItem>,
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
                extra_results: Vec::new(),
                required: vec![item(CRYSTAL_C_ID, c_amt), item(CRYSTAL_D_ID, d_amt)],
            })
            .collect(),
        ALEXANDRIA_NPC_ID => LUXURY_ARMOR_7098
            .iter()
            .map(|&(prod, c_amt, d_amt)| MultiSellEntry {
                result: item(prod, 1),
                extra_results: Vec::new(),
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
                extra_results: Vec::new(),
                required: vec![item(STAR, 4), item(BEAD, 4), item(BRANCH, 10), item(POT, 1)],
            });
            out.push(MultiSellEntry {
                result: item(SPECIAL_TREE, 1),
                extra_results: Vec::new(),
                required: vec![item(TREE, 10)],
            });
            for &carol in CAROLS {
                out.push(MultiSellEntry {
                    result: item(carol, 1),
                    extra_results: Vec::new(),
                    required: vec![item(STAR, 1), item(BEAD, 1), item(POT, 2)],
                });
            }
            out.push(MultiSellEntry {
                result: item(SANTA_HAT, 1),
                extra_results: Vec::new(),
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
                .filter(|c| {
                    c.station_key == station.key
                        && (other != PUSHKIN_NPC_ID
                            || !SSQ_DUTY_FREE_DUAL_IDS.contains(&(c.product_id as u32)))
                })
                .map(|c| {
                    let extras = multisell_data::dual_sword_extra_ingredients(c.product_id as u32);
                    let mut req = Vec::with_capacity(2 + extras.len());
                    if c.left_id == c.right_id {
                        req.push(item(c.left_id as u32, 2));
                    } else {
                        req.push(item(c.left_id as u32, 1));
                        req.push(item(c.right_id as u32, 1));
                    }
                    for extra in extras {
                        req.push(item(extra.self_id, extra.amount));
                    }
                    MultiSellEntry {
                        result: item(c.product_id as u32, 1),
                        extra_results: Vec::new(),
                        required: req,
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Returns canonical C4 town-blacksmith dual-sword combination entries
/// (Pushkin's catalog including required crystals, stamps, and Ancient Adena)
/// without widening `is_dual_sword_smith`.
pub fn town_blacksmith_dual_swords() -> Vec<MultiSellEntry> {
    fetch_for_npc(PUSHKIN_NPC_ID)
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
/// In Chronicle 4, when a multi-sell list is not duty-free, every valid
/// ingredient (not only Adena) contributes its reference price times quantity
/// toward the taxed Adena base when no explicit Adena ingredient is present.
#[inline]
pub const fn is_taxable_ingredient(duty_free: bool, self_id: u32) -> bool {
    !duty_free && self_id != 0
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
                extra_results: Vec::new(),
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
    if !entries.is_empty() {
        return Some(MultiSellListDef {
            list_id,
            duty_free: !is_dual_sword_smith(list_id),
            keep_enchanted: false,
            entries,
        });
    }
    let raw = multisell_data::lookup_static_list(list_id)?;
    let entries = raw
        .entries
        .iter()
        .enumerate()
        .map(|(idx, e)| MultiSellEntry {
            result: item(e.result.self_id, e.result.amount),
            extra_results: multisell_data::extra_results(raw.list_id, idx)
                .iter()
                .map(|r| item(r.self_id, r.amount))
                .collect(),
            required: e
                .required
                .iter()
                .map(|r| item(r.self_id, r.amount))
                .collect(),
        })
        .collect();
    Some(MultiSellListDef {
        list_id: raw.list_id,
        duty_free: raw.duty_free,
        keep_enchanted: raw.keep_enchanted,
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
        assert_eq!(pushkin.len(), 60);
        assert!(
            pushkin
                .iter()
                .all(|e| !SSQ_DUTY_FREE_DUAL_IDS.contains(&e.result.self_id)),
            "duty-free SSQ duals (211/216) must not appear on taxable Pushkin 7300"
        );
        assert_eq!(pushkin[0].result.self_id, 2516);
        assert_eq!(
            pushkin[0].required,
            vec![item(123, 2), item(CRYSTAL_D_ID, 145)]
        );
        let pushkin_def = fetch_list(7300).expect("list 7300");
        assert!(!pushkin_def.duty_free);
        assert!(!pushkin_def.keep_enchanted);
        let helton = fetch_list(7678).expect("list 7678");
        assert!(!helton.duty_free);
        assert_eq!(helton.entries.len(), 25);
        assert_eq!(helton.entries[0].result.self_id, 2566);
        assert_eq!(
            helton.entries[0].required,
            vec![item(72, 1), item(75, 1), item(CRYSTAL_C_ID, 203), item(5126, 1)]
        );
        let wilbert = fetch_list(7846).expect("list 7846");
        assert!(!wilbert.duty_free);
        assert_eq!(wilbert.entries.len(), 26);
        assert_eq!(wilbert.entries[0].result.self_id, 2576);
        assert_eq!(
            wilbert.entries[0].required,
            vec![item(73, 1), item(75, 1), item(1875, 353)]
        );
        assert_eq!(town_blacksmith_dual_swords(), pushkin);
        assert_eq!(fetch_for_npc(SANTA_NPC_ID).len(), 13);

        // Catalog metadata: 1001 is taxable + keep_enchanted; 7300/7678/7846 are taxable + +0 only;
        // 7097/7098/12617 are duty-free + +0 only.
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
        assert!(is_taxable_ingredient(false, CRYSTAL_D_ID));
        assert!(is_taxable_ingredient(false, 1864));
        assert!(!is_taxable_ingredient(true, ADENA_ITEM_ID));
        assert!(!is_taxable_ingredient(true, CRYSTAL_D_ID));
        assert!(!is_taxable_ingredient(false, 0));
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
        // Static numbered lists are strictly ungated at arbitrary NPCs until owning handlers wire them.
        for gated in [201, 211, 212, 214, 513, 527] {
            assert!(!npc_allows_list(GALLADUCCI_NPC_ID, false, gated));
            assert!(!npc_allows_list(7300, true, gated));
            assert!(fetch_for_npc(gated).is_empty());
        }
        let ssq_a = fetch_list(211).expect("list 211");
        assert!(ssq_a.duty_free && !ssq_a.keep_enchanted);
        assert_eq!(ssq_a.entries.len(), 3);
        assert_eq!(ssq_a.entries[0].result.self_id, 5233);
        assert_eq!(
            ssq_a.entries[0].required,
            vec![item(142, 2), item(5126, 1), item(5575, 1_953_000)]
        );
        let ssq_swap = fetch_list(214).expect("list 214");
        assert!(ssq_swap.duty_free && ssq_swap.keep_enchanted);
        assert_eq!(ssq_swap.entries.len(), 362);
        let ssq_s = fetch_list(216).expect("list 216");
        assert_eq!(ssq_s.entries.len(), 1);
        assert_eq!(ssq_s.entries[0].result.self_id, 6580);
        let list_511 = fetch_list(511).expect("list 511");
        assert_eq!(list_511.entries.len(), 14);
        assert_eq!(list_511.entries[10].result, item(1894, 1));
        assert_eq!(list_511.entries[10].extra_results, vec![item(57, 210)]);
        assert_eq!(list_511.entries[10].required, vec![item(4407, 6)]);
        assert_eq!(list_511.entries[11].result, item(1888, 1));
        assert_eq!(list_511.entries[11].extra_results, vec![item(57, 280)]);
        assert_eq!(list_511.entries[11].required, vec![item(4407, 7)]);
        assert_eq!(list_511.entries[12].result, item(1887, 1));
        assert_eq!(list_511.entries[12].extra_results, vec![item(57, 630)]);
        assert_eq!(list_511.entries[12].required, vec![item(4407, 9)]);
        assert_eq!(list_511.entries[13].result, item(1882, 10));
        assert!(list_511.entries[13].extra_results.is_empty());
        // Every ID in CATALOG_LIST_IDS is strictly sorted and resolves to a valid non-empty list.
        assert_eq!(CATALOG_LIST_IDS.len(), 73);
        assert!(CATALOG_LIST_IDS.windows(2).all(|w| w[0] < w[1]));
        for &lid in CATALOG_LIST_IDS {
            let def = fetch_list(lid).unwrap_or_else(|| panic!("missing catalog list {lid}"));
            assert!(!def.entries.is_empty(), "empty list {lid}");
            for entry in &def.entries {
                assert!(entry.result.self_id > 0 && entry.result.amount > 0);
                assert!(entry.extra_results.iter().all(|p| p.self_id > 0 && p.amount > 0));
                assert!(!entry.required.is_empty());
                assert!(entry.required.iter().all(|r| r.self_id > 0 && r.amount > 0));
            }
        }
        for raw in multisell_data::STATIC_LISTS {
            assert!(
                CATALOG_LIST_IDS.binary_search(&raw.list_id).is_ok(),
                "STATIC_LISTS entry {} missing from CATALOG_LIST_IDS",
                raw.list_id
            );
        }
    }
}
