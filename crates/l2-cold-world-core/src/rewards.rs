#![forbid(unsafe_code)]

//! Cold kill progression, drop, and spoil resolution over process-shared
//! `StaticWorldData`, matching `BackgroundDropResolver.js`, `ColdKillRewards.js`,
//! `MobExperience.js`, and `OverhitReward.js` bit-for-bit.

use crate::rates::{
    drop_item_selection_weight, expected_drop_amount, group_rate, reward_group_chance,
    reward_group_roll, roll_drop_amount, roll_spoil_group, select_drop_item, spoil_item_plan,
    RateProfile,
};
use crate::rng::{js_round, ColdRng};
use l2_c4_rules_core::npc_buy_price;
use l2_world_data::{StaticWorldData, ADENA_ITEM_ID, NO_REWARD_ORDINAL};
use std::collections::HashSet;

pub const OVERHIT_MAX_BONUS_RATIO: f64 = 0.25;
/// Radius of the C4 ground-drop scatter circle around a corpse.
pub const DROP_SCATTER_RADIUS: f64 = 50.0;
/// Maximum rounded Manhattan-to-Euclidean radius allowed for a scattered drop.
pub const DROP_SCATTER_MAX_ROUNDED_RADIUS: f64 = 50.75;
const SEAL_STONE_IDS: [u32; 3] = [6360, 6361, 6362];
const SEAL_STONE_VALUES: [f64; 3] = [3.0, 5.0, 10.0];

/// RNG draw order for `scatter_drop_point` (`drop.ground_scatter_and_instances`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropScatterOrder {
    /// Native server order: angle first (`roll1`), then radius (`roll2`).
    NativeAngleRadius,
    /// Pre-cutover JS order: radius first (`roll1`), then angle (`roll2`).
    JsRadiusAngle,
}

/// Output of `scatter_drop_point`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DropScatterOutcome {
    pub dx: i32,
    pub dy: i32,
    pub x: i32,
    pub y: i32,
    pub dist_sq: i64,
    pub within_radius: bool,
}

