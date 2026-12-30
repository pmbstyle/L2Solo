#![forbid(unsafe_code)]
//! Pure-safe Chronicle 4 Soul Crystal absorption rules (`Q350` Enhance Your Weapon, skill `2096`).
//!
//! Tracks the Red (`4629..=4639`, `5577`, `5580`, `5908`), Green (`4640..=4650`, `5578`, `5581`, `5911`),
//! and Blue (`4651..=4661`, `5579`, `5582`, `5914`) crystal stage chains (0..=13), the 109 eligible
//! Chronicle 4 monsters and bosses, and deterministic absorption outcomes.

/// Skill ID for the Soul Crystal active item skill (`drainSoul`).
pub const SKILL_DRAIN_SOUL: i32 = 2096;

/// Chronicle 4 `SystemMessageId` constants for Soul Crystal absorption.
pub const SYSMSG_SOUL_CRYSTAL_ABSORBED: i32 = 974;
pub const SYSMSG_SOUL_CRYSTAL_UNABLE: i32 = 975;
pub const SYSMSG_SOUL_CRYSTAL_BROKEN: i32 = 976;
pub const SYSMSG_SOUL_CRYSTAL_RESONATED: i32 = 977;
pub const SYSMSG_SOUL_CRYSTAL_REFUSED: i32 = 978;

/// Red Soul Crystal item IDs indexed by stage (`0..=13`).
pub const RED_CRYSTALS: [i32; 14] = [
    4629, 4630, 4631, 4632, 4633, 4634, 4635, 4636, 4637, 4638, 4639, 5577, 5580, 5908,
];
/// Green Soul Crystal item IDs indexed by stage (`0..=13`).
pub const GREEN_CRYSTALS: [i32; 14] = [
    4640, 4641, 4642, 4643, 4644, 4645, 4646, 4647, 4648, 4649, 4650, 5578, 5581, 5911,
];
/// Blue Soul Crystal item IDs indexed by stage (`0..=13`).
pub const BLUE_CRYSTALS: [i32; 14] = [
    4651, 4652, 4653, 4654, 4655, 4656, 4657, 4658, 4659, 4660, 4661, 5579, 5582, 5914,
];

