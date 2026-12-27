//! Canonical Lineage 2 Chronicle 4 proof-item and mark requirements for
//! Grand Master / Guild Master 1st- and 2nd-class transfers.
//!
//! Pure, zero-dependency static tables aligned with `first_prof_401_409.rs`,
//! `first_prof_410_418.rs`, and `second_prof/`.

/// Canonical requirement entry for a single class-transfer edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferRequirement {
    pub parent_class_id: i32,
    pub target_class_id: i32,
    pub tier: u8,
    pub min_level: i32,
    pub required_items: &'static [i32],
}

/// Canonical C4 1st-profession proof items (all 18 1st-class professions).
pub const FIRST_PROF_PROOF_ITEMS: &[(i32, i32)] = &[
    (1, 1145),  // Warrior — Medallion of Warrior (Q401)
    (4, 1161),  // Knight — Sword of Ritual (Q402)
    (7, 1190),  // Rogue — Bezique's Recommendation (Q403)
    (11, 1292), // Human Wizard — Bead of Season (Q404)
    (15, 1201), // Cleric — Mark of Faith (Q405)
    (19, 1204), // Elven Knight — Elven Knight Brooch (Q406)
    (22, 1217), // Elven Scout — Reisa's Recommendation (Q407)
    (26, 1230), // Elven Wizard — Eternity Diamond (Q408)
    (29, 1235), // Elven Oracle — Leaf of Oracle (Q409)
    (32, 1244), // Palus Knight — Gaze of Abyss (Q410)
    (35, 1252), // Assassin — Iron Heart (Q411)
    (39, 1261), // Dark Wizard — Jewel of Darkness (Q412)
    (42, 1270), // Shillien Oracle — Orb of Abyss (Q413)
    (45, 1592), // Orc Raider — Mark of Raider (Q414)
    (47, 1615), // Orc Monk — Khavatari Totem (Q415)
    (50, 1631), // Orc Shaman — Mask of Medium (Q416)
    (54, 1642), // Scavenger — Ring of Raven (Q417)
    (56, 1635), // Artisan — Final Pass Certificate (Q418)
];

