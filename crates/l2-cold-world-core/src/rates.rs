#![forbid(unsafe_code)]

//! Canonical C4 progression rates, Deep Blue penalties, and drop/spoil rolling
//! matching `ProgressionRates.js` bit-for-bit.

use crate::rng::{js_round, ColdRng};
use l2_world_data::{DropGroup, DropItemEntry, ADENA_ITEM_ID};

pub const DEEP_BLUE_LEVEL_GAP: f64 = 9.0;
pub const DEEP_BLUE_PENALTY_PER_LEVEL: f64 = 9.0;
pub const DEEP_BLUE_CHANCE_DIVISOR: f64 = 3.0;
/// L2DropData.MAX_CHANCE is 1,000,000 in C4, whose post-rounding floor is 1.
pub const MIN_DEEP_BLUE_CHANCE: f64 = 0.0001;

/// Active progression rate multipliers (matching `ProgressionRates.profile()`).
#[derive(Debug, Clone, Copy)]
pub struct RateProfile {
    pub exp: f64,
    pub sp: f64,
    pub adena: f64,
    pub drop: f64,
    pub epic_drop: f64,
    pub spoil: f64,
}

impl Default for RateProfile {
    fn default() -> Self {
        Self {
            exp: 1.0,
            sp: 1.0,
            adena: 1.0,
            drop: 1.0,
            epic_drop: 1.0,
            spoil: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DeepBlueRule {
    pub active: bool,
    pub highest_level: f64,
    pub level_gap: f64,
    pub penalty_percent: f64,
    pub chance_multiplier: f64,
    pub minimum_chance: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct GroupRollOutcome {
    pub hit: bool,
    pub chance: f64,
    pub amount_multiplier: f64,
    pub item_rate: f64,
    pub rule: DeepBlueRule,
}

#[derive(Debug, Clone, Copy)]
pub struct SpoilItemPlan {
    pub min: u64,
    pub max: u64,
    pub guaranteed: u64,
    pub remainder: f64,
    pub expected_yield: f64,
}

#[inline]
fn non_neg_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        fallback
    }
}

#[inline]
fn positive_level(level: f64) -> f64 {
    if level.is_finite() && level > 0.0 {
        level
    } else {
        0.0
    }
}

#[inline]
fn deep_blue_level_gap(npc_level: f64, highest_level: f64) -> f64 {
    if npc_level.is_finite() && npc_level > 0.0 {
        highest_level - npc_level
    } else {
        0.0
    }
}

#[inline]
pub fn deep_blue_rule(npc_level: f64, killer_level: f64) -> DeepBlueRule {
    let highest_level = positive_level(killer_level);
    let level_gap = deep_blue_level_gap(npc_level, highest_level);
    if level_gap < DEEP_BLUE_LEVEL_GAP {
        return DeepBlueRule {
            active: false,
            highest_level,
            level_gap,
            penalty_percent: 0.0,
            chance_multiplier: 1.0,
            minimum_chance: 0.0,
        };
    }
    let penalty_percent = (level_gap - (DEEP_BLUE_LEVEL_GAP - 1.0)) * DEEP_BLUE_PENALTY_PER_LEVEL;
    DeepBlueRule {
        active: true,
        highest_level,
        level_gap,
        penalty_percent,
        chance_multiplier: ((100.0 - penalty_percent) / 100.0).max(0.0) / DEEP_BLUE_CHANCE_DIVISOR,
        minimum_chance: MIN_DEEP_BLUE_CHANCE,
    }
}

/// `ProgressionRates.deepBlueRule` highest attacker level: the JS rule takes
/// `levelGap = npcLevel - max(killerLevel, ...attackerLevels)` and ignores
/// missing, non-finite or non-positive levels. Callers that recorded attacker
/// levels on the NPC pass them here instead of using only the last-hit killer.
#[inline]
pub fn deep_blue_highest_level(killer_level: f64, attacker_levels: &[f64]) -> f64 {
    attacker_levels
        .iter()
        .fold(positive_level(killer_level), |highest, &level| {
            highest.max(positive_level(level))
        })
}

/// Exact `ProgressionRates.deepBlueRule({ npcLevel, killerLevel, attackerLevels })`:
/// the highest positive level across the killer and every recorded attacker
/// drives the level gap, penalty and chance multiplier.
#[inline]
pub fn deep_blue_rule_for_levels(
    npc_level: f64,
    killer_level: f64,
    attacker_levels: &[f64],
) -> DeepBlueRule {
    deep_blue_rule(
        npc_level,
        deep_blue_highest_level(killer_level, attacker_levels),
    )
}

#[inline]
pub fn group_rate(group: &DropGroup, is_spoil: bool, rates: &RateProfile) -> f64 {
    if !is_spoil && group.epic {
        return rates.epic_drop;
    }
    if group.has_adena {
        return rates.adena;
    }
    if is_spoil {
        rates.spoil
    } else {
        rates.drop
    }
}

#[inline]
pub fn amount_multiplier(overall: f64, rate: f64) -> f64 {
    let ov = if overall.is_finite() { overall } else { 0.0 };
    let scaled = ov.max(0.0) * non_neg_or(rate, 1.0);
    (scaled / 100.0).max(1.0)
}

#[inline]
pub fn drop_item_base_chance(group: &DropGroup, item: &DropItemEntry) -> f64 {
    let g = if group.overall.is_finite() {
        group.overall.max(0.0)
    } else {
        0.0
    };
    let c = if item.chance.is_finite() {
        item.chance.max(0.0)
    } else {
        0.0
    };
    g * c / 100.0
}

#[inline]
pub fn drop_item_selection_weight(group: &DropGroup, item: &DropItemEntry, rate: f64) -> f64 {
    (drop_item_base_chance(group, item) * non_neg_or(rate, 1.0)).min(100.0)
}

/// Analytical expected conditional drop amount (`ProgressionRates.expectedDropAmount`).
#[inline]
pub fn expected_drop_amount(group: &DropGroup, item: &DropItemEntry, rate: f64) -> f64 {
    let min = item.min as f64;
    let max = (item.max as f64).max(min);
    let scaled = (drop_item_base_chance(group, item) * non_neg_or(rate, 1.0)).max(100.0);
    (scaled / 100.0) * (min + max) / 2.0
}

/// Analytical group landing chance in percent `0.0..=100.0` (exact `rewardGroupRoll(...).chance`).
#[inline]
pub fn reward_group_chance(
    group: &DropGroup,
    is_spoil: bool,
    npc_level: f64,
    killer_level: f64,
    rates: &RateProfile,
) -> f64 {
    let rule = deep_blue_rule(npc_level, killer_level);
    let mut rate = group_rate(group, is_spoil, rates);
    if rule.active {
        rate *= rule.chance_multiplier;
        if group.has_adena {
            rate = if rates.drop > 0.0 {
                rate / rates.drop
            } else {
                0.0
            };
        }
    }
    let ov = if group.overall.is_finite() {
        group.overall.max(0.0)
    } else {
        0.0
    };
    let scaled = ov * non_neg_or(rate, 1.0);
    scaled.max(rule.minimum_chance.max(0.0)).min(100.0)
}

pub fn reward_group_roll<R: ColdRng>(
    group: &DropGroup,
    is_spoil: bool,
    npc_level: f64,
    killer_level: f64,
    rates: &RateProfile,
    rng: &mut R,
) -> GroupRollOutcome {
    let rule = deep_blue_rule(npc_level, killer_level);
    let base_rate = group_rate(group, is_spoil, rates);
    let mut rate = base_rate;

    if rule.active {
        rate *= rule.chance_multiplier;
        // C4 divides deep-blue Adena by RateDropItems before applying RateDropAdena.
        if group.has_adena {
            rate = if rates.drop > 0.0 {
                rate / rates.drop
            } else {
                0.0
            };
        }
    }

    let ov = if group.overall.is_finite() {
        group.overall.max(0.0)
    } else {
        0.0
    };
    let scaled = ov * non_neg_or(rate, 1.0);
    let min_ch = rule.minimum_chance.max(0.0);
    let chance = scaled.max(min_ch).min(100.0);
    let hit = chance > 0.0 && rng.next_f64() * 100.0 <= chance;

    let amount_rate = if rule.active && !is_spoil {
        base_rate
    } else {
        rate
    };
    GroupRollOutcome {
        hit,
        chance,
        amount_multiplier: amount_multiplier(group.overall, amount_rate),
        item_rate: base_rate,
        rule,
    }
}

/// Select an item index from `group.items` by weighted chance (exact `ProgressionRates.selectDropItem`).
pub fn select_drop_item<R: ColdRng>(
    group: &DropGroup,
    item_rate: f64,
    rng: &mut R,
) -> Option<usize> {
    let mut total = 0.0_f64;
    let mut last_positive: Option<usize> = None;
    for (idx, item) in group.items.iter().enumerate() {
        let w = drop_item_selection_weight(group, item, item_rate);
        if w > 0.0 {
            total += w;
            last_positive = Some(idx);
        }
    }
    if !(total > 0.0) {
        return None;
    }
    let roll = rng.next_f64() * total;
    let mut partition = 0.0_f64;
    for (idx, item) in group.items.iter().enumerate() {
        let w = drop_item_selection_weight(group, item, item_rate);
        if w > 0.0 {
            partition += w;
            if roll < partition {
                return Some(idx);
            }
        }
    }
    last_positive
}

/// Roll drop item quantity (exact `ProgressionRates.rollDropAmount` draw order).
pub fn roll_drop_amount<R: ColdRng>(
    group: &DropGroup,
    item: &DropItemEntry,
    item_rate: f64,
    rng: &mut R,
) -> u64 {
    let min = item.min as u64;
    let max = (item.max as u64).max(min);
    let scaled_chance = (drop_item_base_chance(group, item) * non_neg_or(item_rate, 1.0)).max(100.0);
    let guaranteed = (scaled_chance / 100.0).floor() as u64;
    let remainder = scaled_chance - (guaranteed as f64) * 100.0;
    let repeats = guaranteed + u64::from(rng.next_f64() * 100.0 < remainder);
    let mut amount = 0_u64;
    for _ in 0..repeats {
        if min == max {
            amount = amount.saturating_add(min);
        } else {
            let span = (max - min + 1) as f64;
            let draw = (rng.next_f64() * span).floor();
            let add = if draw.is_finite() && draw >= 0.0 {
                min.saturating_add(draw as u64)
            } else {
                min
            };
            amount = amount.saturating_add(add);
        }
    }
    amount.max(1)
}

#[inline]
pub fn spoil_item_plan(
    group: &DropGroup,
    item: &DropItemEntry,
    npc_level: f64,
    killer_level: f64,
    rates: &RateProfile,
) -> SpoilItemPlan {
    let rule = deep_blue_rule(npc_level, killer_level);
    let base_rate = group_rate(group, true, rates);
    let mut rate = base_rate;
    if rule.active {
        rate *= rule.chance_multiplier;
        if item.item_id == ADENA_ITEM_ID {
            rate = if rates.drop > 0.0 {
                rate / rates.drop
            } else {
                0.0
            };
        }
    }
    let base_chance = drop_item_base_chance(group, item);
    let scaled = if base_rate > 0.0 && base_chance > 0.0 {
        MIN_DEEP_BLUE_CHANCE.max(js_round(base_chance * rate * 10000.0) / 10000.0)
    } else {
        0.0
    };
    let guaranteed = (scaled / 100.0).floor() as u64;
    let remainder = scaled - (guaranteed as f64) * 100.0;
    let min = (item.min as u64).max(1);
    let max = (item.max as u64).max(min);
    SpoilItemPlan {
        min,
        max,
        guaranteed,
        remainder,
        expected_yield: scaled / 100.0 * ((min + max) as f64) / 2.0,
    }
}

/// Roll independent spoil rows for a group (exact `ProgressionRates.rollSpoilGroup` draw order).
pub fn roll_spoil_group<R: ColdRng>(
    group: &DropGroup,
    npc_level: f64,
    killer_level: f64,
    rates: &RateProfile,
    rng: &mut R,
    out: &mut Vec<(usize, u64)>,
) {
    for (idx, item) in group.items.iter().enumerate() {
        let plan = spoil_item_plan(group, item, npc_level, killer_level, rates);
        let draw = |low: u64, high: u64, r: &mut R| -> u64 {
            if low == high {
                low
            } else {
                let span = (high - low + 1) as f64;
                let v = (r.next_f64() * span).floor();
                if v.is_finite() && v >= 0.0 {
                    low.saturating_add(v as u64)
                } else {
                    low
                }
            }
        };
        let mut amount = if plan.guaranteed > 0 {
            draw(
                plan.min.saturating_mul(plan.guaranteed),
                plan.max.saturating_mul(plan.guaranteed),
                rng,
            )
        } else {
            0
        };
        if rng.next_f64() * 100.0 < plan.remainder {
            amount = amount.saturating_add(draw(plan.min, plan.max, rng));
        }
        if amount > 0 {
            out.push((idx, amount));
        }
    }
}