/// Scatters a ground drop inside the 50-unit circle (`drop.ground_scatter_and_instances`).
#[inline]
pub fn scatter_drop_point(
    x: i32,
    y: i32,
    roll1: f64,
    roll2: f64,
    order: DropScatterOrder,
) -> DropScatterOutcome {
    let r1 = if roll1.is_finite() {
        roll1.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let r2 = if roll2.is_finite() {
        roll2.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (radius_roll, angle_roll) = match order {
        DropScatterOrder::NativeAngleRadius => (r2, r1),
        DropScatterOrder::JsRadiusAngle => (r1, r2),
    };
    let r = DROP_SCATTER_RADIUS * radius_roll.sqrt();
    let theta = angle_roll * std::f64::consts::TAU;
    let dx = js_round(r * theta.cos()) as i32;
    let dy = js_round(r * theta.sin()) as i32;
    let dist_sq = i64::from(dx) * i64::from(dx) + i64::from(dy) * i64::from(dy);
    let within_radius = f64::from(dx).hypot(f64::from(dy)) <= DROP_SCATTER_MAX_ROUNDED_RADIUS;
    DropScatterOutcome {
        dx,
        dy,
        x: x.saturating_add(dx),
        y: y.saturating_add(dy),
        dist_sq,
        within_radius,
    }
}

/// Returns `(instances, instance_amount)` for spawning a rolled drop.
#[inline]
pub fn drop_instance_plan(stackable: bool, amount: u64) -> (u64, u64) {
    if amount == 0 {
        (0, 0)
    } else if stackable {
        (1, amount)
    } else {
        (amount, 1)
    }
}

/// Whether a corpse rolls rewards (`drop.ground_scatter_and_instances`).
#[inline]
pub fn should_roll_corpse_rewards(attackable: bool, already_rolled: bool) -> bool {
    attackable && !already_rolled
}

#[derive(Debug, Clone)]
pub struct SpotRewardInput<'a> {
    pub avg_level: f64,
    pub fallback_exp: f64,
    pub fallback_sp: f64,
    pub adena_min: f64,
    pub adena_max: f64,
    /// `(npc_self_id, count)` entries from `spot.npcEntries` or `spot.npcSelfIds`.
    pub npc_entries: &'a [(u32, f64)],
    /// Lowercased, trimmed, non-empty `spot.npcNames`.
    pub npc_names_lower: &'a [String],
}

#[derive(Debug, Clone, Copy)]
pub struct FightProgression {
    pub exact: bool,
    pub exp: f64,
    pub sp: f64,
}

#[derive(Debug, Clone)]
pub struct RolledItemSnapshot {
    pub self_id: u32,
    pub name: String,
    pub amount: u64,
    pub kind: String,
    pub stackable: bool,
    pub rank: String,
    pub source_mob_level: f64,
}

#[derive(Debug, Clone)]
pub struct FightRewardRoll {
    pub adena: u64,
    pub items: Vec<RolledItemSnapshot>,
}

#[derive(Debug, Clone, Copy)]
pub struct OverhitInput {
    pub eligible: bool,
    pub overhit_damage: f64,
    pub target_max_hp: f64,
}

impl OverhitInput {
    /// No overhit context: the kill is valued as an ordinary hit.
    #[inline]
    pub const fn none() -> Self {
        Self {
            eligible: false,
            overhit_damage: 0.0,
            target_max_hp: 0.0,
        }
    }
}

impl Default for OverhitInput {
    #[inline]
    fn default() -> Self {
        Self::none()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct OverhitOutcome {
    pub eligible: bool,
    pub base_exp: f64,
    pub bonus_ratio: f64,
    pub bonus_exp: f64,
    pub adjusted_exp: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct ColdKillSpec {
    pub npc_self_id: u32,
    pub overhit: OverhitInput,
}

#[derive(Debug, Clone, Copy)]
pub struct ColdSpoilerInput {
    pub attacker_level: f64,
    pub magic_level: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct ColdKillProgression {
    pub exp: f64,
    pub sp: f64,
    pub overhit: OverhitOutcome,
}

#[derive(Debug, Clone)]
pub struct ColdKillLoot {
    pub drops: Vec<RolledItemSnapshot>,
    pub owner: u32,
    pub spoil: Vec<RolledItemSnapshot>,
}

#[derive(Debug, Clone)]
pub struct ColdKillRollResult {
    pub progression: Vec<ColdKillProgression>,
    pub adena: u64,
    pub loot: Vec<ColdKillLoot>,
}

/// Level of a defeated NPC (`BackgroundDropResolver.npcLevel`): template level, else spot average.
#[inline]
pub fn npc_level(world: &StaticWorldData, spot_avg_level: f64, npc_self_id: u32) -> f64 {
    let npc_lv = if npc_self_id > 0 {
        world
            .get_npc_base(npc_self_id)
            .map(|n| n.level)
            .unwrap_or(0.0)
    } else {
        0.0
    };
    let raw = if npc_lv.is_finite() && npc_lv != 0.0 {
        npc_lv
    } else if spot_avg_level.is_finite() && spot_avg_level != 0.0 {
        spot_avg_level
    } else {
        0.0
    };
    raw.max(0.0)
}

#[inline]
fn source_mob_level(
    world: &StaticWorldData,
    spot_avg_level: f64,
    reward_npc_id: u32,
    defeated_npc_id: u32,
) -> f64 {
    let eff = if defeated_npc_id > 0 {
        defeated_npc_id
    } else {
        reward_npc_id
    };
    npc_level(world, spot_avg_level, eff)
}

/// Resolve the exact source ordinal in `DataCache.npcRewards` for a spot & defeated NPC
/// (exact `BackgroundDropResolver.rewardDataForSpot` parity, including duplicate `selfId` rows).
pub fn resolve_reward_ordinal<R: ColdRng>(
    world: &StaticWorldData,
    spot: &SpotRewardInput<'_>,
    defeated_npc_id: u32,
    rng: &mut R,
) -> Option<usize> {
    if defeated_npc_id > 0 {
        if let Some(ord) = world.get_reward_ordinal(defeated_npc_id) {
            if let Some(defeated_reward) = world.get_reward_by_ordinal(ord) {
                // A known defeated entry always wins over the weighted search
                // below. Native spots know the exact spawn. Avoid allocating
                // candidate vectors and hash sets on each kill and spoil roll.
                if (defeated_reward.rewards.is_empty() && defeated_reward.spoils.is_empty())
                    || spot.npc_entries.iter().any(|&(id, _)| id == defeated_npc_id)
                {
                    return Some(ord);
                }
            }
        }
    }

    let mut candidates: Vec<(usize, u32, f64)> = Vec::with_capacity(spot.npc_entries.len() + 4);
    let mut known_ids: HashSet<u32> = HashSet::with_capacity(spot.npc_entries.len());

    for &(sid, count) in spot.npc_entries {
        if let Some(ord) = world.get_reward_ordinal(sid) {
            let eff_count = if count.is_finite() && count != 0.0 {
                count.max(1.0)
            } else {
                1.0
            };
            candidates.push((ord, sid, eff_count));
            known_ids.insert(sid);
        }
    }

    if !spot.npc_names_lower.is_empty() {
        let mut seen_names: HashSet<&str> = HashSet::with_capacity(spot.npc_names_lower.len());
        let mut by_name: Vec<(usize, u32)> = Vec::new();
        for name in spot.npc_names_lower {
            let trimmed = name.as_str();
            if trimmed.is_empty() || !seen_names.insert(trimmed) {
                continue;
            }
            for &ord in world.reward_ordinals_for_name(trimmed) {
                if let Some(rec) = world.get_reward_by_ordinal(ord) {
                    if !known_ids.contains(&rec.npc_id) {
                        by_name.push((ord, rec.npc_id));
                    }
                }
            }
        }
        by_name.sort_by_key(|&(ordinal, _)| ordinal);
        for (ord, sid) in by_name {
            candidates.push((ord, sid, 1.0));
        }
    }

    if candidates.is_empty() {
        return None;
    }

    if defeated_npc_id > 0 {
        if let Some(&(ord, _, _)) = candidates.iter().find(|&&(_, sid, _)| sid == defeated_npc_id) {
            return Some(ord);
        }
        let defeated_name = world
            .get_npc_base(defeated_npc_id)
            .map(|n| n.name_lower.as_str())
            .unwrap_or("");
        if !defeated_name.is_empty() {
            for &(ord, _, _) in &candidates {
                if let Some(rec) = world.get_reward_by_ordinal(ord) {
                    if rec.name_lower == defeated_name {
                        return Some(ord);
                    }
                }
            }
        }
        return None;
    }

    let total: f64 = candidates.iter().map(|&(_, _, c)| c).sum();
    let mut roll = rng.next_f64() * total;
    for &(ord, _, count) in &candidates {
        roll -= count;
        if roll <= 0.0 {
            return Some(ord);
        }
    }
    candidates.last().map(|&(ord, _, _)| ord)
}

fn build_item_snapshot(
    world: &StaticWorldData,
    reward_ordinal: usize,
    is_spoil: bool,
    group_idx: usize,
    item_idx: usize,
    item_id: u32,
    amount: u64,
    src_mob_level: f64,
) -> Option<RolledItemSnapshot> {
    let tmpl = world.get_item(item_id)?;
    if tmpl.is_quest() {
        return None;
    }
    let meta = world.get_item_meta(item_id);
    let override_name = world.drop_name_override(reward_ordinal, is_spoil, group_idx, item_idx);
    let name = if let Some(ov) = override_name {
        if !ov.is_empty() {
            ov.to_string()
        } else {
            meta.map(|m| m.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Item {}", item_id))
        }
    } else {
        meta.map(|m| m.name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Item {}", item_id))
    };
    let kind = meta.map(|m| m.kind.clone()).unwrap_or_default();
    let rank = meta
        .map(|m| m.rank.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "none".to_string());
    let mob_lv = if src_mob_level.is_finite() {
        src_mob_level.max(0.0)
    } else {
        0.0
    };
    Some(RolledItemSnapshot {
        self_id: item_id,
        name,
        amount,
        kind,
        stackable: tmpl.is_stackable_strict(),
        rank,
        source_mob_level: mob_lv,
    })
}

/// Base exp/SP for a fight (`BackgroundDropResolver.progressionForFight`).
pub fn progression_for_fight<R: ColdRng>(
    world: &StaticWorldData,
    spot: &SpotRewardInput<'_>,
    npc_self_id: u32,
    rng: &mut R,
) -> FightProgression {
    let reward_ord = resolve_reward_ordinal(world, spot, npc_self_id, rng);
    let eff_npc_id = if npc_self_id > 0 {
        npc_self_id
    } else {
        reward_ord
            .and_then(|o| world.get_reward_by_ordinal(o))
            .map(|r| r.npc_id)
            .unwrap_or(0)
    };
    if eff_npc_id > 0 {
        if let Some(base) = world.get_npc_base(eff_npc_id) {
            if base.has_exact_rewards {
                let raw_lv = if base.level.is_finite() && base.level != 0.0 {
                    base.level
                } else if spot.avg_level.is_finite() && spot.avg_level != 0.0 {
                    spot.avg_level
                } else {
                    1.0
                };
                let level = raw_lv.max(1.0);
                let max_hp_mul = world
                    .read_npc_cold()
                    .get(&eff_npc_id)
                    .map(|c| c.max_hp_mul)
                    .unwrap_or(1.0);
                return FightProgression {
                    exact: true,
                    exp: (level * level * base.exp_mod * max_hp_mul).max(0.0),
                    sp: (base.sp * max_hp_mul).max(0.0),
                };
            }
        }
    }
    FightProgression {
        exact: false,
        exp: if spot.fallback_exp.is_finite() {
            spot.fallback_exp.max(0.0)
        } else {
            0.0
        },
        sp: if spot.fallback_sp.is_finite() {
            spot.fallback_sp.max(0.0)
        } else {
            0.0
        },
    }
}

/// Roll drops + adena for one fight (`BackgroundDropResolver.rollRewardsForFight`).
pub fn roll_rewards_for_fight<R: ColdRng>(
    world: &StaticWorldData,
    spot: &SpotRewardInput<'_>,
    killer_level: f64,
    npc_self_id: u32,
    max_items: usize,
    rates: &RateProfile,
    rng: &mut R,
) -> Option<FightRewardRoll> {
    let reward_ord = resolve_reward_ordinal(world, spot, npc_self_id, rng)?;
    let reward_rec = world.get_reward_by_ordinal(reward_ord)?;
    let defeated_npc_level = source_mob_level(world, spot.avg_level, reward_rec.npc_id, npc_self_id);
    let killer_lv = if killer_level.is_finite() {
        killer_level
    } else {
        0.0
    };
    let mut adena = 0_u64;
    let mut items = Vec::new();

    for (g_idx, group) in reward_rec.rewards.iter().enumerate() {
        let group_roll = reward_group_roll(group, false, defeated_npc_level, killer_lv, rates, rng);
        if !group_roll.hit {
            continue;
        }
        let Some(item_idx) = select_drop_item(group, group_roll.item_rate, rng) else {
            continue;
        };
        let item = &group.items[item_idx];
        let amount = roll_drop_amount(group, item, group_roll.item_rate, rng);
        if item.item_id == ADENA_ITEM_ID {
            adena = adena.saturating_add(amount);
        } else if items.len() < max_items {
            if let Some(snap) = build_item_snapshot(
                world,
                reward_ord,
                false,
                g_idx,
                item_idx,
                item.item_id,
                amount,
                defeated_npc_level,
            ) {
                items.push(snap);
            }
        }
    }

    Some(FightRewardRoll { adena, items })
}

/// Roll spoil items for one fight (`BackgroundDropResolver.rollSpoilForFight`).
pub fn roll_spoil_for_fight<R: ColdRng>(
    world: &StaticWorldData,
    spot: &SpotRewardInput<'_>,
    killer_level: f64,
    npc_self_id: u32,
    max_items: usize,
    rates: &RateProfile,
    rng: &mut R,
) -> Vec<RolledItemSnapshot> {
    let Some(reward_ord) = resolve_reward_ordinal(world, spot, npc_self_id, rng) else {
        return Vec::new();
    };
    let Some(reward_rec) = world.get_reward_by_ordinal(reward_ord) else {
        return Vec::new();
    };
    let defeated_npc_level = source_mob_level(world, spot.avg_level, reward_rec.npc_id, npc_self_id);
    let killer_lv = if killer_level.is_finite() {
        killer_level
    } else {
        0.0
    };
    let mut spoils = Vec::new();
    let mut landed = Vec::new();

    for (g_idx, group) in reward_rec.spoils.iter().enumerate() {
        if spoils.len() >= max_items {
            break;
        }
        landed.clear();
        roll_spoil_group(
            group,
            defeated_npc_level,
            killer_lv,
            rates,
            rng,
            &mut landed,
        );
        for &(item_idx, amount) in &landed {
            if spoils.len() >= max_items {
                break;
            }
            let item = &group.items[item_idx];
            if let Some(snap) = build_item_snapshot(
                world,
                reward_ord,
                true,
                g_idx,
                item_idx,
                item.item_id,
                amount,
                defeated_npc_level,
            ) {
                spoils.push(snap);
            }
        }
    }
    spoils
}

/// C4 level-gap experience penalty (`MobExperience.rewards`).
#[inline]
pub fn mob_experience_rewards(exp: f64, sp: f64, killer_level: f64, target_level: f64) -> (f64, f64) {
    let diff = killer_level - target_level;
    let factor = if diff > 5.0 {
        (5.0_f64 / 6.0_f64).powf(diff - 5.0)
    } else {
        1.0
    };
    // JS `Math.max(0, Number(value) || 0)`: NaN and negative values become
    // zero, while positive infinity stays infinity (e.g. Infinity * factor).
    let normalize = |value: f64| {
        if value.is_nan() {
            0.0
        } else {
            value.max(0.0)
        }
    };
    let base_exp = normalize(exp);
    let base_sp = normalize(sp);
    (base_exp * factor, base_sp * factor)
}

/// C4 attackable NPC acquired EXP (`Formulas.calcAcquiredExp`):
/// `level^2 * rewardExpMod`. NPC data stores the per-level-squared reward
/// coefficient (`rewards.exp`), so a level-41 Blade Stakato with 1.251...
/// yields 2103 base EXP before the level-gap factor.
#[inline]
pub fn calc_acquired_exp(level: i32, exp_mod: f64) -> f64 {
    // `Formulas.calcAcquiredExp(level, mod) = Math.pow(level, 2) * mod`.
    // Keep the raw product (including a negative level's positive square and
    // non-finite/negative mods); `MobExperience.rewards` is the clamping layer.
    let lv = f64::from(level);
    lv * lv * exp_mod
}

/// Scales NPC template EXP (`level^2 * exp_mod`) and SP by the permanent
/// Strong Type `maxHpMul` before level-gap, party, and pet reward shares.
#[inline]
pub fn calc_strong_type_kill_rewards(
    level: i32,
    exp_mod: f64,
    sp: i64,
    strong_type_max_hp_mul: f64,
) -> (f64, f64) {
    (
        calc_acquired_exp(level, exp_mod) * strong_type_max_hp_mul,
        sp as f64 * strong_type_max_hp_mul,
    )
}

/// Resolves the server's progression preset multiplier
/// (`ProgressionRates.normalizePreset`): standard C4 presets are `x1`, `x10`
/// and `x50`, lowercased and trimmed. The native QA tooling also accepts an
/// explicit numeric `x<N>` preset, so any positive finite `x<number>` is
/// honoured; any other value falls back to `1` (`x1`).
pub fn progression_preset_multiplier(preset: &str) -> f64 {
    let normalized = preset.trim().to_ascii_lowercase();
    if let Some(rest) = normalized.strip_prefix('x') {
        if let Ok(value) = rest.parse::<f64>() {
            if value.is_finite() && value > 0.0 {
                return value;
            }
        }
    }
    1.0
}

/// `NpcDied` kill base before party shares: level-gap factor
/// (`MobExperience.rewards`) followed by the overhit bonus
/// (`OverhitReward.consume`), which applies to the gap-adjusted EXP only.
///
/// Returns `(adjusted_exp, gap_sp, overhit_outcome)`. `adjusted_exp` and
/// `gap_sp` are unrounded, so the caller can apply party shares and
/// `scale_kill_reward` in the JS order.
#[inline]
pub fn kill_base_rewards(
    base_exp: f64,
    base_sp: f64,
    killer_level: f64,
    npc_level: f64,
    overhit: OverhitInput,
) -> (f64, f64, OverhitOutcome) {
    let (gap_exp, gap_sp) = mob_experience_rewards(base_exp, base_sp, killer_level, npc_level);
    let overhit = resolve_overhit(overhit, gap_exp);
    (overhit.adjusted_exp, gap_sp, overhit)
}

/// `ExperienceReward` scaling of one already-rounded share:
/// `Math.max(0, Math.round(share * rate * expMul))` for EXP and
/// `Math.max(0, Math.round(share * spRate))` for SP.
#[inline]
pub fn scale_kill_reward(
    share_exp: f64,
    share_sp: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_effect_mul: f64,
) -> (i64, i64) {
    let finite_nonneg = |value: f64| {
        if value.is_finite() && value > 0.0 {
            value
        } else {
            0.0
        }
    };
    let granted_exp =
        js_round((share_exp.max(0.0) * finite_nonneg(exp_rate)) * finite_nonneg(exp_effect_mul))
            .max(0.0);
    let granted_sp = js_round(share_sp.max(0.0) * finite_nonneg(sp_rate)).max(0.0);
    (
        granted_exp.min(i64::MAX as f64) as i64,
        granted_sp.min(i64::MAX as f64) as i64,
    )
}

/// Single-player monster-kill EXP/SP for one monster.
///
/// Mirrors the pre-cutover JS pipeline order exactly:
/// 1. `MobExperience.rewards`: apply the level-gap factor to the unrounded
///    template EXP/SP;
/// 2. `OverhitReward.consume`: add the overhit bonus to gap-adjusted EXP;
/// 3. `PartyRewardMath.sharesForLevels` for one participant: `Math.round`
///    the solo share;
/// 4. `ExperienceReward`: `Math.round(share * rate * expMul)` for EXP and
///    `Math.round(share * spRate)` for SP.
///
/// The round-before-rate order matters for fractional gap factors: a level-20
/// killer against a level-1 Gremlin earns `round(29 * (5/6)^14) = 2` EXP before
/// rates, so x100 yields 200 EXP rather than 226.
pub fn solo_kill_experience(
    base_exp: f64,
    base_sp: f64,
    killer_level: f64,
    npc_level: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_effect_mul: f64,
) -> (i64, i64) {
    let (adjusted_exp, gap_sp, _) = kill_base_rewards(
        base_exp,
        base_sp,
        killer_level,
        npc_level,
        OverhitInput::none(),
    );
    let share_exp = js_round(adjusted_exp.max(0.0));
    let share_sp = js_round(gap_sp.max(0.0));
    scale_kill_reward(share_exp, share_sp, exp_rate, sp_rate, exp_effect_mul)
}

/// Quest step EXP/SP reward scaling (`QuestStep.apply`):
/// `max(0, round(exp * questExp * expMul))` and `max(0, round(sp * questSp))`.
/// Quest EXP uses the same `questExpRate`/`questSpRate` progression rates and
/// the actor's `expMul` (Expertise grade penalty) as monster kills.
#[inline]
pub fn quest_reward_experience(
    step_exp: i64,
    step_sp: i64,
    quest_exp_rate: f64,
    quest_sp_rate: f64,
    exp_effect_mul: f64,
) -> (i64, i64) {
    let finite_nonneg = |value: f64| {
        if value.is_finite() && value > 0.0 {
            value
        } else {
            0.0
        }
    };
    let granted_exp =
        js_round(((step_exp as f64) * finite_nonneg(quest_exp_rate)) * finite_nonneg(exp_effect_mul))
            .max(0.0);
    let granted_sp = js_round((step_sp as f64) * finite_nonneg(quest_sp_rate)).max(0.0);
    (
        granted_exp.min(i64::MAX as f64) as i64,
        granted_sp.min(i64::MAX as f64) as i64,
    )
}

/// Effective quest EXP/SP rates (`ProgressionRates.buildProfile`):
/// `preset * numberOr(questExpRate ?? questRewardRate, 1)` and
/// `preset * numberOr(questSpRate ?? questRewardRate, 1)`. Non-finite or
/// negative configured values fall back to 1 like JS `numberOr`.
#[inline]
pub fn quest_rates(
    progression_preset: &str,
    quest_reward_rate: f64,
    quest_exp_rate: Option<f64>,
    quest_sp_rate: Option<f64>,
) -> (f64, f64) {
    let preset = progression_preset_multiplier(progression_preset);
    let number_or = |value: f64, fallback: f64| {
        if value.is_finite() && value >= 0.0 {
            value
        } else {
            fallback
        }
    };
    let reward = number_or(quest_reward_rate, 1.0);
    let exp = number_or(quest_exp_rate.unwrap_or(reward), 1.0);
    let sp = number_or(quest_sp_rate.unwrap_or(reward), 1.0);
    (preset * exp, preset * sp)
}

/// Effective quest Adena rate (`ProgressionRates.buildProfile`):
/// `preset * numberOr(questAdenaRate ?? questRewardRate, 1)`.
///
/// Quest Adena (item 57) is scaled by its own rate, independently of
/// `questDrop` and the EXP/SP rates; non-finite or negative configured values
/// fall back to 1 like JS `numberOr`.
#[inline]
pub fn quest_adena_rate(
    progression_preset: &str,
    quest_reward_rate: f64,
    quest_adena_rate: Option<f64>,
) -> f64 {
    let preset = progression_preset_multiplier(progression_preset);
    let number_or = |value: f64, fallback: f64| {
        if value.is_finite() && value >= 0.0 {
            value
        } else {
            fallback
        }
    };
    let base = number_or(quest_adena_rate.unwrap_or(quest_reward_rate), 1.0);
    preset * base
}

/// Captures overhit damage context on a hit (`OverhitReward.capture`).
/// Returns `OverhitInput::none()` unless the skill supports overhit and the hit
/// exceeds the target's remaining HP before damage.
#[inline]
pub fn capture_overhit(
    overhit_skill: bool,
    damage: f64,
    hp_before: f64,
    target_max_hp: f64,
) -> OverhitInput {
    if !overhit_skill
        || !damage.is_finite()
        || !hp_before.is_finite()
        || !target_max_hp.is_finite()
        || hp_before < 0.0
        || target_max_hp <= 0.0
        || damage <= hp_before
    {
        return OverhitInput::none();
    }
    OverhitInput {
        eligible: true,
        overhit_damage: damage - hp_before,
        target_max_hp,
    }
}

/// Overhit EXP bonus (`OverhitReward.resolveContext`).
#[inline]
pub fn resolve_overhit(input: OverhitInput, base_exp: f64) -> OverhitOutcome {
    // JS `Math.max(0, Number(baseExp) || 0)`: +Infinity passes through while
    // NaN and negative values become zero.
    let normal_exp = if base_exp.is_nan() {
        0.0
    } else {
        base_exp.max(0.0)
    };
    let has_overkill = input.overhit_damage > 0.0;
    let has_target_hp = input.target_max_hp > 0.0;
    if !input.eligible || !has_overkill || !has_target_hp {
        return OverhitOutcome {
            eligible: false,
            base_exp: normal_exp,
            bonus_ratio: 0.0,
            bonus_exp: 0.0,
            adjusted_exp: normal_exp,
        };
    }
    let raw_ratio = input.overhit_damage / input.target_max_hp;
    // JS `Math.min(0.25, NaN)` is NaN; Rust `f64::min` would ignore the NaN
    // and return 0.25 (e.g. Infinity / Infinity).
    let bonus_ratio = if raw_ratio.is_nan() {
        f64::NAN
    } else {
        OVERHIT_MAX_BONUS_RATIO.min(raw_ratio)
    };
    let bonus_exp = js_round(normal_exp * bonus_ratio);
    OverhitOutcome {
        eligible: bonus_exp > 0.0,
        base_exp: normal_exp,
        bonus_ratio,
        bonus_exp,
        adjusted_exp: normal_exp + bonus_exp,
    }
}

/// Canonical C4 v2.1 `expMul` scaling for kill rewards (shared across EXP and SP).
/// Uses `js_round` to match `exp-mul-application` kill vectors.
#[inline]
pub fn c4_scale_kill_reward(
    share_exp: f64,
    share_sp: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_effect_mul: f64,
) -> (i64, i64) {
    let finite_nonneg = |value: f64| {
        if value.is_finite() && value > 0.0 {
            value
        } else {
            0.0
        }
    };
    let mul = finite_nonneg(exp_effect_mul);
    let granted_exp = js_round(share_exp.max(0.0) * finite_nonneg(exp_rate) * mul).max(0.0);
    let granted_sp = js_round(share_sp.max(0.0) * finite_nonneg(sp_rate) * mul).max(0.0);
    (
        granted_exp.min(i64::MAX as f64) as i64,
        granted_sp.min(i64::MAX as f64) as i64,
    )
}

/// Canonical C4 v2.1 `expMul` scaling for kill pipeline grants (shared across EXP and SP,
/// truncating toward zero).
#[inline]
pub fn c4_scale_kill_reward_trunc(
    share_exp: f64,
    share_sp: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_effect_mul: f64,
) -> (i64, i64) {
    let finite_nonneg = |value: f64| {
        if value.is_finite() && value > 0.0 {
            value
        } else {
            0.0
        }
    };
    let mul = finite_nonneg(exp_effect_mul);
    let granted_exp = (share_exp.max(0.0) * finite_nonneg(exp_rate) * mul)
        .trunc()
        .max(0.0);
    let granted_sp = (share_sp.max(0.0) * finite_nonneg(sp_rate) * mul)
        .trunc()
        .max(0.0);
    (
        granted_exp.min(i64::MAX as f64) as i64,
        granted_sp.min(i64::MAX as f64) as i64,
    )
}

/// Canonical C4 v2.1 `expMul` scaling for quest step rewards (shared across EXP and SP).
#[inline]
pub fn c4_quest_reward_experience(
    step_exp: i64,
    step_sp: i64,
    quest_exp_rate: f64,
    quest_sp_rate: f64,
    exp_effect_mul: f64,
) -> (i64, i64) {
    let finite_nonneg = |value: f64| {
        if value.is_finite() && value > 0.0 {
            value
        } else {
            0.0
        }
    };
    let mul = finite_nonneg(exp_effect_mul);
    let granted_exp = js_round((step_exp as f64) * finite_nonneg(quest_exp_rate) * mul).max(0.0);
    let granted_sp = js_round((step_sp as f64) * finite_nonneg(quest_sp_rate) * mul).max(0.0);
    (
        granted_exp.min(i64::MAX as f64) as i64,
        granted_sp.min(i64::MAX as f64) as i64,
    )
}

/// Canonical C4 v2.1 overhit EXP bonus: double precision with truncation toward zero.
#[inline]
pub fn c4_resolve_overhit(input: OverhitInput, base_exp: f64) -> OverhitOutcome {
    let normal_exp = if base_exp.is_nan() {
        0.0
    } else {
        base_exp.max(0.0)
    };
    let has_overkill = input.overhit_damage > 0.0;
    let has_target_hp = input.target_max_hp > 0.0;
    if !input.eligible || !has_overkill || !has_target_hp {
        return OverhitOutcome {
            eligible: false,
            base_exp: normal_exp,
            bonus_ratio: 0.0,
            bonus_exp: 0.0,
            adjusted_exp: normal_exp,
        };
    }
    let raw_ratio = input.overhit_damage / input.target_max_hp;
    let bonus_ratio = if raw_ratio.is_nan() {
        f64::NAN
    } else {
        OVERHIT_MAX_BONUS_RATIO.min(raw_ratio)
    };
    let bonus_exp = (normal_exp * bonus_ratio).trunc();
    OverhitOutcome {
        eligible: bonus_exp > 0.0,
        base_exp: normal_exp,
        bonus_ratio,
        bonus_exp,
        adjusted_exp: normal_exp + bonus_exp,
    }
}

/// Canonical C4 v2.1 partial-damage pool scaling before party bonus and shares.
#[inline]
pub fn c4_partial_damage_pool(
    exp: f64,
    sp: f64,
    party_damage: f64,
    total_damage: f64,
) -> (f64, f64) {
    let norm = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
    if !total_damage.is_finite()
        || total_damage <= 0.0
        || !party_damage.is_finite()
        || party_damage < 0.0
    {
        return (norm(exp), norm(sp));
    }
    let ratio = (party_damage / total_damage).min(1.0);
    (
        (norm(exp) * ratio).trunc().max(0.0),
        (norm(sp) * ratio).trunc().max(0.0),
    )
}

/// C4 magic failure threshold for Spoil (`Formulas.calcMagicSuccess`).
#[inline]
pub fn calc_spoil_magic_success<R: ColdRng>(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
    rng: &mut R,
) -> bool {
    let threshold = spoil_magic_failure_threshold(attacker_level, target_level, magic_level);
    (rng.next_f64() * 10000.0).floor() > threshold
}

#[inline]
pub fn spoil_magic_failure_threshold(
    attacker_level: f64,
    target_level: f64,
    magic_level: f64,
) -> f64 {
    let atk = if attacker_level.is_finite() && attacker_level != 0.0 {
        attacker_level
    } else {
        1.0
    };
    let tgt = if target_level.is_finite() && target_level != 0.0 {
        target_level
    } else {
        1.0
    };
    let eff_magic = if magic_level.is_finite() && magic_level > 0.0 {
        magic_level
    } else {
        atk
    };
    js_round(1.3_f64.powf(tgt - eff_magic) * 100.0)
}

/// Exact `Formulas.spoilSuccessChance` probability in `[0.0, 1.0]`.
#[inline]
pub fn spoil_success_chance(attacker_level: f64, target_level: f64, magic_level: f64) -> f64 {
    let threshold = spoil_magic_failure_threshold(attacker_level, target_level, magic_level);
    ((9999.0 - threshold) / 10000.0).clamp(0.0, 1.0)
}

/// Analytical expected per-kill reward values for one NPC (`SpotRewardExpectation.npcValue`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpectedNpcReward {
    pub adena: f64,
    pub drop: f64,
    pub spoil: f64,
    pub load: f64,
    pub spoil_load: f64,
    pub stones: f64,
    pub stone_sale: f64,
}

/// Analytical expected per-kill reward values for a spot (`SpotRewardExpectation.value`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpectedSpotValue {
    pub adena: f64,
    pub drop: f64,
    pub spoil: f64,
    pub load: f64,
}

#[inline]
fn npc_item_sell_price(world: &StaticWorldData, item_id: u32) -> f64 {
    let Some(item) = world.get_item(item_id) else {
        return 0.0;
    };
    if item.is_quest() || !item.price.is_finite() || item.price <= 0.0 {
        return 0.0;
    }
    let bp = item.price.floor().min(i64::MAX as f64) as i64;
    npc_buy_price(bp) as f64
}

#[inline]
fn npc_item_mass(world: &StaticWorldData, item_id: u32) -> f64 {
    world
        .get_item(item_id)
        .map(|it| if it.mass.is_finite() { it.mass.max(0.0) } else { 0.0 })
        .unwrap_or(0.0)
}

/// Exact analytical expectation matching `SpotRewardExpectation.npcValue` over `StaticWorldData`,
/// addressed by exact `DataCache.npcRewards` ordinal (`NO_REWARD_ORDINAL` yields zeros).
pub fn expected_npc_reward(
    world: &StaticWorldData,
    reward_ordinal: u32,
    npc_level: f64,
    killer_level: f64,
    rates: &RateProfile,
) -> ExpectedNpcReward {
    if reward_ordinal == NO_REWARD_ORDINAL {
        return ExpectedNpcReward::default();
    }
    let Some(reward) = world.get_reward_by_ordinal(reward_ordinal as usize) else {
        return ExpectedNpcReward::default();
    };
    let mut out = ExpectedNpcReward::default();

    for group in &reward.rewards {
        let base_rate = group_rate(group, false, rates);
        let mut total_weight = 0.0_f64;
        for item in &group.items {
            total_weight += drop_item_selection_weight(group, item, base_rate);
        }
        let mut g_adena = 0.0_f64;
        let mut g_items = 0.0_f64;
        let mut g_stones = 0.0_f64;
        let mut g_stone_sale = 0.0_f64;
        let mut g_load = 0.0_f64;
        for item in &group.items {
            let share = if total_weight > 0.0 {
                drop_item_selection_weight(group, item, base_rate) / total_weight
            } else {
                0.0
            };
            let amount = expected_drop_amount(group, item, base_rate);
            if item.item_id == ADENA_ITEM_ID {
                g_adena += share * amount;
            } else {
                let sale = share * amount * npc_item_sell_price(world, item.item_id);
                g_items += sale;
                if let Some(pos) = SEAL_STONE_IDS.iter().position(|&id| id == item.item_id) {
                    g_stones += share * amount * SEAL_STONE_VALUES[pos];
                    g_stone_sale += sale;
                }
                g_load += share * amount * npc_item_mass(world, item.item_id);
            }
        }
        let chance = reward_group_chance(group, false, npc_level, killer_level, rates) / 100.0;
        out.adena += chance * g_adena;
        out.stones += chance * g_stones;
        out.stone_sale += chance * g_stone_sale;
        out.drop += chance * g_items;
        out.load += chance * g_load;
    }

    for group in &reward.spoils {
        for item in &group.items {
            let yielded = spoil_item_plan(group, item, npc_level, killer_level, rates).expected_yield;
            out.spoil += yielded * npc_item_sell_price(world, item.item_id);
            out.spoil_load += yielded * npc_item_mass(world, item.item_id);
        }
    }

    out
}

/// Entry descriptor for `expected_spot_value`: `(reward_ordinal_or_NO_REWARD_ORDINAL, npc_level, spawn_count)`.
#[derive(Debug, Clone, Copy)]
pub struct SpotExpectedEntry {
    pub reward_ordinal: u32,
    pub npc_level: f64,
    pub count: f64,
}

/// Analytical per-kill spot reward expectation (`SpotRewardExpectation.value`).
#[allow(clippy::too_many_arguments)]
pub fn expected_spot_value<F>(
    entries: &[SpotExpectedEntry],
    fallback_adena_avg: f64,
    killer_level: f64,
    spoil_magic_level: Option<f64>,
    spoiler_level: f64,
    rates: &RateProfile,
    mut eval_npc: F,
) -> Option<ExpectedSpotValue>
where
    F: FnMut(u32, f64) -> ExpectedNpcReward,
{
    if entries.is_empty() {
        return None;
    }
    let total: f64 = entries.iter().map(|e| e.count).sum();
    if !(total > 0.0) {
        return None;
    }
    let mut out = ExpectedSpotValue::default();
    let fallback_adena = fallback_adena_avg * rates.adena;
    for entry in entries {
        let share = entry.count / total;
        let has_reward = entry.reward_ordinal != NO_REWARD_ORDINAL;
        let reward = if has_reward {
            eval_npc(entry.reward_ordinal, entry.npc_level)
        } else {
            ExpectedNpcReward::default()
        };
        out.adena += share * if has_reward { reward.adena } else { fallback_adena };
        out.drop += share * reward.drop;
        out.load += share * reward.load;
        if let Some(magic_lv) = spoil_magic_level {
            let landed = share * spoil_success_chance(spoiler_level, entry.npc_level, magic_lv);
            out.spoil += landed * reward.spoil;
            out.load += landed * reward.spoil_load;
        }
    }
    let _ = killer_level;
    Some(out)
}

/// Coarse-grained kill-rewards roll for an entire solo or party fight (`ColdKillRewards.roll`).
/// Preserves the exact fixed RNG draw order documented in `ColdKillRewards.js`.
#[allow(clippy::too_many_arguments)]
pub fn roll_cold_kills<R: ColdRng>(
    world: &StaticWorldData,
    spot: &SpotRewardInput<'_>,
    kills: &[ColdKillSpec],
    killer_level: f64,
    rates: &RateProfile,
    spoiler: Option<ColdSpoilerInput>,
    drop_owners: u32,
    rng: &mut R,
) -> ColdKillRollResult {
    let mut progression = Vec::with_capacity(kills.len());
    for kill in kills {
        let base = progression_for_fight(world, spot, kill.npc_self_id, rng);
        let target_lv = npc_level(world, spot.avg_level, kill.npc_self_id);
        let (pen_exp, pen_sp) = mob_experience_rewards(base.exp, base.sp, killer_level, target_lv);
        let overhit = resolve_overhit(kill.overhit, pen_exp);
        progression.push(ColdKillProgression {
            exp: overhit.adjusted_exp,
            sp: pen_sp,
            overhit,
        });
    }

    let mut rolls: Vec<Option<FightRewardRoll>> = Vec::with_capacity(kills.len());
    for kill in kills {
        rolls.push(roll_rewards_for_fight(
            world,
            spot,
            killer_level,
            kill.npc_self_id,
            usize::MAX,
            rates,
            rng,
        ));
    }

    let mut adena = 0_u64;
    for rolled in &rolls {
        if let Some(r) = rolled {
            adena = adena.saturating_add(r.adena);
        } else {
            let min = if spot.adena_min.is_finite() {
                spot.adena_min
            } else {
                0.0
            };
            let max = if spot.adena_max.is_finite() {
                spot.adena_max
            } else {
                0.0
            };
            let raw = (rng.next_f64() * (max - min + 1.0)).floor() + min;
            let scaled = js_round(raw * rates.adena);
            if scaled.is_finite() && scaled > 0.0 {
                adena = adena.saturating_add(scaled as u64);
            }
        }
    }

    let mut loot = Vec::with_capacity(kills.len());
    for (idx, rolled) in rolls.into_iter().enumerate() {
        let drops = rolled.map(|r| r.items).unwrap_or_default();
        let owner = if !drops.is_empty() && drop_owners > 0 {
            let pick = (rng.next_f64() * (drop_owners as f64)).floor();
            let u = if pick.is_finite() && pick >= 0.0 {
                pick as u32
            } else {
                0
            };
            u.min(drop_owners - 1)
        } else {
            0
        };
        let npc_id = kills[idx].npc_self_id;
        let spoiled = match spoiler {
            Some(sp) => calc_spoil_magic_success(
                sp.attacker_level,
                npc_level(world, spot.avg_level, npc_id),
                sp.magic_level,
                rng,
            ),
            None => false,
        };
        let spoil = if spoiled {
            roll_spoil_for_fight(world, spot, killer_level, npc_id, usize::MAX, rates, rng)
        } else {
            Vec::new()
        };
        loot.push(ColdKillLoot {
            drops,
            owner,
            spoil,
        });
    }

    ColdKillRollResult {
        progression,
        adena,
        loot,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overhit_bonus_applies_to_gap_exp_before_share_and_rates() {
        // Gremlin: level^2 * exp = 29, killer L1 vs target L1 -> gap factor 1.
        // Overhit damage 100 against max HP 100 -> ratio capped at 0.25,
        // bonus = round(29 * 0.25) = 7, adjusted = 36, share = 36.
        let (exp, sp, overhit) = kill_base_rewards(
            29.0,
            2.0,
            1.0,
            1.0,
            OverhitInput {
                eligible: true,
                overhit_damage: 100.0,
                target_max_hp: 100.0,
            },
        );
        assert_eq!(exp, 36.0);
        assert_eq!(sp, 2.0);
        assert!(overhit.eligible);
        assert_eq!(overhit.bonus_exp, 7.0);
        assert_eq!(overhit.bonus_ratio, 0.25);
        assert_eq!(
            scale_kill_reward(js_round(exp), js_round(sp), 1.0, 1.0, 1.0),
            (36, 2)
        );
        // x50 preset with expRate 2.0: 36 * 100 = 3600; SP 2 * 100 = 200.
        assert_eq!(
            scale_kill_reward(js_round(exp), js_round(sp), 50.0, 50.0, 1.0),
            (1800, 100)
        );
        assert_eq!(
            scale_kill_reward(js_round(exp), js_round(sp), 100.0, 100.0, 1.0),
            (3600, 200)
        );
    }

    #[test]
    fn overhit_ratio_rounding_and_ineligible_contexts() {
        // Damage 25 overkill against max HP 200 -> 0.125 -> bonus round(29*0.125)=4.
        let (exp, sp, overhit) = kill_base_rewards(
            29.0,
            2.0,
            1.0,
            1.0,
            OverhitInput {
                eligible: true,
                overhit_damage: 25.0,
                target_max_hp: 200.0,
            },
        );
        assert_eq!(exp, 33.0);
        assert_eq!(sp, 2.0);
        assert_eq!(overhit.bonus_exp, 4.0);

        // No overkill / not eligible: adjusted equals the gap exp.
        for input in [
            OverhitInput::none(),
            OverhitInput {
                eligible: false,
                overhit_damage: 100.0,
                target_max_hp: 100.0,
            },
            OverhitInput {
                eligible: true,
                overhit_damage: 0.0,
                target_max_hp: 100.0,
            },
            OverhitInput {
                eligible: true,
                overhit_damage: 10.0,
                target_max_hp: 0.0,
            },
        ] {
            let (exp, sp, outcome) = kill_base_rewards(29.0, 2.0, 1.0, 1.0, input);
            assert_eq!(exp, 29.0);
            assert_eq!(sp, 2.0);
            assert!(!outcome.eligible);
            assert_eq!(outcome.bonus_exp, 0.0);
        }
    }

    #[test]
    fn solo_kill_experience_unchanged_by_overhit_refactor() {
        // Existing parity vector shape: Gremlin x1 = 29/2, x50 with expRate 2 = 2900/200.
        assert_eq!(solo_kill_experience(29.0, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0), (29, 2));
        assert_eq!(
            solo_kill_experience(29.0, 2.0, 1.0, 1.0, 100.0, 100.0, 1.0),
            (2900, 200)
        );
        // Level-gap rounding still precedes rates: L20 vs L1 Gremlin -> 2 -> 200.
        assert_eq!(
            solo_kill_experience(29.0, 2.0, 20.0, 1.0, 100.0, 100.0, 1.0),
            (200, 0)
        );
        // Expertise 0.22 expMul applies only to EXP.
        assert_eq!(
            solo_kill_experience(29.0, 2.0, 1.0, 1.0, 1.0, 1.0, 0.22),
            (6, 2)
        );
    }

    #[test]
    fn quest_reward_experience_matches_js_scaling() {
        // x1, questRewardRate 2.0 -> questExp 2.0, questSp 2.0.
        assert_eq!(quest_reward_experience(2000, 10, 2.0, 2.0, 1.0), (4000, 20));
        // Specific questExpRate 3.0 x preset 10 = 30; spRate 4.0 x 10 = 40.
        assert_eq!(quest_reward_experience(2000, 10, 30.0, 40.0, 1.0), (60000, 400));
        // expMul 0.22 (Expertise penalty) applies only to EXP, rounded once.
        assert_eq!(
            quest_reward_experience(1000, 10, 30.0, 40.0, 0.22),
            (6600, 400)
        );
        assert_eq!(quest_reward_experience(2000, 0, 1.0, 1.0, 0.22), (440, 0));
        // Zero/negative rates and negative exp round down to zero, never negative.
        assert_eq!(quest_reward_experience(2000, 10, 0.0, 0.0, 1.0), (0, 0));
        assert_eq!(quest_reward_experience(-5, -5, 1.0, 1.0, 1.0), (0, 0));
        // Rounding is Math.round (ties toward +infinity): 10 * 0.5 = 5; 11 * 0.5 = 5.5 -> 6.
        assert_eq!(quest_reward_experience(11, 11, 0.5, 0.5, 1.0), (6, 6));
    }

    #[test]
    fn quest_adena_rate_matches_progression_rates_formula() {
        // x1, questRewardRate 1 -> questAdena 1.
        assert_eq!(quest_adena_rate("x1", 1.0, None), 1.0);
        // x10 preset x questRewardRate 3.0 fallback -> 30; Q303's 1000 Adena -> 30000.
        assert_eq!(quest_adena_rate("x10", 3.0, None), 30.0);
        // questAdenaRate overrides questRewardRate and still takes the preset multiplier.
        assert_eq!(quest_adena_rate("x10", 3.0, Some(2.0)), 20.0);
        assert_eq!(quest_adena_rate("x50", 1.0, Some(0.5)), 25.0);
        // Zero is a valid explicit rate (unlike missing/negative/non-finite values).
        assert_eq!(quest_adena_rate("x10", 3.0, Some(0.0)), 0.0);
        // JS numberOr fallback: missing, non-finite or negative base falls back to 1.
        assert_eq!(quest_adena_rate("x1", -2.0, None), 1.0);
        assert_eq!(quest_adena_rate("x1", f64::NAN, None), 1.0);
        assert_eq!(quest_adena_rate("x10", 3.0, Some(-1.0)), 10.0);
        assert_eq!(quest_adena_rate("x10", 3.0, Some(f64::INFINITY)), 10.0);
        // Native QA presets accept any positive xN (documented G-07 extension).
        assert_eq!(quest_adena_rate("x5", 2.0, None), 10.0);
        assert_eq!(quest_adena_rate("bogus", 2.0, None), 2.0);
    }

    #[test]
    fn mob_experience_edges_match_js_oracle() {
        // Positive control: finite inputs keep the pre-gap/clamp behavior.
        assert_eq!(mob_experience_rewards(29.0, 2.0, 1.0, 1.0), (29.0, 2.0));
        assert_eq!(mob_experience_rewards(-5.0, -2.0, 1.0, 1.0), (0.0, 0.0));
        assert_eq!(mob_experience_rewards(f64::NAN, 2.0, 1.0, 1.0), (0.0, 2.0));
        // JS `Math.max(0, Number(exp) || 0)` keeps +Infinity: Infinity * factor.
        let (inf_exp, sp) = mob_experience_rewards(f64::INFINITY, 2.0, 1.0, 1.0);
        assert!(inf_exp.is_infinite() && inf_exp > 0.0);
        assert_eq!(sp, 2.0);
        // Negative infinity clamps to zero, matching Math.max(0, -Infinity).
        assert_eq!(mob_experience_rewards(f64::NEG_INFINITY, 2.0, 1.0, 1.0), (0.0, 2.0));
        // A gap factor that underflows to zero times +Infinity is NaN in JS.
        let (nan_exp, _) = mob_experience_rewards(f64::INFINITY, 2.0, 5000.0, 1.0);
        assert!(nan_exp.is_nan());
    }

    #[test]
    fn acquired_exp_matches_js_formulas_product() {
        // Positive control: level^2 * reward coefficient.
        assert_eq!(calc_acquired_exp(1, 29.0), 29.0);
        assert!((calc_acquired_exp(41, 1.251041046996) - 2103.0).abs() < 1e-9);
        // JS Math.pow(-5, 2) * 29 == 725; the square is positive for any level.
        assert_eq!(calc_acquired_exp(-5, 29.0), 725.0);
        // The helper is the raw product; MobExperience performs the clamp.
        assert_eq!(calc_acquired_exp(5, -2.0), -50.0);
        assert!(calc_acquired_exp(2, f64::INFINITY).is_infinite());
        assert!(calc_acquired_exp(0, f64::INFINITY).is_nan());
        assert!(calc_acquired_exp(2, f64::NAN).is_nan());
    }

    #[test]
    fn overhit_infinity_and_nan_boundaries_match_js_oracle() {
        let valid = OverhitInput {
            eligible: true,
            overhit_damage: 50.0,
            target_max_hp: 100.0,
        };
        // Base +Infinity remains Infinity (Math.max(0, Infinity)).
        let out = resolve_overhit(valid, f64::INFINITY);
        assert!(out.eligible);
        assert_eq!(out.bonus_ratio, 0.25);
        assert!(out.bonus_exp.is_infinite());
        assert!(out.adjusted_exp.is_infinite());
        // NaN base becomes zero.
        let out = resolve_overhit(valid, f64::NAN);
        assert_eq!(out.base_exp, 0.0);
        assert_eq!(out.bonus_exp, 0.0);
        assert!(!out.eligible);
        // JS Math.min(0.25, Infinity / Infinity) is NaN, so the bonus and
        // adjusted EXP are NaN and the outcome is ineligible (not capped 25%).
        let inf_ratio = OverhitInput {
            eligible: true,
            overhit_damage: f64::INFINITY,
            target_max_hp: f64::INFINITY,
        };
        let out = resolve_overhit(inf_ratio, 29.0);
        assert!(!out.eligible);
        assert!(out.bonus_ratio.is_nan());
        assert!(out.bonus_exp.is_nan());
        assert!(out.adjusted_exp.is_nan());
        // Negative control: one finite side of the ratio still caps at 0.25.
        let out = resolve_overhit(
            OverhitInput {
                eligible: true,
                overhit_damage: 100.0,
                target_max_hp: 1.0,
            },
            29.0,
        );
        assert!(out.eligible);
        assert_eq!(out.bonus_ratio, 0.25);
        assert_eq!(out.bonus_exp, 7.0);
        assert_eq!(out.adjusted_exp, 36.0);
    }

    #[test]
    fn c4_exp_mul_applies_to_both_exp_and_sp() {
        assert_eq!(c4_scale_kill_reward(100.0, 64.0, 1.0, 1.0, 0.22), (22, 14));
        assert_eq!(c4_scale_kill_reward(100.0, 64.0, 3.0, 5.0, 0.22), (66, 70));
        assert_eq!(c4_scale_kill_reward(100.0, 64.0, 1.0, 1.0, 0.0), (0, 0));
        assert_eq!(c4_scale_kill_reward(100.0, 64.0, f64::NAN, 1.0, 0.5), (0, 32));
        assert_eq!(
            c4_scale_kill_reward(100.0, 64.0, 1.0, 1.0, f64::NEG_INFINITY),
            (0, 0)
        );
        assert_eq!(
            c4_scale_kill_reward_trunc(65.0, 13.0, 1.0, 1.0, 1.5),
            (97, 19)
        );
        assert_eq!(
            c4_scale_kill_reward_trunc(65.0, 13.0, 2.0, 3.0, 1.5),
            (195, 58)
        );
        assert_eq!(
            c4_scale_kill_reward_trunc(65.0, 13.0, 1.0, f64::INFINITY, -1.0),
            (0, 0)
        );
        assert_eq!(
            c4_quest_reward_experience(1000, 500, 3.0, 3.0, 0.22),
            (660, 330)
        );
        assert_eq!(c4_quest_reward_experience(5, 5, 0.1, 0.1, 0.22), (0, 0));
        assert_eq!(
            c4_quest_reward_experience(1000, 500, f64::NAN, 1.0, 1.0),
            (0, 500)
        );
    }

    #[test]
    fn c4_overhit_truncates_and_marks_zero_bonus_ineligible() {
        let out = c4_resolve_overhit(
            OverhitInput {
                eligible: true,
                overhit_damage: 25.0,
                target_max_hp: 100.0,
            },
            30.0,
        );
        assert!(out.eligible);
        assert_eq!(out.bonus_exp, 7.0);
        assert_eq!(out.adjusted_exp, 37.0);

        // Cap at 0.25.
        let capped = c4_resolve_overhit(
            OverhitInput {
                eligible: true,
                overhit_damage: 100.0,
                target_max_hp: 100.0,
            },
            29.0,
        );
        assert!(capped.eligible);
        assert_eq!(capped.bonus_ratio, 0.25);
        assert_eq!(capped.bonus_exp, 7.0);
        assert_eq!(capped.adjusted_exp, 36.0);

        // Zero truncated bonus becomes ineligible.
        let zero_bonus = c4_resolve_overhit(
            OverhitInput {
                eligible: true,
                overhit_damage: 100.0,
                target_max_hp: 400.0,
            },
            2.0,
        );
        assert!(!zero_bonus.eligible);
        assert_eq!(zero_bonus.bonus_exp, 0.0);
        assert_eq!(zero_bonus.adjusted_exp, 2.0);

        // Explicitly ineligible or NaN ratio / base.
        let inelig = c4_resolve_overhit(
            OverhitInput {
                eligible: false,
                overhit_damage: 50.0,
                target_max_hp: 100.0,
            },
            100.0,
        );
        assert!(!inelig.eligible);
        assert_eq!(inelig.bonus_exp, 0.0);
        assert_eq!(inelig.adjusted_exp, 100.0);

        let nan_ratio = c4_resolve_overhit(
            OverhitInput {
                eligible: true,
                overhit_damage: f64::INFINITY,
                target_max_hp: f64::INFINITY,
            },
            29.0,
        );
        assert!(!nan_ratio.eligible);
        assert!(nan_ratio.bonus_ratio.is_nan());
    }

    #[test]
    fn capture_overhit_handles_overkill_exact_kill_and_invalid_inputs() {
        let pos = capture_overhit(true, 1500.0, 1000.0, 1000.0);
        assert!(pos.eligible);
        assert_eq!(pos.overhit_damage, 500.0);
        assert_eq!(pos.target_max_hp, 1000.0);

        // Negative controls: non-overhit skill, exact kill, negative hp, zero max_hp, non-finite inputs.
        assert!(!capture_overhit(false, 1500.0, 1000.0, 1000.0).eligible);
        assert!(!capture_overhit(true, 1000.0, 1000.0, 1000.0).eligible);
        assert!(!capture_overhit(true, 500.0, -10.0, 1000.0).eligible);
        assert!(!capture_overhit(true, 1500.0, 1000.0, 0.0).eligible);
        assert!(!capture_overhit(true, f64::NAN, 1000.0, 1000.0).eligible);
        assert!(!capture_overhit(true, 1500.0, 1000.0, f64::INFINITY).eligible);
    }

    #[test]
    fn c4_partial_damage_pool_scales_and_truncates() {
        assert_eq!(c4_partial_damage_pool(100.0, 20.0, 3.0, 4.0), (75.0, 15.0));
        assert_eq!(c4_partial_damage_pool(101.0, 21.0, 3.0, 4.0), (75.0, 15.0));
        assert_eq!(c4_partial_damage_pool(1000.0, 100.0, 3.0, 4.0), (750.0, 75.0));
        // Ratio clamped at 1.0 when party_damage > total_damage.
        assert_eq!(c4_partial_damage_pool(100.0, 20.0, 5.0, 4.0), (100.0, 20.0));
        // Invalid total_damage / party_damage returns normalized pool.
        assert_eq!(c4_partial_damage_pool(100.0, 20.0, 3.0, 0.0), (100.0, 20.0));
        assert_eq!(c4_partial_damage_pool(-5.0, f64::NAN, 3.0, 0.0), (0.0, 0.0));
        assert_eq!(c4_partial_damage_pool(f64::INFINITY, 20.0, -1.0, 4.0), (0.0, 20.0));
    }

    #[test]
    fn ground_drop_scatter_instances_and_reward_roll_match_c4() {
        assert_eq!(drop_instance_plan(true, 0), (0, 0));
        assert_eq!(drop_instance_plan(true, 50), (1, 50));
        assert_eq!(drop_instance_plan(false, 1), (1, 1));
        assert_eq!(drop_instance_plan(false, 3), (3, 1));

        assert_eq!(
            scatter_drop_point(1000, -2000, 0.25, 0.999, DropScatterOrder::NativeAngleRadius),
            DropScatterOutcome {
                dx: 0,
                dy: 50,
                x: 1000,
                y: -1950,
                dist_sq: 2500,
                within_radius: true,
            }
        );
        assert_eq!(
            scatter_drop_point(1000, -2000, 0.999, 0.0, DropScatterOrder::JsRadiusAngle),
            DropScatterOutcome {
                dx: 50,
                dy: 0,
                x: 1050,
                y: -2000,
                dist_sq: 2500,
                within_radius: true,
            }
        );
        assert_eq!(
            scatter_drop_point(10, 20, f64::NAN, 0.5, DropScatterOrder::JsRadiusAngle),
            DropScatterOutcome {
                dx: 0,
                dy: 0,
                x: 10,
                y: 20,
                dist_sq: 0,
                within_radius: true,
            }
        );
        assert!(should_roll_corpse_rewards(true, false));
        assert!(!should_roll_corpse_rewards(true, true));
        assert!(!should_roll_corpse_rewards(false, false));
    }
}