/// All 109 Chronicle 4 monsters and bosses eligible for Soul Crystal absorption.
pub const SOUL_CRYSTAL_MOBS: &[i32] = &[
    583, 584, 585, 586, 587, 588, 625, 626, 627, 628, 629, 636, 637, 638, 639, 640, 641, 642,
    646, 647, 648, 649, 650, 674, 761, 762, 767, 768, 769, 770, 793, 794, 795, 796, 797, 798,
    799, 800, 801, 802, 803, 821, 823, 826, 827, 828, 829, 830, 831, 838, 839, 840, 841, 842,
    843, 844, 845, 846, 847, 848, 849, 860, 986, 987, 988, 994, 995, 1006, 1007, 1008, 1009,
    1010, 1062, 1063, 1064, 1065, 1066, 1067, 1068, 1069, 1070, 1071, 1072, 1611, 1612, 1614,
    1615, 1617, 1618, 1620, 1621, 1623, 1624, 1626, 1627, 1629, 1630, 1632, 1633, 1635, 1636,
    10283, 10286, 10319, 10338, 12211, 12372, 12374, 12899,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrystalColor {
    Red,
    Green,
    Blue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoulCrystalInfo {
    pub color: CrystalColor,
    pub stage: u8,
    pub item_id: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoulCrystalTargetRule {
    /// Normal hunting monsters: absorb stages up to `max_stage` (last-hitter only).
    Normal { max_stage: u8, chance_pct: u32, break_pct: u32 },
    /// Raid / Grand bosses: absorb stages inside `min_stage..=max_stage` (party/last-hit eligible).
    Boss { min_stage: u8, max_stage: u8, chance_pct: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoulCrystalOutcome {
    /// Crystal advanced from `old_item_id` to `new_item_id`.
    Upgraded { old_item_id: i32, new_item_id: i32, sysmsg_id: i32 },
    /// Crystal shattered (`old_item_id` consumed).
    Broken { old_item_id: i32, sysmsg_id: i32 },
    /// Target refused absorption (failed chance roll or ineligible stage).
    Refused { sysmsg_id: i32 },
    /// Multiple Soul Crystals resonated in the player's inventory (no upgrade).
    Resonated { sysmsg_id: i32 },
    /// Monster cannot yield souls or player carried no crystal.
    Unable { sysmsg_id: i32 },
}

/// Resolves a Soul Crystal item ID to its color and stage (`0..=13`).
pub fn lookup_soul_crystal(item_id: i32) -> Option<SoulCrystalInfo> {
    for (color, table) in [
        (CrystalColor::Red, &RED_CRYSTALS),
        (CrystalColor::Green, &GREEN_CRYSTALS),
        (CrystalColor::Blue, &BLUE_CRYSTALS),
    ] {
        if let Some(idx) = table.iter().position(|&id| id == item_id) {
            return Some(SoulCrystalInfo {
                color,
                stage: idx as u8,
                item_id,
            });
        }
    }
    None
}

/// Returns the item ID for `(color, stage)` if `stage <= 13`.
pub fn soul_crystal_item_id(color: CrystalColor, stage: u8) -> Option<i32> {
    let idx = usize::from(stage);
    match color {
        CrystalColor::Red => RED_CRYSTALS.get(idx).copied(),
        CrystalColor::Green => GREEN_CRYSTALS.get(idx).copied(),
        CrystalColor::Blue => BLUE_CRYSTALS.get(idx).copied(),
    }
}

/// Returns the C4 absorption rule for an NPC template ID, or `None` if ineligible.
pub fn soul_crystal_rule(npc_id: i32) -> Option<SoulCrystalTargetRule> {
    match npc_id {
        // Timak Orcs (stages 0 -> 5)
        583..=588 | 767..=770 => Some(SoulCrystalTargetRule::Normal {
            max_stage: 4,
            chance_pct: 33,
            break_pct: 10,
        }),
        // Forest of Mirrors ghosts / Harit Lizardmen / Doom Knights / Blade Stakatos (0 -> 7)
        636..=642 | 646..=650 | 674 | 793..=803 => Some(SoulCrystalTargetRule::Normal {
            max_stage: 6,
            chance_pct: 25,
            break_pct: 10,
        }),
        // Lair / Garden / Tower / Devil's Isle / Angels (0 -> 10)
        625..=629
        | 761..=762
        | 821
        | 823
        | 826..=831
        | 838..=849
        | 860
        | 986..=988
        | 994..=995
        | 1006..=1010
        | 1062..=1072
        | 1611..=1612
        | 1614..=1615
        | 1617..=1618
        | 1620..=1621
        | 1623..=1624
        | 1626..=1627
        | 1629..=1630
        | 1632..=1633
        | 1635..=1636 => Some(SoulCrystalTargetRule::Normal {
            max_stage: 9,
            chance_pct: 18,
            break_pct: 10,
        }),
        // Raid / Grand Bosses:
        // Anakazel (Lv78 Rift) / Amber: 10 -> 12
        10319 | 10338 => Some(SoulCrystalTargetRule::Boss {
            min_stage: 10,
            max_stage: 11,
            chance_pct: 100,
        }),
        // Zaken (12374): 10 -> 12
        12374 => Some(SoulCrystalTargetRule::Boss {
            min_stage: 10,
            max_stage: 11,
            chance_pct: 100,
        }),
        // Lilith (10283), Anakim (10286), Baium (12372): 10 -> 12
        10283 | 10286 | 12372 => Some(SoulCrystalTargetRule::Boss {
            min_stage: 10,
            max_stage: 11,
            chance_pct: 100,
        }),
        // Antharas (12211), Valakas (12899): 10 -> 13
        12211 | 12899 => Some(SoulCrystalTargetRule::Boss {
            min_stage: 10,
            max_stage: 12,
            chance_pct: 100,
        }),
        _ => None,
    }
}

/// Returns `true` when `npc_id` is in the 109-mob C4 Soul Crystal table.
#[inline]
pub fn is_soul_crystal_mob(npc_id: i32) -> bool {
    soul_crystal_rule(npc_id).is_some()
}

/// Resolves Soul Crystal absorption from a player's carried crystal `(item_id, count)` pairs
/// when `npc_id` dies (or is absorbed via skill `2096` at low HP / kill).
///
/// Enforces C4 single-crystal resonance: carrying more than one Soul Crystal item triggers
/// [`SoulCrystalOutcome::Resonated`] without consuming or upgrading any crystal.
pub fn resolve_soul_crystal_absorption(
    npc_id: i32,
    carried_crystals: &[(i32, i64)],
    roll_0_to_100: f64,
) -> SoulCrystalOutcome {
    let Some(rule) = soul_crystal_rule(npc_id) else {
        return SoulCrystalOutcome::Unable {
            sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE,
        };
    };
    let mut total_count: i64 = 0;
    let mut chosen: Option<SoulCrystalInfo> = None;
    for &(item_id, count) in carried_crystals {
        if count <= 0 {
            continue;
        }
        if let Some(info) = lookup_soul_crystal(item_id) {
            total_count = total_count.saturating_add(count);
            if chosen.is_none() {
                chosen = Some(info);
            }
        }
    }
    if total_count == 0 {
        return SoulCrystalOutcome::Unable {
            sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE,
        };
    }
    if total_count > 1 {
        return SoulCrystalOutcome::Resonated {
            sysmsg_id: SYSMSG_SOUL_CRYSTAL_RESONATED,
        };
    }
    let Some(crystal) = chosen else {
        return SoulCrystalOutcome::Unable {
            sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE,
        };
    };
    let next_stage = crystal.stage.saturating_add(1);
    let Some(next_item_id) = soul_crystal_item_id(crystal.color, next_stage) else {
        return SoulCrystalOutcome::Refused {
            sysmsg_id: SYSMSG_SOUL_CRYSTAL_REFUSED,
        };
    };
    let roll = if roll_0_to_100.is_finite() {
        roll_0_to_100.clamp(0.0, 99.999_999)
    } else {
        99.999_999
    };
    match rule {
        SoulCrystalTargetRule::Normal {
            max_stage,
            chance_pct,
            break_pct,
        } => {
            if crystal.stage > max_stage {
                return SoulCrystalOutcome::Refused {
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_REFUSED,
                };
            }
            if roll < f64::from(chance_pct) {
                SoulCrystalOutcome::Upgraded {
                    old_item_id: crystal.item_id,
                    new_item_id: next_item_id,
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_ABSORBED,
                }
            } else if roll < f64::from(chance_pct.saturating_add(break_pct)) {
                SoulCrystalOutcome::Broken {
                    old_item_id: crystal.item_id,
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_BROKEN,
                }
            } else {
                SoulCrystalOutcome::Refused {
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_REFUSED,
                }
            }
        }
        SoulCrystalTargetRule::Boss {
            min_stage,
            max_stage,
            chance_pct,
        } => {
            if crystal.stage < min_stage || crystal.stage > max_stage {
                return SoulCrystalOutcome::Refused {
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_REFUSED,
                };
            }
            if roll < f64::from(chance_pct) {
                SoulCrystalOutcome::Upgraded {
                    old_item_id: crystal.item_id,
                    new_item_id: next_item_id,
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_ABSORBED,
                }
            } else {
                SoulCrystalOutcome::Refused {
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_REFUSED,
                }
            }
        }
    }
}

/// Returns `true` when `npc_hp_ratio` qualifies for Soul Crystal drain-skill priming (`<= 50%` HP).
#[inline]
pub fn is_soul_crystal_priming_hp(hp: f64, max_hp: f64) -> bool {
    hp.is_finite() && max_hp.is_finite() && max_hp > 0.0 && hp > 0.0 && hp * 2.0 <= max_hp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soul_crystal_catalog_has_109_unique_mobs_and_all_42_crystals() {
        assert_eq!(SOUL_CRYSTAL_MOBS.len(), 109);
        let mut sorted = SOUL_CRYSTAL_MOBS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 109);
        for &id in SOUL_CRYSTAL_MOBS {
            assert!(is_soul_crystal_mob(id), "mob {id} must have a rule");
        }
        assert!(!is_soul_crystal_mob(1));
        for stage in 0..=13u8 {
            for color in [CrystalColor::Red, CrystalColor::Green, CrystalColor::Blue] {
                let iid = soul_crystal_item_id(color, stage).unwrap();
                let info = lookup_soul_crystal(iid).unwrap();
                assert_eq!((info.color, info.stage), (color, stage));
            }
        }
    }

    #[test]
    fn absorption_resolves_upgrade_break_refuse_resonance_and_boss_bounds() {
        // Normal mob 588 upgrades 0 -> 1 on roll < 33, breaks on [33, 43), refuses on >= 43.
        assert_eq!(
            resolve_soul_crystal_absorption(588, &[(4629, 1)], 10.0),
            SoulCrystalOutcome::Upgraded {
                old_item_id: 4629,
                new_item_id: 4630,
                sysmsg_id: SYSMSG_SOUL_CRYSTAL_ABSORBED,
            }
        );
        assert_eq!(
            resolve_soul_crystal_absorption(588, &[(4629, 1)], 35.0),
            SoulCrystalOutcome::Broken {
                old_item_id: 4629,
                sysmsg_id: SYSMSG_SOUL_CRYSTAL_BROKEN,
            }
        );
        assert_eq!(
            resolve_soul_crystal_absorption(588, &[(4629, 1)], 80.0),
            SoulCrystalOutcome::Refused {
                sysmsg_id: SYSMSG_SOUL_CRYSTAL_REFUSED,
            }
        );
        // Resonance when carrying >1 crystal.
        assert_eq!(
            resolve_soul_crystal_absorption(588, &[(4629, 1), (4640, 1)], 0.0),
            SoulCrystalOutcome::Resonated {
                sysmsg_id: SYSMSG_SOUL_CRYSTAL_RESONATED,
            }
        );
        // Boss 12372 upgrades 10 (4639) -> 11 (5577) and refuses stage 0 (4629).
        assert_eq!(
            resolve_soul_crystal_absorption(12372, &[(4639, 1)], 0.0),
            SoulCrystalOutcome::Upgraded {
                old_item_id: 4639,
                new_item_id: 5577,
                sysmsg_id: SYSMSG_SOUL_CRYSTAL_ABSORBED,
            }
        );
        assert_eq!(
            resolve_soul_crystal_absorption(12372, &[(4629, 1)], 0.0),
            SoulCrystalOutcome::Refused {
                sysmsg_id: SYSMSG_SOUL_CRYSTAL_REFUSED,
            }
        );
        // Lilith (10283), Anakim (10286), Baium (12372) cap at stage 12: upgrade 11 (5577) -> 12 (5580), refuse 12 (5580).
        for boss_id in [10283, 10286, 12372] {
            assert_eq!(
                resolve_soul_crystal_absorption(boss_id, &[(5577, 1)], 0.0),
                SoulCrystalOutcome::Upgraded {
                    old_item_id: 5577,
                    new_item_id: 5580,
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_ABSORBED,
                }
            );
            assert_eq!(
                resolve_soul_crystal_absorption(boss_id, &[(5580, 1)], 0.0),
                SoulCrystalOutcome::Refused {
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_REFUSED,
                }
            );
        }
        // Antharas (12211) and Valakas (12899) upgrade stage 12 (5580) -> stage 13 (5908).
        for boss_id in [12211, 12899] {
            assert_eq!(
                resolve_soul_crystal_absorption(boss_id, &[(5580, 1)], 0.0),
                SoulCrystalOutcome::Upgraded {
                    old_item_id: 5580,
                    new_item_id: 5908,
                    sysmsg_id: SYSMSG_SOUL_CRYSTAL_ABSORBED,
                }
            );
        }
        // Non-eligible mob returns Unable.
        assert_eq!(
            resolve_soul_crystal_absorption(12001, &[(4629, 1)], 0.0),
            SoulCrystalOutcome::Unable {
                sysmsg_id: SYSMSG_SOUL_CRYSTAL_UNABLE,
            }
        );
        // Confirm NA C4 656 system message IDs match each outcome semantics.
        assert_eq!(SYSMSG_SOUL_CRYSTAL_ABSORBED, 974);
        assert_eq!(SYSMSG_SOUL_CRYSTAL_UNABLE, 975);
        assert_eq!(SYSMSG_SOUL_CRYSTAL_BROKEN, 976);
        assert_eq!(SYSMSG_SOUL_CRYSTAL_RESONATED, 977);
        assert_eq!(SYSMSG_SOUL_CRYSTAL_REFUSED, 978);

        // Priming HP threshold (<= 50% and alive).
        assert!(is_soul_crystal_priming_hp(500.0, 1000.0));
        assert!(!is_soul_crystal_priming_hp(501.0, 1000.0));
        assert!(!is_soul_crystal_priming_hp(0.0, 1000.0));
    }
}