/// Complete 1st- and 2nd-class transfer requirement table (18 + 31 = 49 edges).
pub const TRANSFER_REQUIREMENTS: &[TransferRequirement] = &[
    // 1st-class transfers (Level 20+, 1 proof item each)
    TransferRequirement { parent_class_id: 0, target_class_id: 1, tier: 1, min_level: 20, required_items: &[1145] },
    TransferRequirement { parent_class_id: 0, target_class_id: 4, tier: 1, min_level: 20, required_items: &[1161] },
    TransferRequirement { parent_class_id: 0, target_class_id: 7, tier: 1, min_level: 20, required_items: &[1190] },
    TransferRequirement { parent_class_id: 10, target_class_id: 11, tier: 1, min_level: 20, required_items: &[1292] },
    TransferRequirement { parent_class_id: 10, target_class_id: 15, tier: 1, min_level: 20, required_items: &[1201] },
    TransferRequirement { parent_class_id: 18, target_class_id: 19, tier: 1, min_level: 20, required_items: &[1204] },
    TransferRequirement { parent_class_id: 18, target_class_id: 22, tier: 1, min_level: 20, required_items: &[1217] },
    TransferRequirement { parent_class_id: 25, target_class_id: 26, tier: 1, min_level: 20, required_items: &[1230] },
    TransferRequirement { parent_class_id: 25, target_class_id: 29, tier: 1, min_level: 20, required_items: &[1235] },
    TransferRequirement { parent_class_id: 31, target_class_id: 32, tier: 1, min_level: 20, required_items: &[1244] },
    TransferRequirement { parent_class_id: 31, target_class_id: 35, tier: 1, min_level: 20, required_items: &[1252] },
    TransferRequirement { parent_class_id: 38, target_class_id: 39, tier: 1, min_level: 20, required_items: &[1261] },
    TransferRequirement { parent_class_id: 38, target_class_id: 42, tier: 1, min_level: 20, required_items: &[1270] },
    TransferRequirement { parent_class_id: 44, target_class_id: 45, tier: 1, min_level: 20, required_items: &[1592] },
    TransferRequirement { parent_class_id: 44, target_class_id: 47, tier: 1, min_level: 20, required_items: &[1615] },
    TransferRequirement { parent_class_id: 49, target_class_id: 50, tier: 1, min_level: 20, required_items: &[1631] },
    TransferRequirement { parent_class_id: 53, target_class_id: 54, tier: 1, min_level: 20, required_items: &[1642] },
    TransferRequirement { parent_class_id: 53, target_class_id: 56, tier: 1, min_level: 20, required_items: &[1635] },
    // 2nd-class transfers (Level 40+, 3 marks each) — Human
    TransferRequirement { parent_class_id: 1, target_class_id: 2, tier: 2, min_level: 40, required_items: &[2627, 2734, 2762] },   // Gladiator
    TransferRequirement { parent_class_id: 1, target_class_id: 3, tier: 2, min_level: 40, required_items: &[2627, 2734, 3276] },   // Warlord
    TransferRequirement { parent_class_id: 4, target_class_id: 5, tier: 2, min_level: 40, required_items: &[2633, 2734, 2820] },   // Paladin
    TransferRequirement { parent_class_id: 4, target_class_id: 6, tier: 2, min_level: 40, required_items: &[2633, 2734, 3307] },   // Dark Avenger
    TransferRequirement { parent_class_id: 7, target_class_id: 8, tier: 2, min_level: 40, required_items: &[2673, 2734, 2809] },   // Treasure Hunter
    TransferRequirement { parent_class_id: 7, target_class_id: 9, tier: 2, min_level: 40, required_items: &[2673, 2734, 3293] },   // Hawkeye
    TransferRequirement { parent_class_id: 11, target_class_id: 12, tier: 2, min_level: 40, required_items: &[2674, 2734, 2840] }, // Sorcerer
    TransferRequirement { parent_class_id: 11, target_class_id: 13, tier: 2, min_level: 40, required_items: &[2674, 2734, 3307] }, // Necromancer
    TransferRequirement { parent_class_id: 11, target_class_id: 14, tier: 2, min_level: 40, required_items: &[2674, 2734, 3336] }, // Warlock
    TransferRequirement { parent_class_id: 15, target_class_id: 16, tier: 2, min_level: 40, required_items: &[2721, 2734, 2820] }, // Bishop
    TransferRequirement { parent_class_id: 15, target_class_id: 17, tier: 2, min_level: 40, required_items: &[2721, 2734, 2821] }, // Prophet
    // 2nd-class transfers — Elf
    TransferRequirement { parent_class_id: 19, target_class_id: 20, tier: 2, min_level: 40, required_items: &[2633, 3140, 2820] }, // Temple Knight
    TransferRequirement { parent_class_id: 19, target_class_id: 21, tier: 2, min_level: 40, required_items: &[2627, 3140, 2762] }, // Swordsinger
    TransferRequirement { parent_class_id: 22, target_class_id: 23, tier: 2, min_level: 40, required_items: &[2673, 3140, 2809] }, // Plainswalker
    TransferRequirement { parent_class_id: 22, target_class_id: 24, tier: 2, min_level: 40, required_items: &[2673, 3140, 3293] }, // Silver Ranger
    TransferRequirement { parent_class_id: 26, target_class_id: 27, tier: 2, min_level: 40, required_items: &[2674, 3140, 2840] }, // Spellsinger
    TransferRequirement { parent_class_id: 26, target_class_id: 28, tier: 2, min_level: 40, required_items: &[2674, 3140, 3336] }, // Elemental Summoner
    TransferRequirement { parent_class_id: 29, target_class_id: 30, tier: 2, min_level: 40, required_items: &[2721, 3140, 2820] }, // Elven Elder
    // 2nd-class transfers — Dark Elf
    TransferRequirement { parent_class_id: 32, target_class_id: 33, tier: 2, min_level: 40, required_items: &[2633, 3172, 3307] }, // Shillien Knight
    TransferRequirement { parent_class_id: 32, target_class_id: 34, tier: 2, min_level: 40, required_items: &[2627, 3172, 2762] }, // Bladedancer
    TransferRequirement { parent_class_id: 35, target_class_id: 36, tier: 2, min_level: 40, required_items: &[2673, 3172, 2809] }, // Abyss Walker
    TransferRequirement { parent_class_id: 35, target_class_id: 37, tier: 2, min_level: 40, required_items: &[2673, 3172, 3293] }, // Phantom Ranger
    TransferRequirement { parent_class_id: 39, target_class_id: 40, tier: 2, min_level: 40, required_items: &[2674, 3172, 2840] }, // Spellhowler
    TransferRequirement { parent_class_id: 39, target_class_id: 41, tier: 2, min_level: 40, required_items: &[2674, 3172, 3336] }, // Phantom Summoner
    TransferRequirement { parent_class_id: 42, target_class_id: 43, tier: 2, min_level: 40, required_items: &[2721, 3172, 2821] }, // Shillien Elder
    // 2nd-class transfers — Orc
    TransferRequirement { parent_class_id: 45, target_class_id: 46, tier: 2, min_level: 40, required_items: &[2627, 3203, 3276] }, // Destroyer
    TransferRequirement { parent_class_id: 47, target_class_id: 48, tier: 2, min_level: 40, required_items: &[2627, 3203, 2762] }, // Tyrant
    TransferRequirement { parent_class_id: 50, target_class_id: 51, tier: 2, min_level: 40, required_items: &[2721, 3203, 3390] }, // Overlord
    TransferRequirement { parent_class_id: 50, target_class_id: 52, tier: 2, min_level: 40, required_items: &[2721, 3203, 2879] }, // Warcryer
    // 2nd-class transfers — Dwarf
    TransferRequirement { parent_class_id: 54, target_class_id: 55, tier: 2, min_level: 40, required_items: &[3119, 3238, 2809] }, // Bounty Hunter
    TransferRequirement { parent_class_id: 56, target_class_id: 57, tier: 2, min_level: 40, required_items: &[3119, 3238, 2867] }, // Warsmith
];

