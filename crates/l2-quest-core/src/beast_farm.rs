#![forbid(unsafe_code)]
//! Pure-safe Chronicle 4 Beast Farm growth-stage catalog and spice evolution rules
//! (`Q20` Bring Up with Love, `Q631` Delicious Top Choice Meat, skills `2188`/`2189`).

/// Golden Spice skill ID (`item 6643`).
pub const SKILL_GOLDEN_SPICE: i32 = 2188;
/// Crystal Spice skill ID (`item 6644`).
pub const SKILL_CRYSTAL_SPICE: i32 = 2189;
/// Golden Spice consumable item ID.
pub const ITEM_GOLDEN_SPICE: i32 = 6643;
/// Crystal Spice consumable item ID.
pub const ITEM_CRYSTAL_SPICE: i32 = 6644;

/// All 24 stage-3 (elder) Beast Farm growth-stage NPC template IDs:
/// - Kookaburra: `1460..=1467`
/// - Buffalo: `1479..=1486`
/// - Cougar: `1498..=1505`
pub const BEAST_FARM_ELDER_TEMPLATES: &[i32] = &[
    1460, 1461, 1462, 1463, 1464, 1465, 1466, 1467,
    1479, 1480, 1481, 1482, 1483, 1484, 1485, 1486,
    1498, 1499, 1500, 1501, 1502, 1503, 1504, 1505,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpiceKind {
    Golden,
    Crystal,
}

impl SpiceKind {
    pub fn from_skill_id(skill_id: i32) -> Option<Self> {
        match skill_id {
            SKILL_GOLDEN_SPICE => Some(Self::Golden),
            SKILL_CRYSTAL_SPICE => Some(Self::Crystal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeastSpecies {
    pub young_id: i32,
    pub ferocious_war_id: i32,
    pub ferocious_wiz_id: i32,
    pub tamed_war_id: i32,
    pub tamed_wiz_id: i32,
}

pub const BEAST_SPECIES: [BeastSpecies; 3] = [
    // Alpen Kookaburra
    BeastSpecies {
        young_id: 1451,
        ferocious_war_id: 1468,
        ferocious_wiz_id: 1469,
        tamed_war_id: 12783,
        tamed_wiz_id: 12784,
    },
    // Alpen Buffalo
    BeastSpecies {
        young_id: 1470,
        ferocious_war_id: 1487,
        ferocious_wiz_id: 1488,
        tamed_war_id: 12785,
        tamed_wiz_id: 12786,
    },
    // Alpen Cougar
    BeastSpecies {
        young_id: 1489,
        ferocious_war_id: 1506,
        ferocious_wiz_id: 1507,
        tamed_war_id: 12787,
        tamed_wiz_id: 12788,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeastEvolution {
    /// Beast evolves into `next_npc_id` (`tamed = true` when fully tamed).
    Evolve { next_npc_id: i32, tamed: bool },
    /// Beast stays at its current stage (feed roll did not advance).
    Unchanged,
    /// Target NPC is not a feedable Beast Farm template.
    NotFeedable,
}

/// Resolves one Golden/Crystal Spice feeding attempt against `npc_id`.
///
/// Stage progression:
/// - Stage 1 (`young_id`): advances to Stage 2 (`+1..=+4` Golden, `+5..=+8` Crystal).
/// - Stage 2 (`+1..=+8`): advances to Stage 3 elder (`+9..=+16`, matching `BEAST_FARM_ELDER_TEMPLATES`).
/// - Stage 3 (`+9..=+16`): on roll `< 0.50` becomes Tamed (`12783..=12788`), otherwise ferocious (`+17/+18`).
pub fn resolve_beast_feed(
    npc_id: i32,
    spice: SpiceKind,
    variant_roll_0_to_1: f64,
    tame_roll_0_to_1: f64,
) -> BeastEvolution {
    let vr = if variant_roll_0_to_1.is_finite() {
        variant_roll_0_to_1.clamp(0.0, 0.999_999)
    } else {
        0.0
    };
    let tr = if tame_roll_0_to_1.is_finite() {
        tame_roll_0_to_1.clamp(0.0, 0.999_999)
    } else {
        0.999_999
    };
    for sp in &BEAST_SPECIES {
        let base = sp.young_id;
        if npc_id == base {
            // Stage 1 -> Stage 2: 4 variants per spice (war_1, wiz_1, war_2, wiz_2)
            let slot = (vr * 4.0) as i32;
            let offset = match spice {
                SpiceKind::Golden => 1 + slot,
                SpiceKind::Crystal => 5 + slot,
            };
            return BeastEvolution::Evolve {
                next_npc_id: base + offset,
                tamed: false,
            };
        }
        if (base + 1..=base + 8).contains(&npc_id) {
            // Stage 2 -> Stage 3 elder: keep war/wiz parity, select variant 1/2 by roll, spice selects a/i.
            let is_wiz = ((npc_id - (base + 1)) % 2) == 1;
            let variant_two = vr >= 0.5;
            let group_offset = match spice {
                SpiceKind::Golden => 9,
                SpiceKind::Crystal => 13,
            };
            let local = i32::from(is_wiz) + if variant_two { 2 } else { 0 };
            return BeastEvolution::Evolve {
                next_npc_id: base + group_offset + local,
                tamed: false,
            };
        }
        if (base + 9..=base + 16).contains(&npc_id) {
            // Stage 3 elder -> Tamed or Ferocious Stage 4.
            let is_wiz = ((npc_id - (base + 9)) % 2) == 1;
            if tr < 0.5 {
                return BeastEvolution::Evolve {
                    next_npc_id: if is_wiz { sp.tamed_wiz_id } else { sp.tamed_war_id },
                    tamed: true,
                };
            }
            return BeastEvolution::Evolve {
                next_npc_id: if is_wiz { sp.ferocious_wiz_id } else { sp.ferocious_war_id },
                tamed: false,
            };
        }
    }
    BeastEvolution::NotFeedable
}

/// Returns `true` when `npc_id` is one of the 24 Beast Farm elder templates.
#[inline]
pub fn is_beast_farm_elder(npc_id: i32) -> bool {
    BEAST_FARM_ELDER_TEMPLATES.contains(&npc_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beast_farm_templates_cover_all_24_elders_and_spice_evolutions() {
        assert_eq!(BEAST_FARM_ELDER_TEMPLATES.len(), 24);
        assert_eq!(SpiceKind::from_skill_id(2188), Some(SpiceKind::Golden));
        assert_eq!(SpiceKind::from_skill_id(2189), Some(SpiceKind::Crystal));
        assert_eq!(SpiceKind::from_skill_id(2096), None);

        // Young Kookaburra 1451 -> Stage 2 Golden war_a1 (1452) -> Stage 3 elder (1460) -> Tamed (12783) / Ferocious (1468).
        assert_eq!(
            resolve_beast_feed(1451, SpiceKind::Golden, 0.0, 0.0),
            BeastEvolution::Evolve { next_npc_id: 1452, tamed: false }
        );
        assert_eq!(
            resolve_beast_feed(1451, SpiceKind::Crystal, 0.26, 0.0),
            BeastEvolution::Evolve { next_npc_id: 1457, tamed: false }
        );
        assert_eq!(
            resolve_beast_feed(1452, SpiceKind::Golden, 0.1, 0.0),
            BeastEvolution::Evolve { next_npc_id: 1460, tamed: false }
        );
        assert_eq!(
            resolve_beast_feed(1457, SpiceKind::Crystal, 0.9, 0.0),
            BeastEvolution::Evolve { next_npc_id: 1467, tamed: false }
        );
        assert!(is_beast_farm_elder(1460) && is_beast_farm_elder(1486) && is_beast_farm_elder(1505));
        assert!(!is_beast_farm_elder(1451));
        assert_eq!(
            resolve_beast_feed(1460, SpiceKind::Golden, 0.0, 0.2),
            BeastEvolution::Evolve { next_npc_id: 12783, tamed: true }
        );
        assert_eq!(
            resolve_beast_feed(1461, SpiceKind::Crystal, 0.0, 0.8),
            BeastEvolution::Evolve { next_npc_id: 1469, tamed: false }
        );
        assert_eq!(resolve_beast_feed(12001, SpiceKind::Golden, 0.0, 0.0), BeastEvolution::NotFeedable);
    }
}