/// Looks up the canonical proof/mark requirement for a 1st- or 2nd-class transfer edge.
pub fn requirement_for(
    current_class_id: i32,
    target_class_id: i32,
) -> Option<&'static TransferRequirement> {
    TRANSFER_REQUIREMENTS
        .iter()
        .find(|r| r.parent_class_id == current_class_id && r.target_class_id == target_class_id)
}

/// Returns the proof item ID for a 1st-profession target class.
pub fn first_prof_proof_item(target_class_id: i32) -> Option<i32> {
    FIRST_PROF_PROOF_ITEMS
        .iter()
        .find(|&&(cid, _)| cid == target_class_id)
        .map(|&(_, item_id)| item_id)
}

/// Returns all required proof/mark item IDs not currently held unequipped.
pub fn missing_items(required: &[i32], mut has_unequipped: impl FnMut(i32) -> bool) -> Vec<i32> {
    required
        .iter()
        .copied()
        .filter(|&item_id| !has_unequipped(item_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn requirement_table_covers_all_18_first_and_31_second_classes_uniquely() {
        let mut pairs = HashSet::new();
        let mut first = 0usize;
        let mut second = 0usize;
        for req in TRANSFER_REQUIREMENTS {
            assert!(
                pairs.insert((req.parent_class_id, req.target_class_id)),
                "duplicate transfer edge {} -> {}",
                req.parent_class_id,
                req.target_class_id
            );
            match req.tier {
                1 => {
                    first += 1;
                    assert_eq!(req.min_level, 20);
                    assert_eq!(req.required_items.len(), 1);
                    assert_eq!(first_prof_proof_item(req.target_class_id), Some(req.required_items[0]));
                }
                2 => {
                    second += 1;
                    assert_eq!(req.min_level, 40);
                    assert_eq!(req.required_items.len(), 3);
                    let unique: HashSet<i32> = req.required_items.iter().copied().collect();
                    assert_eq!(unique.len(), 3, "duplicate mark on class {}", req.target_class_id);
                }
                other => panic!("unexpected tier {other}"),
            }
        }
        assert_eq!(first, 18);
        assert_eq!(second, 31);
        assert_eq!(FIRST_PROF_PROOF_ITEMS.len(), 18);
    }

    #[test]
    fn requirement_lookup_and_missing_items_enforce_exact_edges() {
        assert_eq!(
            requirement_for(25, 29).map(|r| r.required_items),
            Some(&[1235][..])
        );
        assert_eq!(
            requirement_for(15, 16).map(|r| r.required_items),
            Some(&[2721, 2734, 2820][..])
        );
        // Negative controls: wrong parent, cross-race, skipped tier.
        assert_eq!(requirement_for(25, 1), None);
        assert_eq!(requirement_for(0, 29), None);
        assert_eq!(requirement_for(0, 2), None);
        assert_eq!(requirement_for(16, 97), None);

        let req = requirement_for(15, 16).unwrap().required_items;
        assert_eq!(missing_items(req, |_| false), vec![2721, 2734, 2820]);
        assert_eq!(missing_items(req, |id| id == 2721 || id == 2820), vec![2734]);
        assert!(missing_items(req, |id| matches!(id, 2721 | 2734 | 2820)).is_empty());
    }
}
