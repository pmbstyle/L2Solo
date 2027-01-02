//! Hot-world abnormal effects & buff lifecycle: stack displacement, slot limits,
//! tick-clock expiration, stat recompute, `AbnormalStatusUpdate`, and DB persistence.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_magic_skill_canceld,
    encode_short_buff_status_update, encode_stop_move, ConsoleParam,
};
use l2_c4_protocol::social_responses::encode_abnormal_status_update;
use l2_c4_rules_core::{
    calc_skill_effect_success_rate, debuff_resist_stat_code, resolve_effect_level_depend, STAT_CON,
    STAT_DEX, STAT_INT, STAT_MEN, STAT_NONE, STAT_STR, STAT_WIT,
};
use l2_cold_world_core::hit_rules::{dot_tick_damage, trait_resist_modifier};
use l2_hot_world_core::FLAG_MOVING;
use l2_hot_combat_core::{
    abnormal_mask_for_key, apply_base_stat_mod, can_apply_effect, can_change_hp, can_change_mp,
    check_effect_displacement, incoming_blocked_by_debuff_cap_with_limits, is_effect_active,
    js_round, limit_packet_effects, ordered_effect_indices, resolve_effect_stack_order,
    select_slot_evictions, select_slot_evictions_with_limits, skill_mastery_duration_ms,
    EffectImpairments, EffectKind, EffectSlotLimits, EffectStackMeta, EffectStatModifiers,
    HP_REGEN_UP_SKILL_IDS as HP_REGEN_SKILL_IDS, SELF_PACKET_LIMIT,
};
use l2_quest_core::json::JsonValue as OutJson;
use l2_skills_core::skill_rules::{resolve_rule, ResolvedTick, SkillSemantic, StatValue};

use crate::json::{parse_json, JsonValue};

use super::*;

const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;
const CONSOLE_ATTACK_FAILED: i32 = 158;
const DOT_DEFAULT_INTERVAL_MS: u64 = 3000;
pub(super) const HOT_DEFAULT_INTERVAL_MS: u64 = 1000;
pub(super) const RAID_CURSE_SKILL_ID: u32 = 4215;
pub(super) const RAID_PETRIFICATION_SKILL_ID: u32 = 4515;
const RAID_CURSE_DURATION_MS: u64 = 60 * 60 * 1000;
const RAID_PETRIFICATION_DURATION_MS: u64 = 120 * 1000;

pub(super) use l2_hot_combat_core::effects::PeriodicTick;
use l2_hot_combat_core::effects::resisted_skill_sysmsg_id;
#[cfg(all(test, feature = "bots"))]
use l2_hot_combat_core::effects::SYSMSG_RESISTED_SKILL;

/// Gear requirements of one active-effect conditional stat block, kept owned so
/// blocks restored from the saved effects JSON can round-trip unchanged.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EffectConditionalRequires {
    pub armor_kind: Option<String>,
    pub armor_kinds: Vec<String>,
    pub excluded_armor_kinds: Vec<String>,
}

/// One active-effect conditional stat block (JS `EffectStats` / `C4SkillEffects`
/// `conditionalStats` entry): applies while its HP/posture condition and gear
/// requirement hold, e.g. 292 Totem Spirit: Bison at <= 60% HP.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EffectConditionalStat {
    pub condition: l2_skills_core::skill_rules::CondStatConditionDef,
    pub requires: Option<EffectConditionalRequires>,
    pub stats: Vec<(String, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ActiveEffect {
    pub key: String,
    pub id: u32,
    pub level: i32,
    pub name: String,
    pub kind: EffectKind,
    pub category: String,
    pub stack_family: Option<String>,
    pub stack_order: f64,
    pub dispellable: bool,
    pub toggle: bool,
    pub stats: Vec<(String, f64)>,
    pub conditional_stats: Vec<EffectConditionalStat>,
    /// Boolean effect stats (e.g. `physicalMute`, `magicMute`, `immobile`,
    /// `fakeDeath`, `silentMoving`) that the numeric stat accumulator drops.
    pub bool_stats: Vec<(String, bool)>,
    pub dot: Option<PeriodicTick>,
    pub hot: Option<PeriodicTick>,
    pub mana_dot: Option<PeriodicTick>,
    pub mana_hot: Option<PeriodicTick>,
    /// Caster object id for periodic ticks (0 when applied by an admin/console).
    pub source_id: u32,
    /// Captured at apply time: `true` only when `source_id` is another playable
    /// actor (another player, bot, or another player's summon/pet), so DoT ticks
    /// drain CP before HP even if the caster later despawns.
    pub source_playable: bool,
    pub expires_at_ms: Option<u64>,
    pub sequence: u64,
}

impl ActiveEffect {
    fn as_stack_meta(&self) -> EffectStackMeta<'_> {
        EffectStackMeta {
            key: &self.key,
            id: self.id,
            level: self.level,
            kind: self.kind,
            toggle: self.toggle,
            stack_family: self.stack_family.as_deref(),
            stack_order: self.stack_order,
            sequence: self.sequence,
        }
    }

    pub(super) fn has_stats(&self) -> bool {
        !self.stats.is_empty()
            || self.conditional_stats.iter().any(|entry| !entry.stats.is_empty())
            || !self.bool_stats.is_empty()
    }
}

#[inline]
fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Removes expired effects from `effects` at `now_ms`, returning those removed.
pub(super) fn prune_expired(effects: &mut Vec<ActiveEffect>, now_ms: u64) -> Vec<ActiveEffect> {
    let mut removed = Vec::new();
    let mut i = 0;
    while i < effects.len() {
        if !is_effect_active(effects[i].expires_at_ms, now_ms) {
            removed.push(effects.swap_remove(i));
        } else {
            i += 1;
        }
    }
    removed
}

/// Packed `[GameServer]` active-effect slot limits (`high byte = buff_limit`,
/// `low byte = debuff_reserved_slots`), defaulting strictly to canonical C4 `(20, 0)`.
///
/// Uses a single packed `AtomicU16` (zero torn reads, `#![forbid(unsafe_code)]`)
/// synced once at `GameServer` startup because `skills.rs` and sibling modules
/// call `apply_to_store` without threading `SimulationConfig`; replace with
/// explicit `EffectSlotLimits` threading in a follow-up once those files are free.
static CONFIGURED_EFFECT_SLOT_LIMITS: AtomicU16 =
    AtomicU16::new(pack_effect_slot_limits(EffectSlotLimits::CANONICAL_C4));

#[inline]
#[allow(clippy::cast_possible_truncation)]
pub(super) const fn pack_effect_slot_limits(limits: EffectSlotLimits) -> u16 {
    let clamped = EffectSlotLimits::clamped(limits.buff_limit, limits.debuff_reserved_slots);
    ((clamped.buff_limit as u16) << 8) | (clamped.debuff_reserved_slots as u16)
}

#[inline]
pub(super) const fn unpack_effect_slot_limits(packed: u16) -> EffectSlotLimits {
    EffectSlotLimits::clamped((packed >> 8) as usize, (packed & 0xFF) as usize)
}

#[inline]
pub(super) fn configured_effect_slot_limits() -> EffectSlotLimits {
    unpack_effect_slot_limits(CONFIGURED_EFFECT_SLOT_LIMITS.load(Ordering::Relaxed))
}

pub(super) fn set_configured_effect_slot_limits(limits: EffectSlotLimits) {
    CONFIGURED_EFFECT_SLOT_LIMITS.store(pack_effect_slot_limits(limits), Ordering::Relaxed);
}

/// Applies `incoming` to `effects` using C4 `CancelLesserEffect` and the
/// configured active-effect slot-pool limits.
///
/// Returns `None` if a stronger existing effect blocks `incoming`; otherwise returns
/// `Some(removed)` with any displaced or slot-evicted effects.
pub(super) fn apply_to_store(
    effects: &mut Vec<ActiveEffect>,
    next_seq: &mut u64,
    incoming: ActiveEffect,
    now_ms: u64,
) -> Option<Vec<ActiveEffect>> {
    apply_to_store_with_limits(
        effects,
        next_seq,
        incoming,
        now_ms,
        configured_effect_slot_limits(),
    )
}

/// Applies `incoming` to `effects` using explicit `EffectSlotLimits` (clamped).
pub(super) fn apply_to_store_with_limits(
    effects: &mut Vec<ActiveEffect>,
    next_seq: &mut u64,
    incoming: ActiveEffect,
    now_ms: u64,
    limits: EffectSlotLimits,
) -> Option<Vec<ActiveEffect>> {
    insert_into_store(effects, next_seq, incoming, now_ms, true, limits)
}

/// Inserts a persisted effect during relog restore without enforcing
/// `block_buff`/`block_debuff` so serialization order cannot drop saved effects.
pub(super) fn restore_to_store(
    effects: &mut Vec<ActiveEffect>,
    next_seq: &mut u64,
    incoming: ActiveEffect,
    now_ms: u64,
) -> Option<Vec<ActiveEffect>> {
    insert_into_store(
        effects,
        next_seq,
        incoming,
        now_ms,
        false,
        configured_effect_slot_limits(),
    )
}

fn insert_into_store(
    effects: &mut Vec<ActiveEffect>,
    next_seq: &mut u64,
    mut incoming: ActiveEffect,
    now_ms: u64,
    enforce_blocks: bool,
    limits: EffectSlotLimits,
) -> Option<Vec<ActiveEffect>> {
    let limits = EffectSlotLimits::clamped(limits.buff_limit, limits.debuff_reserved_slots);
    let mut removed = prune_expired(effects, now_ms);

    if enforce_blocks {
        let existing_imp = compute_impairments(effects, now_ms);
        if !can_apply_effect(&existing_imp, incoming.kind) {
            return None;
        }
    }

    let incoming_meta = incoming.as_stack_meta();
    let (displaced_indices, existing_metas) = if incoming.stack_family.is_none()
        && (l2_skills_core::skill_enchant::is_enchanted_skill_level(incoming.level)
            || effects.iter().any(|e| {
                e.stack_family.is_none()
                    && e.key == incoming.key
                    && l2_skills_core::skill_enchant::is_enchanted_skill_level(e.level)
            }))
    {
        let mut found = Vec::new();
        for (idx, entry) in effects.iter().enumerate() {
            if entry.stack_family.is_none() && entry.key == incoming.key {
                if entry.stack_order > incoming.stack_order {
                    return None;
                }
                found.push(idx);
                break;
            }
        }
        (found, None)
    } else {
        let metas: Vec<EffectStackMeta<'_>> =
            effects.iter().map(ActiveEffect::as_stack_meta).collect();
        let displaced = check_effect_displacement(&metas, &incoming_meta)?;
        (displaced, Some(metas))
    };

    let blocked_by_debuff_cap = match existing_metas {
        Some(metas) => incoming_blocked_by_debuff_cap_with_limits(
            &metas,
            &displaced_indices,
            &incoming_meta,
            limits,
        ),
        None if effects.len() >= limits.total_pool() => {
            let metas: Vec<EffectStackMeta<'_>> =
                effects.iter().map(ActiveEffect::as_stack_meta).collect();
            incoming_blocked_by_debuff_cap_with_limits(
                &metas,
                &displaced_indices,
                &incoming_meta,
                limits,
            )
        }
        None => false,
    };
    if blocked_by_debuff_cap {
        return None;
    }

    if !displaced_indices.is_empty() {
        let mut sorted = displaced_indices;
        sorted.sort_unstable();
        sorted.dedup();
        for idx in sorted.into_iter().rev() {
            removed.push(effects.remove(idx));
        }
    }

    if incoming.sequence == 0 {
        *next_seq = next_seq.saturating_add(1);
        incoming.sequence = *next_seq;
    } else {
        *next_seq = (*next_seq).max(incoming.sequence);
    }
    effects.push(incoming);

    let after_metas: Vec<EffectStackMeta<'_>> =
        effects.iter().map(ActiveEffect::as_stack_meta).collect();
    let evictions = if limits == EffectSlotLimits::CANONICAL_C4 {
        select_slot_evictions(&after_metas)
    } else {
        select_slot_evictions_with_limits(&after_metas, limits)
    };
    if !evictions.is_empty() {
        let mut sorted = evictions;
        sorted.sort_unstable();
        sorted.dedup();
        for idx in sorted.into_iter().rev() {
            removed.push(effects.remove(idx));
        }
    }

    Some(removed)
}

/// Resolves one C4 periodic effect tick (`HitRules.dotOf` / `C4SkillEffects.hotFromSkill`)
/// into wall-clock tick state. Damage/heal amount resolves by level first, then
/// the fixed amount, then the skill's power; zero/negative counts or amounts
/// yield no ticker.
pub(super) fn build_periodic_tick(
    tick: &ResolvedTick,
    level: i32,
    now_ms: u64,
    fallback_power: f64,
    default_interval_ms: u64,
) -> Option<PeriodicTick> {
    let by_level = if tick.amount_by_level.is_empty() {
        None
    } else {
        let idx = ((level.max(1) - 1) as usize).min(tick.amount_by_level.len() - 1);
        tick.amount_by_level.get(idx).copied()
    };
    let amount = tick.amount.or(by_level).unwrap_or(fallback_power);
    if !amount.is_finite() || amount <= 0.0 || tick.count <= 0 {
        return None;
    }
    let interval_ms = if tick.interval_ms > 0 {
        tick.interval_ms as u64
    } else {
        default_interval_ms
    }
    .max(1);
    Some(PeriodicTick {
        interval_ms,
        remaining: tick.count as u32,
        amount,
        next_at_ms: now_ms.saturating_add(interval_ms),
    })
}

/// Maps a raw wire skill level (`101..=130` Power / `141..=170` Cost) back to its
/// unenchanted base level for cleanse level-caps, periodic tick tables, and
/// stack-order comparison, while preserving the raw level in `ActiveEffect.level`.
pub(super) fn normalize_effect_base_level(
    world_data: &LoadedWorldData,
    skill_id: u32,
    raw_level: i32,
) -> i32 {
    if l2_skills_core::skill_enchant::is_enchanted_skill_level(raw_level)
        && let Some(ld) = world_data
            .skill_def(skill_id)
            .and_then(|d| d.resolve_level_def(raw_level))
    {
        return ld.level.max(1);
    }
    raw_level.max(1)
}

/// Builds an [`ActiveEffect`] from a skill's resolved [`SkillSemantic`].
///
/// Toggle effects are allowed to have `duration_ms == 0` (no expiry; the toggle
/// lifecycle owns switching them off); every non-toggle effect needs a duration.
pub(super) fn build_effect_from_semantic(
    skill_id: u32,
    level: i32,
    name: &str,
    duration_ms: u64,
    semantic: &SkillSemantic,
    now_ms: u64,
) -> Option<ActiveEffect> {
    build_effect_from_semantic_with_base_level(
        skill_id,
        level,
        level,
        name,
        duration_ms,
        semantic,
        now_ms,
    )
}

/// Variant of [`build_effect_from_semantic`] preserving raw wire `level` in
/// `ActiveEffect.level` while using `base_level` (+ normalized enchant step)
/// for stack-order comparison and periodic tick lookups.
pub(super) fn build_effect_from_semantic_with_base_level(
    skill_id: u32,
    level: i32,
    base_level: i32,
    name: &str,
    duration_ms: u64,
    semantic: &SkillSemantic,
    now_ms: u64,
) -> Option<ActiveEffect> {
    let is_toggle = semantic.operate_type.as_deref() == Some("toggle");
    if duration_ms == 0 && !is_toggle {
        return None;
    }
    let key = semantic.effect.as_deref()?.trim();
    if key.is_empty() {
        return None;
    }
    let kind = match semantic.effect_type.as_deref() {
        Some("debuff") => EffectKind::Debuff,
        Some("item_passive") => EffectKind::ItemPassive,
        _ => EffectKind::Buff,
    };
    let mut stats = Vec::new();
    let mut bool_stats = Vec::new();
    for (k, v) in &semantic.stats {
        match v {
            StatValue::Num(n) => {
                if n.is_finite() {
                    stats.push((k.clone(), *n));
                }
            }
            StatValue::Bool(b) => bool_stats.push((k.clone(), *b)),
            StatValue::Str(_) => {}
        }
    }
    if semantic.fatal_dot && !bool_stats.iter().any(|(k, _)| k == "fatalDot") {
        bool_stats.push(("fatalDot".to_string(), true));
    }
    let conditional_stats = semantic
        .conditional_stats
        .iter()
        .filter_map(|entry| {
            let stats: Vec<(String, f64)> = entry
                .stats
                .iter()
                .filter_map(|(key, value)| match value {
                    StatValue::Num(n) if n.is_finite() => Some((key.clone(), *n)),
                    _ => None,
                })
                .collect();
            if stats.is_empty() {
                return None;
            }
            Some(EffectConditionalStat {
                condition: entry.condition,
                requires: entry.requires.map(|req| EffectConditionalRequires {
                    armor_kind: req.armor_kind.map(str::to_string),
                    armor_kinds: req.armor_kinds.iter().map(|kind| (*kind).to_string()).collect(),
                    excluded_armor_kinds: req
                        .excluded_armor_kinds
                        .iter()
                        .map(|kind| (*kind).to_string())
                        .collect(),
                }),
                stats,
            })
        })
        .collect();
    let stack_family = semantic.stack_family.clone().or_else(|| {
        HP_REGEN_SKILL_IDS
            .contains(&skill_id)
            .then(|| "HP_REGEN_UP".to_string())
    });
    let stats_refs: Vec<(&str, f64)> = stats.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    let base_level = base_level.max(1);
    let enchant_step = l2_skills_core::skill_enchant::decode_enchant_level(level)
        .map(|(_, step)| step)
        .unwrap_or(0);
    let uses_level_fallback = semantic.stack_order.is_none()
        && !matches!(
            stack_family.as_deref(),
            Some("HP_REGEN_UP" | "SpeedUp" | "pAtk" | "pDef" | "pAtkSpeedUp" | "mAtkSpeedUp" | "mAtk")
        );
    let mut stack_order = resolve_effect_stack_order(
        semantic.stack_order,
        stack_family.as_deref(),
        &stats_refs,
        base_level,
    );
    if uses_level_fallback && enchant_step > 0 {
        stack_order += f64::from(enchant_step) * 0.001;
    }
    let category = semantic
        .effect_trait
        .as_deref()
        .unwrap_or(semantic.trait_name.as_str());
    let category = if category.is_empty() { key } else { category };
    let level = level.max(1);
    let fallback_power = semantic.power.unwrap_or(0.0);
    let dot = semantic
        .dot
        .as_ref()
        .and_then(|t| build_periodic_tick(t, base_level, now_ms, fallback_power, DOT_DEFAULT_INTERVAL_MS));
    let hot = semantic
        .hot
        .as_ref()
        .and_then(|t| build_periodic_tick(t, base_level, now_ms, fallback_power, HOT_DEFAULT_INTERVAL_MS));
    let mana_dot = semantic
        .mana_dot
        .as_ref()
        .and_then(|t| build_periodic_tick(t, base_level, now_ms, fallback_power, HOT_DEFAULT_INTERVAL_MS));
    let mana_hot = semantic
        .mana_hot
        .as_ref()
        .and_then(|t| build_periodic_tick(t, base_level, now_ms, fallback_power, HOT_DEFAULT_INTERVAL_MS));

    Some(ActiveEffect {
        key: key.to_string(),
        id: skill_id,
        level,
        name: if name.is_empty() {
            key.to_string()
        } else {
            name.to_string()
        },
        kind,
        category: category.to_string(),
        stack_family,
        stack_order,
        dispellable: if is_toggle {
            false
        } else {
            semantic.dispellable.unwrap_or(true)
        },
        toggle: is_toggle,
        stats,
        conditional_stats,
        bool_stats,
        dot,
        hot,
        mana_dot,
        mana_hot,
        source_id: 0,
        source_playable: false,
        expires_at_ms: if is_toggle && duration_ms == 0 {
            None
        } else {
            Some(now_ms.saturating_add(duration_ms))
        },
        sequence: 0,
    })
}

/// Computes accumulated [`EffectStatModifiers`] across all non-expired effects.
pub(super) fn compute_modifiers(effects: &[ActiveEffect], now_ms: u64) -> EffectStatModifiers {
    let mut mods = EffectStatModifiers::default();
    for eff in effects {
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        for (k, v) in &eff.stats {
            mods.apply_stat(k, *v);
        }
        for (k, v) in &eff.bool_stats {
            if k == "hitMainTarget" {
                mods.apply_stat(k, if *v { 1.0 } else { 0.0 });
            }
        }
    }
    mods
}

/// Evaluates positional `situational_stats` (e.g. Focus Chance 356 / Focus Death 355)
/// from all non-expired active effects for the given relative position (`front`/`side`/`behind`)
/// and equipped weapon kind.
pub(super) fn compute_situational_modifiers(
    world_data: &LoadedWorldData,
    effects: &[ActiveEffect],
    now_ms: u64,
    position: &str,
    weapon_kind: l2_hot_combat_core::WeaponKind,
) -> EffectStatModifiers {
    let mut mods = EffectStatModifiers::default();
    let kind_str = match weapon_kind {
        l2_hot_combat_core::WeaponKind::Knife => "Weapon.Knife",
        l2_hot_combat_core::WeaponKind::Sword => "Weapon.Sword",
        l2_hot_combat_core::WeaponKind::Blunt => "Weapon.Blunt",
        l2_hot_combat_core::WeaponKind::Pole => "Weapon.Pole",
        l2_hot_combat_core::WeaponKind::Bow => "Weapon.Bow",
        l2_hot_combat_core::WeaponKind::Dual => "Weapon.Dual",
        l2_hot_combat_core::WeaponKind::DualFist => "Weapon.DualFist",
        l2_hot_combat_core::WeaponKind::Fist => "Weapon.Fist",
        _ => "",
    };
    for eff in effects {
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        let Some(def) = world_data.skill_def(eff.id) else {
            continue;
        };
        let Some(lv) = def.resolve_level_def(eff.level) else {
            continue;
        };
        let sem = l2_skills_core::skill_rules::resolve_rule(
            eff.id as i32,
            lv.level,
            &def.name,
            lv.power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );
        for sit in &sem.situational_stats {
            if !sit.position.eq_ignore_ascii_case(position) {
                continue;
            }
            if !sit.weapon_kinds.is_empty()
                && !sit.weapon_kinds.iter().any(|wk| wk.eq_ignore_ascii_case(kind_str))
            {
                continue;
            }
            for (k, v) in &sit.stats {
                if let l2_skills_core::skill_rules::StatValue::Num(n) = v {
                    mods.apply_stat(k, *n);
                }
            }
        }
    }
    mods
}

/// Computes the C4 abnormal-effect visual bitmask for `CharInfo`/`UserInfo`/`NpcInfo`.
pub(super) fn compute_abnormal_mask(effects: &[ActiveEffect], now_ms: u64) -> u32 {
    let mut mask = 0u32;
    for eff in effects {
        if eff.kind != EffectKind::Debuff {
            continue;
        }
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        mask |= abnormal_mask_for_key(&eff.key) | abnormal_mask_for_key(&eff.category);
    }
    mask
}

/// Derives C4 control impairments and block flags from active effects at `now_ms`.
pub(super) fn compute_impairments(effects: &[ActiveEffect], now_ms: u64) -> EffectImpairments {
    let mut imp = EffectImpairments::default();
    for eff in effects {
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        // Self-buffs like Vengeance (368) carry `immobile: true`, and block flags
        // (`blockBuff`, `blockDebuff`, `blockControl`, `blockHp`, `blockMp`) may
        // originate from buffs, passives, or debuffs.
        for (k, v) in &eff.bool_stats {
            if eff.kind == EffectKind::Debuff
                || matches!(
                    k.as_str(),
                    "immobile"
                        | "blockControl"
                        | "blockBuff"
                        | "blockDebuff"
                        | "blockHp"
                        | "blockMp"
                        | "preserveAbnormal"
                )
            {
                imp.absorb_bool_stat(k, *v);
            }
        }
        for (k, v) in &eff.stats {
            if k == "immobile" && v.is_finite() && *v != 0.0 {
                imp.immobile = true;
            }
        }
        match eff.id {
            4108 | 4689 => imp.block_control = true,
            4122 | 4679 => imp.block_debuff = true,
            4390 => {
                imp.block_buff = true;
                imp.block_debuff = true;
            }
            _ => {}
        }
        if eff.kind != EffectKind::Debuff {
            continue;
        }
        // Instant hate-shuffle / distrust skills (2/12/2074/1163/3581) are not
        // persistent `p_confuse` debuffs and must not trigger NPC confusion AI.
        if matches!(eff.id, 2 | 12 | 2074 | 1163 | 3581) {
            continue;
        }
        if eff.stack_family.as_deref() == Some("turn_stone")
            || matches!(
                eff.id,
                367 | 4111 | 4383 | RAID_PETRIFICATION_SKILL_ID | 4578 | 4616
            )
        {
            imp.absorb_control("petrification", "paralyze");
        } else {
            imp.absorb_control(&eff.key, &eff.category);
        }
    }
    imp
}

/// Returns the player's effective `(area_damage_mul, area_damage_diff)` from
/// active effects (`p_area_damage`).
pub(super) fn player_area_damage_modifiers(session: &ConnSession, now_ms: u64) -> (f64, f64) {
    if session.effects.is_empty() {
        return (1.0, 0.0);
    }
    let mods = compute_modifiers(&session.effects, now_ms);
    (mods.area_damage_mul, mods.area_damage_diff)
}

/// Zeroes passive HP/MP regen rates while `p_block_getdamage` (`block_hp` / `block_mp`)
/// is active on the session.
pub(super) fn gate_regen_by_block_flags(
    session: &ConnSession,
    now_ms: u64,
    hp_regen: f64,
    mp_regen: f64,
) -> (f64, f64) {
    let imp = player_impairments(session, now_ms);
    (
        if can_change_hp(&imp) { hp_regen } else { 0.0 },
        if can_change_mp(&imp) { mp_regen } else { 0.0 },
    )
}

/// Applies `hot_world.set_regen` for `entity_id` after gating HP/MP regen through
/// active `p_block_getdamage` flags at `now_ms`.
pub(super) fn set_player_regen_gated_at(
    state: &mut WorldState,
    entity_id: u32,
    now_ms: u64,
    hp_regen: f64,
    mp_regen: f64,
    cp_regen: f64,
) {
    let (gated_hp, gated_mp) = state
        .char_to_conn
        .get(&i64::from(entity_id))
        .and_then(|cid| state.sessions.get(cid))
        .map(|s| gate_regen_by_block_flags(s, now_ms, hp_regen, mp_regen))
        .unwrap_or((hp_regen, mp_regen));
    let _ = state
        .hot_world
        .set_regen(entity_id, gated_hp as f32, gated_mp as f32, cp_regen as f32);
}

/// Convenience wrapper for call sites that do not hold an explicit tick timestamp.
pub(super) fn set_player_regen_gated(
    state: &mut WorldState,
    entity_id: u32,
    hp_regen: f64,
    mp_regen: f64,
    cp_regen: f64,
) {
    let now_ms = state.wall_clock.now_ms();
    set_player_regen_gated_at(state, entity_id, now_ms, hp_regen, mp_regen, cp_regen);
}

pub(super) fn player_impairments(session: &ConnSession, now_ms: u64) -> EffectImpairments {
    let mut imp = compute_impairments(&session.effects, now_ms);
    imp.fake_death = super::toggle_skills::is_fake_dead(session);
    imp
}

/// `EffectRestrictions.canUseBasicAction` (`disabled` / control / Fake Death):
/// `BasicAction`, `Select` and `SocialAction` reject blocked actors with
/// `ActionFailed` (TON14/L2Solo#277).
pub(super) fn basic_action_blocked(session: &ConnSession, now_ms: u64) -> bool {
    !l2_hot_combat_core::can_use_basic_action(&player_impairments(session, now_ms))
}

pub(super) fn npc_impairments(state: &WorldState, npc_id: u32, now_ms: u64) -> EffectImpairments {
    state
        .npc_world
        .npc_effects
        .get(&npc_id)
        .map(|effects| compute_impairments(effects, now_ms))
        .unwrap_or_default()
}

/// Trait resist keys (`HitRules.resistStats`): shock -> stun, banes -> cancel.
fn trait_resist_keys(effect_trait: Option<&str>, trait_name: &str) -> (String, String) {
    let raw = effect_trait
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(trait_name)
        .trim()
        .to_ascii_lowercase();
    match raw.as_str() {
        "shock" => ("stunresist".to_string(), "stunvuln".to_string()),
        "warrior_bane" | "mage_bane" => ("cancelresist".to_string(), "cancelvuln".to_string()),
        other => (format!("{other}resist"), format!("{other}vuln")),
    }
}

#[cfg(test)]
pub(super) fn trait_resist_modifier_for_test(
    state: &WorldState,
    target_id: u32,
    trait_name: &str,
    now_ms: u64,
) -> f64 {
    let Some(&conn_id) = state.char_to_conn.get(&i64::from(target_id)) else {
        return 1.0;
    };
    let Some(s) = state.sessions.get(&conn_id) else {
        return 1.0;
    };
    let gs = s.actor.as_ref().map(|a| &a.gear_stats);
    trait_resist_modifier_for(&s.effects, now_ms, Some(trait_name), trait_name, gs, (0., 1.))
}

/// Target's trait resistance multiplier from active effect stats
/// (`max(0, 1 - resist/100) * max(0, vulnerability)`).
fn trait_resist_modifier_for(
    effects: &[ActiveEffect],
    now_ms: u64,
    effect_trait: Option<&str>,
    trait_name: &str,
    gear_stats: Option<&super::stat_sources::GearCombatMultipliers>,
    passive: (f64, f64),
) -> f64 {
    if effects.is_empty() && gear_stats.is_none() {
        return trait_resist_modifier(passive.0, passive.1);
    }
    let (resist_key, vuln_key) = trait_resist_keys(effect_trait, trait_name);
    let mut resist = passive.0;
    let mut vuln = passive.1 * gear_stats
        .map(|g| g.trait_mods.trait_vuln_mul(&vuln_key))
        .unwrap_or(1.0)
        ;
    for eff in effects {
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        for (k, v) in &eff.stats {
            if !v.is_finite() {
                continue;
            }
            if k.eq_ignore_ascii_case(&resist_key) {
                resist += *v;
            } else if k.eq_ignore_ascii_case(&vuln_key) {
                vuln *= *v;
            }
        }
    }
    trait_resist_modifier(resist, vuln)
}

struct EffectTargetLandInfo {
    level: f64,
    m_def: f64,
    base_str: f64,
    base_dex: f64,
    base_con: f64,
    base_int: f64,
    base_men: f64,
    base_wit: f64,
    trait_resist_modifier: f64,
    debuff_vuln_mul: f64,
    abnormal_rate_limit: bool,
    is_attackable_npc: bool,
    is_undead: bool,
    npc_race: String,
}

fn effect_target_land_info(
    world_data: &LoadedWorldData,
    state: &WorldState,
    target_id: u32,
    now_ms: u64,
    effect_trait: Option<&str>,
    trait_name: &str,
) -> Option<EffectTargetLandInfo> {
    if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        let tmpl = &npc.template;
        let effs = state
            .npc_world
            .npc_effects
            .get(&target_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mods = compute_modifiers(effs, now_ms);
        let passive = &tmpl.passive_abnormal_mods;
        return Some(EffectTargetLandInfo {
            level: f64::from(tmpl.level.max(1)),
            m_def: (tmpl.m_def * mods.m_def_mul + mods.m_def_add).max(1.),
            base_str: f64::from(apply_base_stat_mod(tmpl.base_str, mods.str_add, mods.str_mul)),
            base_dex: f64::from(apply_base_stat_mod(tmpl.base_dex, mods.dex_add, mods.dex_mul)),
            base_con: f64::from(apply_base_stat_mod(tmpl.base_con, mods.con_add, mods.con_mul)),
            base_int: f64::from(apply_base_stat_mod(tmpl.base_int, mods.int_add, mods.int_mul)),
            base_men: f64::from(apply_base_stat_mod(tmpl.base_men, mods.men_add, mods.men_mul)),
            base_wit: f64::from(apply_base_stat_mod(tmpl.base_wit, mods.wit_add, mods.wit_mul)),
            trait_resist_modifier: trait_resist_modifier_for(
                effs,
                now_ms,
                effect_trait,
                trait_name,
                None,
                world_data.npc_effect_traits.terms(
                    tmpl.self_id,
                    effect_trait.filter(|s| !s.trim().is_empty()).unwrap_or(trait_name).trim(),
                ),
            ),
            debuff_vuln_mul: (mods.debuff_vuln_mul * passive.debuff_vuln_mul).max(0.0),
            abnormal_rate_limit: mods.abnormal_rate_limit || passive.abnormal_rate_limit,
            is_attackable_npc: tmpl.is_attackable(),
            is_undead: tmpl.undead,
            npc_race: tmpl.race.clone(),
        });
    }
    if let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) {
        let session = state.sessions.get(&target_conn)?;
        let actor = session.actor.as_ref()?;
        let mods = compute_modifiers(&session.effects, now_ms);
        let tmpl = world_data.static_world.get_class_template(actor.class_id as u32);
        let (base_str, base_dex, base_con, base_int, base_men, base_wit) = tmpl
            .map(|t| (t.base_str, t.base_dex, t.base_con, t.base_int, t.base_men, t.base_wit))
            .unwrap_or((40.0, 30.0, 43.0, 21.0, 25.0, 11.0));
        return Some(EffectTargetLandInfo {
            level: f64::from(actor.level.max(1)),
            m_def: actor.combat.m_def,
            base_str: f64::from(apply_base_stat_mod(
                base_str as i32,
                mods.str_add,
                mods.str_mul,
            )),
            base_dex: f64::from(apply_base_stat_mod(
                base_dex as i32,
                mods.dex_add,
                mods.dex_mul,
            )),
            base_con: f64::from(apply_base_stat_mod(
                base_con as i32,
                mods.con_add,
                mods.con_mul,
            )),
            base_int: f64::from(apply_base_stat_mod(
                base_int as i32,
                mods.int_add,
                mods.int_mul,
            )),
            base_men: f64::from(apply_base_stat_mod(
                base_men as i32,
                mods.men_add,
                mods.men_mul,
            )),
            base_wit: f64::from(apply_base_stat_mod(
                base_wit as i32,
                mods.wit_add,
                mods.wit_mul,
            )),
            trait_resist_modifier: trait_resist_modifier_for(
                &session.effects,
                now_ms,
                effect_trait,
                trait_name,
                Some(&actor.gear_stats),
                (0., 1.),
            ),
            debuff_vuln_mul: actor.combat.debuff_vuln_mul.max(0.0),
            abnormal_rate_limit: mods.abnormal_rate_limit,
            is_attackable_npc: false,
            is_undead: false,
            npc_race: String::new(),
        });
    }
    #[cfg(feature = "bots")]
    {
        let family = effect_trait.filter(|s| !s.trim().is_empty()).unwrap_or(trait_name).trim();
        let stats = super::bots::aid::hostile::resistance(world_data, state, target_id, family)?;
        Some(EffectTargetLandInfo {
            level: f64::from(stats.level),
            m_def: stats.m_def,
            base_str: f64::from(stats.physical[0]),
            base_dex: f64::from(stats.physical[1]),
            base_int: f64::from(stats.physical[2]),
            abnormal_rate_limit: stats.abnormal_rate_limit,
            npc_race: String::new(),
            base_con: f64::from(stats.base[0]),
            base_men: f64::from(stats.base[1]),
            base_wit: f64::from(stats.base[2]),
            trait_resist_modifier: stats.factor,
            debuff_vuln_mul: stats.vulnerability,
            is_attackable_npc: false,
            is_undead: false,
        })
    }
    #[cfg(not(feature = "bots"))]
    None
}

fn caster_land_stats(state: &WorldState, caster_id: u32) -> Option<(f64, f64)> {
    if let Some(conn) = state.char_to_conn.get(&i64::from(caster_id)) {
        if let Some(actor) = state.sessions.get(conn).and_then(|s| s.actor.as_ref()) {
            return Some((f64::from(actor.level.max(1)), actor.combat.m_atk));
        }
    }
    let npc = state.npc_world.npcs.get(&caster_id)?;
    Some((f64::from(npc.template.level.max(1)), npc.template.m_atk))
}

#[cfg(test)]
pub(super) fn effect_target_land_info_for_test(
    world_data: &LoadedWorldData,
    state: &WorldState,
    target_id: u32,
    now_ms: u64,
) -> Option<f64> {
    effect_target_land_info(world_data, state, target_id, now_ms, None, "").map(|i| i.debuff_vuln_mul)
}

#[cfg(test)]
pub(super) fn caster_land_stats_for_test(state: &WorldState, caster_id: u32) -> Option<(f64, f64)> {
    caster_land_stats(state, caster_id)
}

fn emit_caster_attack_failed(state: &mut WorldState, caster_id: u32, outbound: &mut Vec<OutboundCmd>) {
    if let Some(&caster_conn) = state.char_to_conn.get(&i64::from(caster_id)) {
        let msg = encode_console_text(CONSOLE_ATTACK_FAILED, &[]);
        queue_send(&mut state.sessions, caster_conn, &msg, outbound);
    }
}

fn emit_caster_effect_resisted(
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: i32,
    skill_level: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(&caster_conn) = state.char_to_conn.get(&i64::from(caster_id)) else {
        return;
    };
    let target_name = state
        .char_to_conn
        .get(&i64::from(target_id))
        .and_then(|conn| state.sessions.get(conn))
        .and_then(|s| s.actor.as_ref().map(|a| a.name.clone()))
        .or_else(|| super::bots::bot_display_name(state, target_id))
        .or_else(|| {
            state
                .npc_world
                .npcs
                .get(&target_id)
                .map(|n| n.template.name.clone())
        })
        .unwrap_or_default();
    let msg = encode_console_text(
        resisted_skill_sysmsg_id(),
        &[
            ConsoleParam::Text(&target_name),
            ConsoleParam::Skill {
                id: skill_id,
                level: skill_level,
            },
        ],
    );
    queue_send(&mut state.sessions, caster_conn, &msg, outbound);
}

/// Rolls an offensive effect's C4 land chance (`HitRules.effectLandChance`) and
/// returns `true` when it lands. Self/party buffs and non-offensive effects do
/// not roll. On a resisted roll the caster receives SystemMessage 139
/// (`$c1 has resisted your $s2.`).
#[allow(clippy::too_many_arguments)]
pub(super) fn roll_effect_land(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: i32,
    skill_level: i32,
    magic: bool,
    semantic: &SkillSemantic,
    level_magic_level: Option<i32>,
    suppress_loaded_shot: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    roll_effect_land_from(
        world_data, state, caster_id, target_id, skill_id, skill_level, magic, semantic, level_magic_level,
        suppress_loaded_shot, None, now_ms, outbound,
    )
}

/// A paid cast by an actor without a connection has no session from
/// which to read stats or shots. Use its own values for the same roll.
pub(super) struct EffectCaster {
    pub level: f64,
    pub m_atk: f64,
    pub shots: l2_hot_combat_core::shots::LoadedShots,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn roll_effect_land_from(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: i32,
    skill_level: i32,
    magic: bool,
    semantic: &SkillSemantic,
    level_magic_level: Option<i32>,
    suppress_loaded_shot: bool,
    source: Option<EffectCaster>,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let is_offensive = semantic.target != "self"
        && semantic.skill_type != "seed"
        && semantic.effect_type.as_deref() != Some("buff");
    if !is_offensive {
        return true;
    }
    let effect = semantic.effect.as_deref().unwrap_or("");
    let effect_trait = semantic.effect_trait.as_deref().filter(|s| !s.trim().is_empty());
    let trait_name = semantic.trait_name.as_str();
    let Some(target_info) = effect_target_land_info(
        world_data,
        state,
        target_id,
        now_ms,
        effect_trait,
        trait_name,
    ) else {
        return true;
    };
    let race_rejected = l2_skills_core::lifecycle::required_target_race(semantic.undead_only, None)
        .is_some_and(|req| {
            !l2_skills_core::lifecycle::target_race_satisfied(
                req,
                &target_info.npc_race,
                target_info.is_undead,
            )
        });
    if (semantic.mob_only && !target_info.is_attackable_npc) || race_rejected {
        emit_caster_attack_failed(state, caster_id, outbound);
        return false;
    }
    let Some((attacker_level, attacker_m_atk)) = source.as_ref()
        .map(|c| (c.level, c.m_atk))
        .or_else(|| caster_land_stats(state, caster_id))
    else {
        return true;
    };
    let effective_trait = effect_trait.unwrap_or(trait_name);
    let effect_depend =
        resolve_effect_level_depend(semantic.level_depend, effect, effective_trait, trait_name);
    let resist_stat = debuff_resist_stat_code(effective_trait, effect);
    // `HitRules.effectLandChance`: loaded shot flags transform the land rate
    // (150 soulshot/spiritshot, 200 blessed); the flags are read before the
    // landing branch clears them.
    let (shot_ss, shot_sps, shot_blessed) = if suppress_loaded_shot {
        (false, false, false)
    } else {
        let shots = source.map(|c| c.shots)
            .unwrap_or_else(|| super::shots::loaded_shots_for_actor(state, caster_id));
        (shots.soulshot, shots.spiritshot, shots.blessed_active())
    };
    let (stat_code, stat_val) = match resist_stat {
        STAT_STR => (STAT_STR, js_round(target_info.base_str).clamp(0.0, 99.0) as i32),
        STAT_DEX => (STAT_DEX, js_round(target_info.base_dex).clamp(0.0, 99.0) as i32),
        STAT_CON => (STAT_CON, js_round(target_info.base_con).clamp(0.0, 99.0) as i32),
        STAT_INT => (STAT_INT, js_round(target_info.base_int).clamp(0.0, 99.0) as i32),
        STAT_MEN => (STAT_MEN, js_round(target_info.base_men).clamp(0.0, 99.0) as i32),
        STAT_WIT => (STAT_WIT, js_round(target_info.base_wit).clamp(0.0, 99.0) as i32),
        _ => (STAT_NONE, 20),
    };
    let incoming_kind = if semantic.effect_type.as_deref() == Some("item_passive") {
        EffectKind::ItemPassive
    } else {
        EffectKind::Debuff
    };
    let cat_mods = EffectStatModifiers {
        debuff_vuln_mul: target_info.debuff_vuln_mul,
        ..EffectStatModifiers::default()
    };
    let resist_mod = target_info.trait_resist_modifier * cat_mods.abnormal_vuln_for_kind(incoming_kind);
    let raw_chance = calc_skill_effect_success_rate(
        semantic.base_land_rate.unwrap_or(100.0),
        magic,
        attacker_m_atk,
        target_info.m_def,
        shot_ss,
        shot_sps,
        shot_blessed,
        attacker_level,
        target_info.level,
        level_magic_level
            .map(f64::from)
            .or(semantic.magic_level)
            .unwrap_or(0.0),
        effect_depend,
        resist_mod,
        stat_code,
        stat_val,
    );
    let chance = l2_hot_combat_core::apply_abnormal_rate_limit(
        raw_chance,
        target_info.abnormal_rate_limit && incoming_kind == EffectKind::Debuff,
    );
    let roll = state.npc_world.rng.next_f64();
    if chance > 0.0 && chance >= roll * 100.0 {
        return true;
    }
    emit_caster_effect_resisted(
        state,
        caster_id,
        target_id,
        skill_id,
        skill_level,
        outbound,
    );
    false
}

/// Maps an elemental seed skill id (`1285`/`1286`/`1287`) to its element name.
pub(super) fn seed_element_for_skill(skill_id: u32) -> Option<&'static str> {
    match skill_id {
        1285 => Some("fire"),
        1286 => Some("water"),
        1287 => Some("wind"),
        _ => None,
    }
}

/// Drops expired seeds and any seed whose corresponding buff effect (`1285`-`1287`) is no longer active.
pub(super) fn sync_elemental_seeds_with_effects(
    seeds: &mut Vec<(String, u64)>,
    effects: &[ActiveEffect],
    now_ms: u64,
) {
    if seeds.is_empty() {
        return;
    }
    seeds.retain(|(elem, exp)| {
        *exp > now_ms
            && effects.iter().any(|e| {
                e.expires_at_ms.is_none_or(|ee| ee > now_ms)
                    && seed_element_for_skill(e.id) == Some(elem.as_str())
            })
    });
}

/// Removes visual seed effects (`1285`-`1287`) whose element is no longer present in `seeds`.
pub(super) fn remove_consumed_seed_effects(
    effects: &mut Vec<ActiveEffect>,
    seeds: &[(String, u64)],
    now_ms: u64,
) -> bool {
    let before = effects.len();
    effects.retain(|e| {
        if let Some(elem) = seed_element_for_skill(e.id) {
            seeds.iter().any(|(se, exp)| *exp > now_ms && se == elem)
        } else {
            true
        }
    });
    effects.len() != before
}

/// C4 abnormal/slot level (`1..=9`) for Negate/Cancel filtering, decoupled from
/// `SkillSemantic::stack_order` replacement priorities (`runSpdAdd`, `reflectDam`, etc.).
pub(super) fn effect_slot_level(world_data: &LoadedWorldData, e: &ActiveEffect) -> i64 {
    let base_lv = normalize_effect_base_level(world_data, e.id, e.level);
    if let Some(def) = world_data.skill_def(e.id) {
        let lv = def.resolve_level_def(e.level);
        let power = lv.map(|l| l.power).unwrap_or(0.0);
        let max_lv = def
            .levels
            .iter()
            .copied()
            .filter(|&l| !l2_skills_core::skill_enchant::is_enchanted_skill_level(l))
            .max()
            .unwrap_or(base_lv);
        let sem = resolve_rule(
            e.id as i32,
            e.level,
            &def.name,
            power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );
        return l2_skills_core::skill_rules::abnormal_slot_level(
            e.id as i32,
            base_lv,
            sem.effect.as_deref(),
            &sem.trait_name,
            max_lv,
        );
    }
    i64::from(base_lv)
}

/// Returns earliest expiration timestamp in `effects`, if any.
pub(super) fn next_expiry_ms(effects: &[ActiveEffect]) -> Option<u64> {
    effects.iter().filter_map(|e| e.expires_at_ms).min()
}

/// Builds `(skill_id, level, duration_sec)` triples matching `EffectStore.packetEffects`.
pub(super) fn collect_packet_effect_triples(
    effects: &[ActiveEffect],
    now_ms: u64,
    include_short_buffs: bool,
    limit: usize,
) -> Vec<i32> {
    let active: Vec<&ActiveEffect> = effects
        .iter()
        .filter(|e| e.kind != EffectKind::ItemPassive)
        .filter(|e| e.expires_at_ms.is_none_or(|exp| exp > now_ms))
        .filter(|e| include_short_buffs || e.stack_family.as_deref() != Some("life_force_orc"))
        .collect();
    if active.is_empty() {
        return Vec::new();
    }
    let metas: Vec<EffectStackMeta<'_>> = active.iter().map(|e| e.as_stack_meta()).collect();
    let order = ordered_effect_indices(&metas);
    let mut triples = Vec::with_capacity(order.len());
    for idx in order {
        let eff = active[idx];
        let dur_sec = match eff.expires_at_ms {
            None if eff.toggle => i32::MAX,
            None => 0,
            Some(exp) => ((exp.saturating_sub(now_ms) as f64) / 1000.0).round() as i32,
        };
        if dur_sec > 0 {
            triples.push([eff.id as i32, eff.level, dur_sec]);
        }
    }
    let limited = limit_packet_effects(&triples, limit);
    let mut flat = Vec::with_capacity(limited.len() * 3);
    for t in limited {
        flat.extend_from_slice(&t);
    }
    flat
}

pub(super) fn build_abnormal_status_update_packet(effects: &[ActiveEffect], now_ms: u64) -> Vec<u8> {
    let entries = collect_packet_effect_triples(effects, now_ms, false, SELF_PACKET_LIMIT);
    encode_abnormal_status_update(&entries)
}

pub(super) fn build_short_buff_status_update_packet(
    effects: &[ActiveEffect],
    now_ms: u64,
) -> Vec<u8> {
    let active: Vec<&ActiveEffect> = effects
        .iter()
        .filter(|e| e.kind != EffectKind::Debuff)
        .filter(|e| e.stack_family.as_deref() == Some("life_force_orc"))
        .filter(|e| e.expires_at_ms.is_none_or(|exp| exp > now_ms))
        .collect();
    if active.is_empty() {
        return encode_short_buff_status_update(0, 0, 0);
    }
    let metas: Vec<EffectStackMeta<'_>> = active.iter().map(|e| e.as_stack_meta()).collect();
    let order = ordered_effect_indices(&metas);
    if let Some(&idx) = order.first() {
        let eff = active[idx];
        let rem_sec = eff
            .expires_at_ms
            .map(|exp| ((exp.saturating_sub(now_ms) as f64) / 1000.0).round() as i32)
            .unwrap_or(0)
            .max(0);
        return encode_short_buff_status_update(eff.id as i32, eff.level, rem_sec);
    }
    encode_short_buff_status_update(0, 0, 0)
}

/// JS-compatible `conditionalStats` array for one active effect
/// (`EffectStore.normalize` shape: `{condition, requires, stats}`).
fn conditional_stats_to_json(eff: &ActiveEffect) -> OutJson {
    OutJson::Array(
        eff.conditional_stats
            .iter()
            .map(|entry| {
                let mut cond = Vec::new();
                if let Some(v) = entry.condition.actor_hp_percent_at_most {
                    cond.push(("actorHpPercentAtMost".to_string(), OutJson::Number(v)));
                }
                if let Some(v) = entry.condition.moving {
                    cond.push(("moving".to_string(), OutJson::Bool(v)));
                }
                if let Some(v) = entry.condition.seated {
                    cond.push(("seated".to_string(), OutJson::Bool(v)));
                }
                if let Some(v) = entry.condition.walking {
                    cond.push(("walking".to_string(), OutJson::Bool(v)));
                }
                let requires = match &entry.requires {
                    Some(req) => {
                        let mut fields = Vec::new();
                        if let Some(kind) = &req.armor_kind {
                            fields.push(("armorKind".to_string(), OutJson::String(kind.clone())));
                        }
                        if !req.armor_kinds.is_empty() {
                            fields.push((
                                "armorKinds".to_string(),
                                OutJson::Array(
                                    req.armor_kinds
                                        .iter()
                                        .map(|kind| OutJson::String(kind.clone()))
                                        .collect(),
                                ),
                            ));
                        }
                        if !req.excluded_armor_kinds.is_empty() {
                            fields.push((
                                "excludedArmorKinds".to_string(),
                                OutJson::Array(
                                    req.excluded_armor_kinds
                                        .iter()
                                        .map(|kind| OutJson::String(kind.clone()))
                                        .collect(),
                                ),
                            ));
                        }
                        OutJson::Object(fields)
                    }
                    None => OutJson::Null,
                };
                let stats = OutJson::Object(
                    entry
                        .stats
                        .iter()
                        .map(|(k, v)| (k.clone(), OutJson::Number(*v)))
                        .collect(),
                );
                OutJson::Object(vec![
                    ("condition".to_string(), OutJson::Object(cond)),
                    ("requires".to_string(), requires),
                    ("stats".to_string(), stats),
                ])
            })
            .collect(),
    )
}

/// Parses one saved effect's `conditionalStats` array back into conditional
/// stat blocks (missing/invalid entries are ignored, older rows stay valid).
fn parse_conditional_stats(
    obj: &std::collections::BTreeMap<String, JsonValue>,
) -> Vec<EffectConditionalStat> {
    let Some(entries) = obj.get("conditionalStats").and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        let Some(entry_obj) = entry.as_object() else {
            continue;
        };
        let Some(cond_obj) = entry_obj.get("condition").and_then(JsonValue::as_object) else {
            continue;
        };
        let condition = l2_skills_core::skill_rules::CondStatConditionDef {
            actor_hp_percent_at_most: cond_obj
                .get("actorHpPercentAtMost")
                .and_then(JsonValue::as_f64),
            moving: cond_obj.get("moving").and_then(JsonValue::as_bool),
            seated: cond_obj.get("seated").and_then(JsonValue::as_bool),
            walking: cond_obj.get("walking").and_then(JsonValue::as_bool),
        };
        let requires = entry_obj
            .get("requires")
            .and_then(JsonValue::as_object)
            .map(|req| EffectConditionalRequires {
                armor_kind: req
                    .get("armorKind")
                    .and_then(JsonValue::as_str)
                    .map(str::to_string),
                armor_kinds: req
                    .get("armorKinds")
                    .and_then(JsonValue::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(JsonValue::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                excluded_armor_kinds: req
                    .get("excludedArmorKinds")
                    .and_then(JsonValue::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(JsonValue::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        let mut stats = Vec::new();
        if let Some(stats_map) = entry_obj.get("stats").and_then(JsonValue::as_object) {
            for (k, v) in stats_map {
                if let Some(n) = v.as_f64() {
                    stats.push((k.clone(), n));
                }
            }
        }
        if stats.is_empty() {
            continue;
        }
        out.push(EffectConditionalStat {
            condition,
            requires,
            stats,
        });
    }
    out
}

/// Serializes active non-debuff, non-toggle buffs into JS-compatible `characters.effects` JSON.
const MAX_PERSISTED_TICK_INTERVAL_MS: u64 = 3_600_000;
const MAX_PERSISTED_TICK_REMAINING: u32 = 1_000;

fn periodic_tick_to_json(tick: &PeriodicTick, now_ms: u64, unix_ms: u64) -> OutJson {
    let next_abs = unix_ms.saturating_add(tick.next_at_ms.saturating_sub(now_ms));
    OutJson::Object(vec![
        ("intervalMs".to_string(), OutJson::Number(tick.interval_ms.min(MAX_PERSISTED_TICK_INTERVAL_MS) as f64)),
        ("remaining".to_string(), OutJson::Number(f64::from(tick.remaining.min(MAX_PERSISTED_TICK_REMAINING)))),
        ("amount".to_string(), OutJson::Number(tick.amount)),
        ("nextAt".to_string(), OutJson::Number(next_abs as f64)),
    ])
}

fn parse_periodic_tick_json(val: Option<&JsonValue>, now_ms: u64, unix_ms: u64) -> Option<PeriodicTick> {
    let obj = val?.as_object()?;
    let interval_ms = obj.get("intervalMs").and_then(JsonValue::as_f64).unwrap_or(0.0);
    let remaining = obj.get("remaining").and_then(JsonValue::as_f64).unwrap_or(0.0);
    let amount = obj.get("amount").and_then(JsonValue::as_f64).unwrap_or(0.0);
    if !interval_ms.is_finite()
        || interval_ms <= 0.0
        || interval_ms > MAX_PERSISTED_TICK_INTERVAL_MS as f64
        || !remaining.is_finite()
        || remaining <= 0.0
        || remaining > f64::from(MAX_PERSISTED_TICK_REMAINING)
        || !amount.is_finite()
        || amount <= 0.0
    {
        return None;
    }
    let next_abs = obj.get("nextAt").and_then(JsonValue::as_f64).unwrap_or(0.0);
    let delta_ms = if next_abs.is_finite() && next_abs > (unix_ms as f64) {
        ((next_abs - (unix_ms as f64)).round() as u64).min(MAX_PERSISTED_TICK_INTERVAL_MS)
    } else {
        interval_ms.round() as u64
    };
    Some(PeriodicTick {
        interval_ms: (interval_ms.round() as u64).clamp(1, MAX_PERSISTED_TICK_INTERVAL_MS),
        remaining: (remaining.round() as u32).clamp(1, MAX_PERSISTED_TICK_REMAINING),
        amount,
        next_at_ms: now_ms.saturating_add(delta_ms.max(1)),
    })
}

pub(super) fn serialize_effects_json(effects: &[ActiveEffect], now_ms: u64) -> String {
    let unix_ms = unix_now_ms();
    let mut rows = Vec::new();
    for eff in effects {
        // Henna and the Q501 poison are reconstructed from their own tables.
        if eff.kind == EffectKind::ItemPassive || eff.key == super::alliance::POISON_KEY {
            continue;
        }
        let abs_expires_val = if eff.toggle {
            OutJson::Null
        } else {
            let Some(exp) = eff.expires_at_ms else {
                continue;
            };
            if exp <= now_ms {
                continue;
            }
            OutJson::Number(unix_ms.saturating_add(exp.saturating_sub(now_ms)) as f64)
        };
        let eff_type = if eff.kind == EffectKind::Debuff {
            "debuff"
        } else {
            "buff"
        };
        // Persist effect stats as one object that may contain booleans
        // (e.g. `physicalMute`, `magicMute`, `immobile`); keep both kinds.
        let mut stat_fields: Vec<(String, OutJson)> = eff
            .stats
            .iter()
            .map(|(k, v)| (k.clone(), OutJson::Number(*v)))
            .collect();
        for (k, v) in &eff.bool_stats {
            stat_fields.push((k.clone(), OutJson::Bool(*v)));
        }
        let stats_obj = OutJson::Object(stat_fields);
        let mut fields = vec![
            ("key".to_string(), OutJson::String(eff.key.clone())),
            ("id".to_string(), OutJson::Number(f64::from(eff.id))),
            ("level".to_string(), OutJson::Number(f64::from(eff.level))),
            ("type".to_string(), OutJson::String(eff_type.to_string())),
            ("name".to_string(), OutJson::String(eff.name.clone())),
            (
                "category".to_string(),
                OutJson::String(eff.category.clone()),
            ),
            (
                "stackFamily".to_string(),
                eff.stack_family
                    .as_ref()
                    .map(|s| OutJson::String(s.clone()))
                    .unwrap_or(OutJson::Null),
            ),
            ("stackOrder".to_string(), OutJson::Number(eff.stack_order)),
            ("dispellable".to_string(), OutJson::Bool(eff.dispellable)),
            ("toggle".to_string(), OutJson::Bool(eff.toggle)),
            ("stats".to_string(), stats_obj),
            (
                "conditionalStats".to_string(),
                conditional_stats_to_json(eff),
            ),
            ("expiresAt".to_string(), abs_expires_val),
            ("sequence".to_string(), OutJson::Number(eff.sequence as f64)),
            ("sourcePlayable".to_string(), OutJson::Bool(eff.source_playable)),
        ];
        if let Some(ref tick) = eff.dot {
            fields.push(("dot".to_string(), periodic_tick_to_json(tick, now_ms, unix_ms)));
        }
        if let Some(ref tick) = eff.hot {
            fields.push(("hot".to_string(), periodic_tick_to_json(tick, now_ms, unix_ms)));
        }
        if let Some(ref tick) = eff.mana_dot {
            fields.push(("manaDot".to_string(), periodic_tick_to_json(tick, now_ms, unix_ms)));
        }
        if let Some(ref tick) = eff.mana_hot {
            fields.push(("manaHot".to_string(), periodic_tick_to_json(tick, now_ms, unix_ms)));
        }
        fields.shrink_to_fit();
        rows.push(OutJson::Object(fields));
    }
    OutJson::Array(rows).to_json_string()
}

/// Restores non-expired active effects (buffs, debuffs, toggles, periodic ticks) from
/// `characters.effects` JSON (`CharacterStatus.restoreEffects`). Caller must invoke
/// `toggle_skills::rebuild_toggle_states_from_effects` so restored toggles resume upkeep.
pub(super) fn restore_effects_from_json(
    raw_json: &str,
    now_ms: u64,
    next_seq: &mut u64,
) -> Vec<ActiveEffect> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(JsonValue::Array(items)) = parse_json(trimmed) else {
        return Vec::new();
    };
    let unix_ms = unix_now_ms();
    let mut restored = Vec::new();
    for entry in items {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let eff_type = obj.get("type").and_then(JsonValue::as_str).unwrap_or("buff");
        let kind = if eff_type.eq_ignore_ascii_case("debuff") {
            EffectKind::Debuff
        } else {
            EffectKind::Buff
        };
        let toggle = obj
            .get("toggle")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        let key = obj
            .get("key")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .trim();
        let id = obj.get("id").and_then(JsonValue::as_u32).unwrap_or(0);
        if key.is_empty() || id == 0 || key == super::alliance::POISON_KEY {
            continue;
        }
        let expires_at_ms = if toggle {
            None
        } else {
            let abs_exp = obj
                .get("expiresAt")
                .and_then(JsonValue::as_f64)
                .unwrap_or(0.0);
            if !abs_exp.is_finite() || abs_exp <= (unix_ms as f64) {
                continue;
            }
            let remaining_ms = (abs_exp - (unix_ms as f64)).max(1.0).round() as u64;
            Some(now_ms.saturating_add(remaining_ms))
        };
        let level = obj.get("level").and_then(JsonValue::as_i64).unwrap_or(1) as i32;
        let name = obj
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or(key)
            .to_string();
        let category = obj
            .get("category")
            .and_then(JsonValue::as_str)
            .unwrap_or(key)
            .to_string();
        let stack_family = obj
            .get("stackFamily")
            .and_then(JsonValue::as_str)
            .map(str::to_string);
        let dispellable = if toggle {
            false
        } else {
            obj.get("dispellable")
                .and_then(JsonValue::as_bool)
                .unwrap_or(true)
        };
        let mut stats = Vec::new();
        let mut bool_stats = Vec::new();
        if let Some(stats_map) = obj.get("stats").and_then(JsonValue::as_object) {
            for (k, v) in stats_map {
                if let Some(n) = v.as_f64() {
                    if n.is_finite() {
                        stats.push((k.clone(), n));
                    }
                } else if let Some(b) = v.as_bool() {
                    bool_stats.push((k.clone(), b));
                }
            }
        }
        let conditional_stats = parse_conditional_stats(obj);
        let stats_refs: Vec<(&str, f64)> = stats.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        let stack_order = resolve_effect_stack_order(
            obj.get("stackOrder").and_then(JsonValue::as_f64),
            stack_family.as_deref(),
            &stats_refs,
            level,
        );
        let seq = obj
            .get("sequence")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v as u64)
            .unwrap_or(0);
        let dot = parse_periodic_tick_json(obj.get("dot"), now_ms, unix_ms);
        let hot = parse_periodic_tick_json(obj.get("hot"), now_ms, unix_ms);
        let mana_dot = parse_periodic_tick_json(obj.get("manaDot"), now_ms, unix_ms);
        let mana_hot = parse_periodic_tick_json(obj.get("manaHot"), now_ms, unix_ms);
        let source_playable = obj
            .get("sourcePlayable")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);

        let effect = ActiveEffect {
            key: key.to_string(),
            id,
            level: level.max(1),
            name,
            kind,
            category,
            stack_family,
            stack_order,
            dispellable,
            toggle,
            stats,
            conditional_stats,
            bool_stats,
            dot,
            hot,
            mana_dot,
            mana_hot,
            source_id: 0,
            source_playable,
            expires_at_ms,
            sequence: seq,
        };
        let _ = restore_to_store(&mut restored, next_seq, effect, now_ms);
    }
    restored
}

/// Summary returned by [`probe_effect_restore_roundtrip`].
#[derive(Clone, Debug, PartialEq)]
pub struct EffectRestoreProbe {
    pub persisted_keys: Vec<String>,
    pub restored_keys: Vec<String>,
    pub toggle_expires_is_none: bool,
    pub dot_preserved: bool,
    pub dot_interval_ms: u64,
    pub dot_remaining: u32,
    pub dot_amount: f64,
}

/// Summary returned by [`probe_effect_restore_before_userinfo`].
#[derive(Clone, Debug, PartialEq)]
pub struct EffectRestoreOrderProbe {
    pub restored_count: usize,
    pub p_def_without: f64,
    pub p_def_with: f64,
    pub abnormal_packet_opcode: Option<u8>,
    pub short_buff_packet_opcode: Option<u8>,
}

/// Runs the production `serialize_effects_json` -> `restore_effects_from_json`
/// pipeline over a mixed buff/debuff/toggle/DoT/expired-boundary fixture.
pub fn probe_effect_restore_roundtrip(now_ms: u64) -> EffectRestoreProbe {
    let mk = |key: &str,
              id: u32,
              kind: EffectKind,
              toggle: bool,
              expires_at_ms: Option<u64>,
              dot: Option<PeriodicTick>| ActiveEffect {
        key: key.to_string(),
        id,
        level: 1,
        name: key.to_string(),
        kind,
        category: key.to_string(),
        stack_family: Some(key.to_string()),
        stack_order: 1.0,
        dispellable: !toggle,
        toggle,
        stats: vec![("pDefAdd".to_string(), 10.0)],
        conditional_stats: Vec::new(),
        bool_stats: Vec::new(),
        dot,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: 1,
        source_playable: false,
        expires_at_ms,
        sequence: u64::from(id),
    };
    let dot_tick = PeriodicTick {
        interval_ms: 3_000,
        remaining: 4,
        amount: 18.0,
        next_at_ms: now_ms.saturating_add(1_500),
    };
    let input = vec![
        mk("buff1", 1001, EffectKind::Buff, false, Some(now_ms + 60_000), None),
        mk("debuff1", 1002, EffectKind::Debuff, false, Some(now_ms + 60_000), None),
        mk("toggle1", 1003, EffectKind::Buff, true, None, None),
        mk("dot1", 1004, EffectKind::Debuff, false, Some(now_ms + 12_000), Some(dot_tick)),
        mk("expired_boundary", 1005, EffectKind::Buff, false, Some(now_ms), None),
        mk("expired_past", 1006, EffectKind::Debuff, false, Some(now_ms.saturating_sub(100)), None),
    ];
    let serialized = serialize_effects_json(&input, now_ms);
    let persisted_keys: Vec<String> = parse_json(&serialized)
        .ok()
        .and_then(|v| v.as_array().map(|slice| slice.to_vec()))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| row.get("key").and_then(JsonValue::as_str).map(str::to_string))
        .collect();
    let mut seq = 100;
    let restored = restore_effects_from_json(&serialized, now_ms, &mut seq);
    let restored_keys: Vec<String> = restored.iter().map(|e| e.key.clone()).collect();
    let toggle_expires_is_none = restored
        .iter()
        .find(|e| e.key == "toggle1")
        .is_some_and(|e| e.toggle && e.expires_at_ms.is_none());
    let dot = restored.iter().find(|e| e.key == "dot1").and_then(|e| e.dot.as_ref());
    EffectRestoreProbe {
        persisted_keys,
        restored_keys,
        toggle_expires_is_none,
        dot_preserved: dot.is_some(),
        dot_interval_ms: dot.map_or(0, |t| t.interval_ms),
        dot_remaining: dot.map_or(0, |t| t.remaining),
        dot_amount: dot.map_or(0.0, |t| t.amount),
    }
}

/// Runs the REAL `GameRuntime::on_enter_world` path twice on an isolated temp
/// SQLite `WorldStore` (empty persisted effects vs persisted buff), parsing
/// `p_def` directly from the emitted wire `UserInfo` (`0x04`) packet and
/// confirming `AbnormalStatusUpdate` (`0x7f`) + `ShortBuffStatusUpdate` (`0xf4`).
pub fn probe_effect_restore_before_userinfo(
    p_def_add: f64,
    duration_ms: u64,
) -> EffectRestoreOrderProbe {
    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp = TempDirGuard(std::env::temp_dir().join(format!(
        "l2_eff_order_probe_{}_{nanos}",
        std::process::id()
    )));
    let _ = std::fs::create_dir_all(&temp.0);
    let world_data = Arc::new(LoadedWorldData::minimal_builtin());
    let Ok((mut store, _)) = WorldStore::open(&temp.0.join("world.sqlite")) else {
        return EffectRestoreOrderProbe {
            restored_count: 0,
            p_def_without: 0.0,
            p_def_with: 0.0,
            abnormal_packet_opcode: None,
            short_buff_packet_opcode: None,
        };
    };
    store.set_world_data(Arc::clone(&world_data));
    let _ = store.ensure_account("headless_1", "test");
    let Ok(ch) = store.create_character(NewCharacterSpec {
        username: "headless_1".to_string(),
        name: "HeadlessChar1".to_string(),
        class_id: 0,
        race: 0,
        sex: 0,
        face: 0,
        hair: 0,
        hair_color: 0,
        level: 20,
        hp: 300.0,
        max_hp: 300.0,
        mp: 200.0,
        max_mp: 200.0,
        cp: 100.0,
        max_cp: 100.0,
        loc_x: 0,
        loc_y: 0,
        loc_z: 0,
        starter_items: Vec::new(),
        starter_skills: Vec::new(),
        starter_shortcuts: Vec::new(),
    }) else {
        return EffectRestoreOrderProbe {
            restored_count: 0,
            p_def_without: 0.0,
            p_def_with: 0.0,
            abnormal_packet_opcode: None,
            short_buff_packet_opcode: None,
        };
    };
    let char_id = ch.id;
    let store = Arc::new(Mutex::new(store));
    let wall_clock = WallClock::new();
    let start_ms = wall_clock.now_ms();
    let initial_world = WorldState {
        sim: WorldSim::default(),
        sessions: HashMap::new(),
        char_to_conn: HashMap::new(),
        hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).expect("hot_world"),
        aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).expect("aoi_grid"),
        npc_world: NpcWorld::new(start_ms),
        ground_items: GroundItemWorld::new(),
        geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
        arena_duel: None,
        clock: MultiRateClock::new(start_ms),
        wall_clock,
        tick_count: 0,
        last_committed_pos: HashMap::new(),
        last_checkpoint_ms: start_ms,
        closing: false,
        scratch_combat_conns: Vec::new(),
        aoi_online_scratch: Vec::new(),
        aoi_scratch_ids: Vec::new(),
        aoi_desired_actors: HashSet::new(),
        aoi_desired_npcs: HashSet::new(),
        aoi_desired_ground_items: HashSet::new(),
        aoi_arrived_actors: Vec::new(),
        aoi_departed_actors: Vec::new(),
        aoi_arrived_npcs: Vec::new(),
        aoi_departed_npcs: Vec::new(),
        aoi_arrived_ground_items: Vec::new(),
        aoi_departed_ground_items: Vec::new(),
    };
    let runtime = GameRuntime {
        opts: GameServerOptions::default(),
        world_data,
        store,
        admissions: SessionAdmissionBook::new(),
        state: Mutex::new(initial_world),
        tcp: Mutex::new(None),
        tick_stop: (Mutex::new(false), Condvar::new()),
        perf: Default::default(),
    };
    let parse_p_def = |outbound: &[OutboundCmd]| -> f64 {
        let ui = outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(1, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .filter(|p| p.first() == Some(&0x04))
            .last();
        let Some(body) = ui else {
            return 0.0;
        };
        let mut r = l2_c4_protocol::wire::PacketReader::new(&body);
        for _ in 0..5 {
            let _ = r.read_d();
        }
        let _ = r.read_s();
        for _ in 0..16 + 3 + 32 + 2 {
            let _ = r.read_d();
        }
        f64::from(r.read_d().unwrap_or(0))
    };
    let ops_of = |outbound: &[OutboundCmd]| -> Vec<u8> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(1, frame) => unframe_body(frame).ok().and_then(|b| b.first().copied()),
                _ => None,
            })
            .collect()
    };

    let mut state = runtime.state.lock().expect("state lock");
    let mut lobby = ConnSession::new([0u8; 8]);
    lobby.phase = ConnPhase::Lobby;
    lobby.username = Some("headless_1".to_string());
    lobby.selected_char_id = Some(char_id);
    state.sessions.insert(1, lobby);
    let mut out_without = Vec::new();
    runtime.on_enter_world(&mut state, 1, &mut out_without);
    let p_def_without = parse_p_def(&out_without);

    let now_ms = state.wall_clock.now_ms();
    let eff = ActiveEffect {
        key: "might_pdef_probe".to_string(),
        id: 1040,
        level: 1,
        name: "Shield".to_string(),
        kind: EffectKind::Buff,
        category: "shield".to_string(),
        stack_family: Some("pDef".to_string()),
        stack_order: 1.0,
        dispellable: true,
        toggle: false,
        stats: vec![("pDefAdd".to_string(), p_def_add)],
        conditional_stats: Vec::new(),
        bool_stats: Vec::new(),
        dot: None,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: 1,
        source_playable: false,
        expires_at_ms: Some(now_ms.saturating_add(duration_ms)),
        sequence: 1,
    };
    let serialized = serialize_effects_json(std::slice::from_ref(&eff), now_ms);
    let _ = runtime.store.lock().expect("store lock").save_character_effects(char_id, &serialized);

    state.char_to_conn.remove(&char_id);
    let mut relogin = ConnSession::new([0u8; 8]);
    relogin.phase = ConnPhase::Lobby;
    relogin.username = Some("headless_1".to_string());
    relogin.selected_char_id = Some(char_id);
    state.sessions.insert(1, relogin);
    let mut out_with = Vec::new();
    runtime.on_enter_world(&mut state, 1, &mut out_with);
    let p_def_with = parse_p_def(&out_with);
    let ops = ops_of(&out_with);
    let restored_count = state.sessions.get(&1).map_or(0, |s| s.effects.len());
    EffectRestoreOrderProbe {
        restored_count,
        p_def_without,
        p_def_with,
        abnormal_packet_opcode: ops.iter().copied().find(|&op| op == 0x7f),
        short_buff_packet_opcode: ops.iter().copied().find(|&op| op == 0xf4),
    }
}

/// Recomputes `PlayerActorView` and live `hot_world` caps, then emits `StatusUpdate`,
/// `AbnormalStatusUpdate`, `ShortBuffStatusUpdate`, `UserInfo`, and `CharInfo` to viewers.
pub(super) fn refresh_player_after_effect_change(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    recompute_stats: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((
        char_id,
        prev_head,
        prev_store_type,
        prev_seated,
        prev_walking,
        expand_inv_level,
        neighbors,
        mods,
        abnormal_mask,
        pvp_flag,
        effects,
        mount_npc_id,
    )) = state.sessions.get(&conn_id).and_then(|s| {
        let a = s.actor.as_ref()?;
        let expand_inv = crate::warehouse_limits::effective_expand_inventory_level(
            s.known_skills
                .get(&EXPAND_INVENTORY_SKILL_ID)
                .map_or(0, |&(lv, _)| lv),
            s.known_skills
                .get(&crate::warehouse_limits::EXTRA_INVENTORY_SKILL_ID)
                .map_or(0, |&(lv, _)| lv),
        );
        let mut mods = compute_modifiers(&s.effects, now_ms);
        super::movement::apply_env_zone_mods(
            &mut mods,
            s.env_swamp_move_mul,
            s.env_mother_tree.map(|(_, hp, mp, _)| (hp, mp)),
        );
        let mask = compute_abnormal_mask(&s.effects, now_ms);
        let pvp_flag = super::pvp::session_pvp_flag_wire(s, now_ms);
        Some((
            a.char_id,
            a.head,
            a.private_store_type,
            a.seated,
            s.walking,
            expand_inv,
            s.known_actors.iter().copied().collect::<Vec<_>>(),
            mods,
            mask,
            pvp_flag,
            s.effects.clone(),
            s.mount_npc_id,
        ))
    })
    else {
        return;
    };

    let entity_id = char_id as u32;
    let has_active_save_pos = effects.iter().any(|e| {
        e.expires_at_ms.is_none_or(|exp| exp > now_ms)
            && l2_skills_core::lifecycle::is_save_position_skill(e.id)
    });
    if !has_active_save_pos {
        state.npc_world.saved_positions.remove(&entity_id);
    }
    let mut status_vitals_pkt: Option<Vec<u8>> = None;
    let mut user_info_pkt: Option<Vec<u8>> = None;
    let mut etc_grades: Option<(i32, i32)> = None;

    if recompute_stats {
        let mut ch_opt = store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(char_id));
        if let Some(ref mut ch) = ch_opt {
            ch.head = prev_head;
            if let Some(snap) = state.hot_world.get_entity(entity_id) {
                ch.loc_x = f64_to_i32(f64::from(snap.x));
                ch.loc_y = f64_to_i32(f64::from(snap.y));
                ch.loc_z = f64_to_i32(f64::from(snap.z));
                ch.hp = f64::from(snap.hp);
                ch.mp = f64::from(snap.mp);
                ch.cp = f64::from(snap.cp);
            }
            let moving = state
                .hot_world
                .get_entity(entity_id)
                .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0);
            let siege_relation = state
                .hot_world
                .get_entity(entity_id)
                .map(|snap| {
                    super::siege::relation_bits(
                        state,
                        ch.clan_id,
                        f64::from(snap.x),
                        f64::from(snap.y),
                        f64::from(snap.z),
                        None,
                    )
                })
                .unwrap_or(0);
            let (is_noble, is_hero) = super::olympiad::actor_noble_hero_flags(state, ch.id);
            let cubics = super::summon::active_cubic_ids(state, conn_id);
            let ctx = PlayerStatContext {
                expand_inventory_level: expand_inv_level,
                use_computed_stats: true,
                private_store_type: prev_store_type,
                seated: prev_seated,
                walking: prev_walking,
                moving,
                mods: &mods,
                abnormal_mask,
                effects: &effects,
                now_ms,
                pvp_flag,
                siege_relation,
                is_noble,
                is_hero,
                is_night: state.npc_world.last_is_night,
                mount_npc_id,
                cubics: &cubics,
            };
            let (ui_pkt, view, max_hp, max_mp, max_cp) =
                build_user_info_and_view_with_context(ch, world_data, &ctx);
            if let Some(snap) = state.hot_world.get_entity(entity_id) {
                let is_alive = (snap.flags & FLAG_ALIVE) != 0;
                let clamped_hp = if is_alive {
                    f64::from(snap.hp).min(max_hp)
                } else {
                    0.0
                };
                let clamped_mp = f64::from(snap.mp).min(max_mp);
                let clamped_cp = f64::from(snap.cp).min(max_cp);
                let _ = state.hot_world.set_vitals(
                    entity_id,
                    clamped_hp as f32,
                    max_hp as f32,
                    clamped_mp as f32,
                    max_mp as f32,
                    clamped_cp as f32,
                    max_cp as f32,
                );
                let (ch_hp_regen, ch_mp_regen) = super::clan_hall::scaled_regen_with_clan_hall(
                    world_data,
                    store,
                    state,
                    char_id,
                    view.clan_id,
                    view.hp_regen_per_s,
                    view.mp_regen_per_s,
                );
                set_player_regen_gated_at(
                    state,
                    entity_id,
                    now_ms,
                    ch_hp_regen,
                    ch_mp_regen,
                    view.cp_regen_per_s,
                );
                if (snap.flags & FLAG_MOVING) != 0 {
                    let _ = state.hot_world.set_destination(
                        entity_id,
                        snap.dest_x,
                        snap.dest_y,
                        snap.dest_z,
                        if prev_walking {
                            view.walk_speed
                        } else {
                            view.run_speed
                        } as f32,
                    );
                }
                status_vitals_pkt = Some(build_vitals_status_update(
                    entity_id as i32,
                    clamped_hp,
                    max_hp,
                    clamped_mp,
                    max_mp,
                    clamped_cp,
                    max_cp,
                ));
            }
            let weight_penalty = view.weight_penalty;
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.actor = Some(view);
            }
            etc_grades = Some((
                super::stat_sources::expertise_penalty_grade(world_data, ch),
                weight_penalty,
            ));
            let boat_id = state.sim.vehicles.boat_id_for_char(char_id);
            let mut ui_pkt = ui_pkt;
            if boat_id != 0 {
                super::vehicles::patch_entity_boat_id(&mut ui_pkt, boat_id);
            }
            user_info_pkt = Some(ui_pkt);
        }
    } else if let Some(s) = state.sessions.get_mut(&conn_id) {
        if let Some(actor) = s.actor.as_mut() {
            actor.abnormal_mask = abnormal_mask;
        }
    }

    let is_pending_appear = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.pending_appear.is_some());
    if !is_pending_appear {
        if let Some((expertise, weight_penalty)) = etc_grades {
            sync_etc_status_grades(state, conn_id, expertise, weight_penalty, outbound);
        }
        if let Some(vitals) = status_vitals_pkt {
            queue_send(&mut state.sessions, conn_id, &vitals, outbound);
        }
        let abnormal_pkt = build_abnormal_status_update_packet(&effects, now_ms);
        let short_buff_pkt = build_short_buff_status_update_packet(&effects, now_ms);
        queue_send(&mut state.sessions, conn_id, &abnormal_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &short_buff_pkt, outbound);
        if let Some(ui) = user_info_pkt {
            queue_send(&mut state.sessions, conn_id, &ui, outbound);
        }

        if let Some((_, char_info_pkt)) = live_char_info_for_session(state, conn_id) {
            for other_id in neighbors {
                if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                    if state
                        .sessions
                        .get(&other_conn)
                        .is_some_and(|s| s.pending_appear.is_some())
                    {
                        continue;
                    }
                    queue_send(&mut state.sessions, other_conn, &char_info_pkt, outbound);
                }
            }
        }
    } else if let Some(pending) = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| s.pending_appear.as_mut())
    {
        pending.needs_abnormal_status_update = true;
        pending.needs_short_buff_status_update = true;
    }

    super::party::broadcast_party_spelled_for_char(state, char_id, now_ms, outbound);
}

/// C4 `EffectRestrictions.interruptOnApply` for a player target: control
/// interrupts attacks/casts/travel; root stops travel only; a matching skill
/// mute aborts the cast in progress.
pub(super) fn interrupt_player_on_effect(
    state: &mut WorldState,
    conn_id: u64,
    player_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((imp, active_cast_magic, in_stance, was_moving, head, snap_pos)) =
        state.sessions.get(&conn_id).and_then(|s| {
            let actor = s.actor.as_ref()?;
            if actor.char_id as u32 != player_id {
                return None;
            }
            let snap = state.hot_world.get_entity(player_id)?;
            let imp = player_impairments(s, now_ms);
            Some((
                imp,
                s.combat.active_cast.map(|c| c.magic_skill),
                s.combat.in_stance,
                (snap.flags & FLAG_MOVING) != 0,
                actor.head,
                (
                    f64_to_i32(f64::from(snap.x)),
                    f64_to_i32(f64::from(snap.y)),
                    f64_to_i32(f64::from(snap.z)),
                ),
            ))
        })
    else {
        return;
    };

    // A cast whose magic/physical channel is muted is aborted (JS interruptOnApply).
    if let Some(cast_magic) = active_cast_magic {
        if !l2_hot_combat_core::can_cast(&imp, cast_magic) {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.combat.active_cast = None;
                s.combat.queued_skill = None;
            }
            let cancel = encode_magic_skill_canceld(player_id as i32);
            broadcast_to_player_and_viewers(state, conn_id, &cancel, outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }

    if !l2_hot_combat_core::can_move(&imp) {
        let _ = state.hot_world.stop_movement(player_id);
        if was_moving {
            let stop = encode_stop_move(
                player_id as i32,
                snap_pos.0,
                snap_pos.1,
                snap_pos.2,
                head,
            );
            broadcast_to_player_and_viewers(state, conn_id, &stop, outbound);
        }
    }

    let (approach_at_all, abort_actions) = if imp.disabled || imp.block_control {
        (true, true)
    } else if imp.rooted || imp.immobile {
        (true, false)
    } else {
        (false, false)
    };
    if approach_at_all {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.player_approach = None;
            s.skill_approach = None;
            s.pickup_approach = None;
            if abort_actions {
                s.combat.auto_target_id = None;
                s.combat.repeat_target_id = None;
                s.combat.clear_pending_hits();
                s.combat.swing_end_ms = 0;
                s.combat.queued_move = None;
                s.combat.queued_skill = None;
                s.combat.active_cast = None;
                s.combat.in_stance = false;
                s.combat.stance_expires_at_ms = 0;
            }
        }
        if abort_actions && in_stance {
            let stop_stance = l2_c4_protocol::game_responses::encode_auto_attack_stop(player_id as i32);
            broadcast_to_player_and_viewers(state, conn_id, &stop_stance, outbound);
        }
    }
}

/// C4 `EffectRestrictions.interruptOnApply` for an NPC target: control/root
/// stops travel and drops the in-flight swing, but keeps the combat target/hate
/// so the loop resumes when the effect is released.
pub(super) fn interrupt_npc_on_effect(
    state: &mut WorldState,
    npc_id: u32,
    caster_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let imp = npc_impairments(state, npc_id, now_ms);
    if !(imp.disabled || imp.rooted || imp.immobile) {
        return;
    }
    let was_moving = state
        .hot_world
        .get_entity(npc_id)
        .is_some_and(|s| (s.flags & FLAG_MOVING) != 0);
    let _ = state.hot_world.stop_movement(npc_id);
    if let Some(npc) = state.npc_world.npcs.get_mut(&npc_id) {
        if let Some(combat) = npc.combat.as_mut() {
            combat.pending_hit = None;
            combat.swing_end_ms = 0;
        }
    }
    if was_moving {
        if let Some(snap) = state.hot_world.get_entity(npc_id) {
            let head = state.npc_world.npcs.get(&npc_id).map(|n| n.head).unwrap_or(0);
            let stop = encode_stop_move(
                npc_id as i32,
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
                head,
            );
            broadcast_to_npc_viewers(state, npc_id, Some(caster_id), &stop, outbound);
        }
    }
}

/// Applies a C4 Raid Boss level-gap guardian curse directly to a player session.
///
/// Matches the C4/reference `RaidCurse` contract:
/// - `is_skill == true`: skill `4215` (Silence, 60 min, undispellable, blocks physical & magic skills)
/// - `is_skill == false`: skill `4515` (Petrification, 120 s, undispellable, blocks actions)
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_raid_curse(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    boss_id: u32,
    is_skill: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(player_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().and_then(|a| u32::try_from(a.char_id).ok()))
    else {
        return false;
    };
    let (id, key, name, category, bool_stats, duration_ms) = if is_skill {
        (
            RAID_CURSE_SKILL_ID,
            "raid_curse",
            "Raid Curse",
            "silence",
            vec![
                ("physicalMute".to_string(), true),
                ("magicMute".to_string(), true),
            ],
            RAID_CURSE_DURATION_MS,
        )
    } else {
        (
            RAID_PETRIFICATION_SKILL_ID,
            "raid_petrification",
            "Petrification",
            "paralyze",
            Vec::new(),
            RAID_PETRIFICATION_DURATION_MS,
        )
    };
    let effect = ActiveEffect {
        key: key.to_string(),
        id,
        level: 1,
        name: name.to_string(),
        kind: EffectKind::Debuff,
        category: category.to_string(),
        stack_family: None,
        stack_order: 0.0,
        dispellable: false,
        toggle: false,
        stats: Vec::new(),
        conditional_stats: Vec::new(),
        bool_stats,
        dot: None,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: boss_id,
        source_playable: false,
        expires_at_ms: Some(now_ms.saturating_add(duration_ms)),
        sequence: 0,
    };
    let new_has_stats = effect.has_stats();
    let mut next_seq = state.npc_world.next_effect_seq;
    let removed_opt = state
        .sessions
        .get_mut(&conn_id)
        .and_then(|s| apply_to_store(&mut s.effects, &mut next_seq, effect, now_ms));
    state.npc_world.next_effect_seq = next_seq;
    let Some(removed) = removed_opt else {
        return false;
    };
    if let Some(s) = state.sessions.get_mut(&conn_id) {
        s.next_effect_expiry_ms = next_expiry_ms(&s.effects);
    }
    let recompute = new_has_stats || removed.iter().any(ActiveEffect::has_stats);
    interrupt_player_on_effect(state, conn_id, player_id, now_ms, outbound);
    refresh_player_after_effect_change(
        world_data,
        store,
        state,
        conn_id,
        now_ms,
        recompute,
        outbound,
    );
    true
}

/// Applies a pre-constructed non-resistable effect (e.g. Raid Anti-Strider Slow `4258:1`)
/// directly to an online player, emitting `AbnormalStatusUpdate` and refreshing stats.
pub(super) fn apply_direct_effect_to_player(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    target_id: u32,
    effect: ActiveEffect,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) else {
        return false;
    };
    let new_has_stats = effect.has_stats();
    let mut next_seq = state.npc_world.next_effect_seq;
    let removed_opt = state
        .sessions
        .get_mut(&target_conn)
        .and_then(|s| apply_to_store(&mut s.effects, &mut next_seq, effect, now_ms));
    state.npc_world.next_effect_seq = next_seq;
    let Some(removed) = removed_opt else {
        return false;
    };
    if let Some(s) = state.sessions.get_mut(&target_conn) {
        s.next_effect_expiry_ms = next_expiry_ms(&s.effects);
    }
    let recompute = new_has_stats || removed.iter().any(ActiveEffect::has_stats);
    interrupt_player_on_effect(state, target_conn, target_id, now_ms, outbound);
    refresh_player_after_effect_change(
        world_data,
        store,
        state,
        target_conn,
        now_ms,
        recompute,
        outbound,
    );
    true
}

/// Applies a skill's abnormal effect to `target_id` (player or NPC/summon).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_skill_effect_to_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    apply_skill_effect_to_target_with_mastery(
        world_data,
        store,
        state,
        caster_id,
        target_id,
        skill_id,
        skill_level,
        false,
        now_ms,
        show_monster_level,
        outbound,
    )
}

/// Applies a skill's abnormal effect, optionally doubling non-toggle duration
/// when Skill Mastery triggers on the cast.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_skill_effect_to_target_with_mastery(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    double_duration: bool,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let def = if state.npc_world.npcs.contains_key(&caster_id) {
        world_data.npc_skill_def(skill_id)
    } else {
        world_data.skill_def(skill_id)
    };
    let Some(def) = def else { return false; };
    let Some(level_def) = def.resolve_level_def(skill_level) else {
        return false;
    };
    let ench_scale = l2_skills_core::skill_enchant::enchant_scaling(skill_level);
    let mut semantic = resolve_rule(
        skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    if ench_scale.land_rate_add_pct > 0.0 {
        if let Some(rate) = semantic.base_land_rate {
            semantic.base_land_rate = Some((rate + ench_scale.land_rate_add_pct).min(100.0));
        }
    }
    let magic = semantic.uses_magic_formula_effective(def.spell);
    let applied = apply_semantic_effect_to_target_with_mastery(
        world_data,
        store,
        state,
        caster_id,
        target_id,
        skill_id,
        skill_level,
        &def.name,
        magic,
        f64::from(def.buff),
        level_def.magic_level,
        &semantic,
        false,
        double_duration,
        now_ms,
        show_monster_level,
        outbound,
    );
    // Incoming NPC skills onto players (e.g. Catherok 1035 shock 4072 charging Q367 lamps)
    // only fire when the skill effect actually landed.
    if applied
        && let Some(npc_self_id) = state.npc_world.npcs.get(&caster_id).map(|n| n.template.self_id)
        && let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id))
    {
        super::quests::on_npc_skill_hit_player(
            world_data,
            store,
            state,
            target_conn,
            npc_self_id,
            skill_id as i32,
            outbound,
        );
    }
    applied
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_semantic_effect_to_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    name: &str,
    magic: bool,
    fallback_buff_ms: f64,
    magic_level: Option<i32>,
    semantic: &SkillSemantic,
    suppress_loaded_shot: bool,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    apply_semantic_effect_to_target_with_mastery(
        world_data,
        store,
        state,
        caster_id,
        target_id,
        skill_id,
        skill_level,
        name,
        magic,
        fallback_buff_ms,
        magic_level,
        semantic,
        suppress_loaded_shot,
        false,
        now_ms,
        show_monster_level,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_semantic_effect_to_target_with_mastery(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    name: &str,
    magic: bool,
    fallback_buff_ms: f64,
    magic_level: Option<i32>,
    semantic: &SkillSemantic,
    suppress_loaded_shot: bool,
    double_duration: bool,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    // Offensive effects roll the C4 land chance before touching the target:
    // resistance from trait resists/vulnerabilities and CON/MEN/WIT base stats,
    // magic M.Atk/M.Def scaling and the level/levelDepend modifier.
    if !roll_effect_land(
        world_data,
        state,
        caster_id,
        target_id,
        skill_id as i32,
        skill_level,
        magic,
        semantic,
        magic_level,
        suppress_loaded_shot,
        now_ms,
        outbound,
    ) {
        return false;
    }
    apply_landed_semantic_effect_to_target(
        world_data,
        store,
        state,
        caster_id,
        target_id,
        skill_id,
        skill_level,
        name,
        fallback_buff_ms,
        semantic,
        double_duration,
        now_ms,
        show_monster_level,
        outbound,
    )
}

/// Applies a skill effect whose land roll has already succeeded (avoids double-rolling
/// for aggro skills that also carry a debuff such as Bluff 358 or Curse of Shade 4705/4706).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_landed_skill_effect_to_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    apply_landed_skill_effect_to_target_with_mastery(
        world_data,
        store,
        state,
        caster_id,
        target_id,
        skill_id,
        skill_level,
        false,
        now_ms,
        show_monster_level,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_landed_skill_effect_to_target_with_mastery(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    double_duration: bool,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let def = if state.npc_world.npcs.contains_key(&caster_id) {
        world_data.npc_skill_def(skill_id)
    } else {
        world_data.skill_def(skill_id)
    };
    let Some(def) = def else { return false; };
    let Some(level_def) = def.resolve_level_def(skill_level) else {
        return false;
    };
    let semantic = resolve_rule(
        skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    apply_landed_semantic_effect_to_target(
        world_data,
        store,
        state,
        caster_id,
        target_id,
        skill_id,
        skill_level,
        &def.name,
        f64::from(def.buff),
        &semantic,
        double_duration,
        now_ms,
        show_monster_level,
        outbound,
    )
}

/// Rebuild the same duration, periodic counts and ranks for live casts and
/// persisted effects on actors without a client session.
#[cfg(any(test, feature = "bots"))]
pub(super) fn landed_effect_from_rule(
    world_data: &LoadedWorldData,
    skill_id: u32,
    skill_level: i32,
    name: &str,
    fallback_buff_ms: f64,
    semantic: &SkillSemantic,
    now_ms: u64,
) -> Option<ActiveEffect> {
    landed_effect_with_mastery(world_data, skill_id, skill_level, name, fallback_buff_ms, semantic, false, now_ms)
}

/// Returns `true` when `source_id` is a playable attacker distinct from
/// `target_id` (another player, a bot, or another player's summon/pet).
/// Self-DoTs, own-summon DoTs, monsters/NPCs, and source `0` return `false`
/// so their periodic damage bypasses CP directly to HP.
pub(super) fn is_playable_effect_source(
    state: &WorldState,
    source_id: u32,
    target_id: u32,
) -> bool {
    if source_id == 0 || source_id == target_id {
        return false;
    }
    if let Some(summon) = state.npc_world.summons.get(&source_id) {
        return summon.owner_char_id != i64::from(target_id);
    }
    if let Some(npc) = state.npc_world.npcs.get(&source_id) {
        return npc.template.kind == "Summon" || npc.template.kind == "Pet";
    }
    state.char_to_conn.contains_key(&i64::from(source_id))
        || super::bots::contains_bot_id(&state.sim.living, i64::from(source_id))
}

#[allow(clippy::too_many_arguments)]
fn landed_effect_with_mastery(
    world_data: &LoadedWorldData,
    skill_id: u32,
    skill_level: i32,
    name: &str,
    fallback_buff_ms: f64,
    semantic: &SkillSemantic,
    double_duration: bool,
    now_ms: u64,
) -> Option<ActiveEffect> {
    let mut duration_ms = u64::try_from(f64_to_i32(semantic.duration_ms.or(semantic.seed_duration_ms).unwrap_or(fallback_buff_ms)).max(0)).unwrap_or(0);
    if duration_ms == 0 {
        if let Some(tick) = semantic.hot.as_ref().or(semantic.mana_hot.as_ref()) {
            let interval = if tick.interval_ms > 0 {
                tick.interval_ms as u64
            } else {
                HOT_DEFAULT_INTERVAL_MS
            };
            duration_ms = interval.saturating_mul(tick.count.max(1) as u64).max(15_000);
        } else if semantic.skill_type == "effect" && semantic.operate_type.as_deref() != Some("toggle") {
            duration_ms = 1_200_000;
        }
    }
    let ench_scale = l2_skills_core::skill_enchant::enchant_scaling(skill_level);
    if (ench_scale.duration_mul - 1.0).abs() > f64::EPSILON {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            duration_ms = (duration_ms as f64 * ench_scale.duration_mul).round().max(0.0) as u64;
        }
    }
    if semantic.operate_type.as_deref() != Some("toggle") {
        duration_ms = skill_mastery_duration_ms(duration_ms, double_duration);
    }
    let base_level = normalize_effect_base_level(world_data, skill_id, skill_level);
    build_effect_from_semantic_with_base_level(
        skill_id,
        skill_level,
        base_level,
        name,
        duration_ms,
        semantic,
        now_ms,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_landed_semantic_effect_to_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    name: &str,
    fallback_buff_ms: f64,
    semantic: &SkillSemantic,
    double_duration: bool,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(mut effect) = landed_effect_with_mastery(
        world_data, skill_id, skill_level, name, fallback_buff_ms, semantic, double_duration, now_ms,
    ) else { return false; };
    effect.source_id = caster_id;
    effect.source_playable = is_playable_effect_source(state, caster_id, target_id);
    apply_built_effect_to_target(
        world_data,
        store,
        state,
        caster_id,
        target_id,
        effect,
        now_ms,
        show_monster_level,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_built_effect_to_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    effect: ActiveEffect,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let new_has_stats = effect.has_stats();
    let save_origin = l2_skills_core::lifecycle::is_save_position_skill(effect.id);

    if let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) {
        let mut next_seq = state.npc_world.next_effect_seq;
        let removed_opt = state
            .sessions
            .get_mut(&target_conn)
            .and_then(|s| apply_to_store(&mut s.effects, &mut next_seq, effect, now_ms));
        state.npc_world.next_effect_seq = next_seq;
        let Some(removed) = removed_opt else {
            return false;
        };
        if save_origin
            && let Some(csnap) = state.hot_world.get_entity(caster_id)
        {
            save_effect_origin_position(
                state,
                target_id,
                f64::from(csnap.x),
                f64::from(csnap.y),
                f64::from(csnap.z),
            );
        }
        if let Some(s) = state.sessions.get_mut(&target_conn) {
            s.next_effect_expiry_ms = next_expiry_ms(&s.effects);
        }
        let recompute = new_has_stats || removed.iter().any(ActiveEffect::has_stats);
        interrupt_player_on_effect(state, target_conn, target_id, now_ms, outbound);
        refresh_player_after_effect_change(
            world_data,
            store,
            state,
            target_conn,
            now_ms,
            recompute,
            outbound,
        );
        return true;
    }

    #[cfg(feature = "bots")]
    if super::bots::is_bot_id(state, target_id) {
        if effect.kind == EffectKind::Debuff {
            return super::bots::aid::hostile::receive(
                world_data, state, caster_id, target_id, effect, now_ms, outbound,
            );
        }
        return super::bots::aid::receive(world_data, state, caster_id, target_id, effect, now_ms, outbound);
    }

    apply_built_effect_to_npc(state,caster_id,target_id,effect,now_ms,show_monster_level,outbound)
}

pub(super) fn apply_built_effect_to_npc(
    state:&mut WorldState, caster_id:u32, target_id:u32, effect:ActiveEffect,
    now_ms:u64, show_monster_level:bool, outbound:&mut Vec<OutboundCmd>,
)->bool {
    if state.npc_world.npcs.get(&target_id).is_some_and(|n| !n.dead) {
        let mut next_seq = state.npc_world.next_effect_seq;
        let save_origin = l2_skills_core::lifecycle::is_save_position_skill(effect.id);
        let entry = state.npc_world.npc_effects.entry(target_id).or_default();
        let applied = apply_to_store(entry, &mut next_seq, effect, now_ms);
        let next_exp = next_expiry_ms(entry);
        state.npc_world.next_effect_seq = next_seq;
        if applied.is_none() {
            return false;
        }
        state.npc_world.schedule_effect_expiry(target_id, next_exp);
        if save_origin
            && let Some(csnap) = state.hot_world.get_entity(caster_id)
        {
            save_effect_origin_position(
                state,
                target_id,
                f64::from(csnap.x),
                f64::from(csnap.y),
                f64::from(csnap.z),
            );
        }
        interrupt_npc_on_effect(state, target_id, caster_id, now_ms, outbound);
        // A passive mob hit by Fear (1092) or Confusion (1105/1163) enters combat AI
        // so it immediately flees away or retargets another nearby mob.
        let target_imp = npc_impairments(state, target_id, now_ms);
        if (target_imp.afraid || target_imp.confused)
            && state.npc_world.npcs.get(&target_id).is_some_and(|n| !n.dead && n.template.is_attackable() && n.combat.is_none())
        {
            super::combat::enter_npc_combat(state, target_id, caster_id, now_ms, outbound);
        }
        if let (Some(npc), Some(snap)) = (
            state.npc_world.npcs.get(&target_id),
            state.hot_world.get_entity(target_id),
        ) {
            let effs = state
                .npc_world
                .npc_effects
                .get(&target_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let npc_pkt =
                build_npc_info_packet_with_effects(npc, &snap, show_monster_level, effs, now_ms);
            broadcast_to_npc_viewers(state, target_id, Some(caster_id), &npc_pkt, outbound);
            if state.npc_world.summons.contains_key(&target_id) {
                super::summon::send_summon_status_to_owner(state, target_id, now_ms, outbound);
            }
        }
        return true;
    }

    false
}

/// Returns `true` when `effects` contains a non-expired effect matching `key`.
pub(super) fn has_active_effect_key(effects: &[ActiveEffect], key: &str, now_ms: u64) -> bool {
    effects
        .iter()
        .any(|e| e.key == key && e.expires_at_ms.is_none_or(|exp| exp > now_ms))
}

/// Counts distinct active elemental seeds (`seed_of_fire`, `seed_of_water`,
/// `seed_of_wind`) on an effect store at `now_ms`.
pub(super) fn active_elemental_seed_count(effects: &[ActiveEffect], now_ms: u64) -> usize {
    l2_skills_core::lifecycle::count_elemental_seeds(
        effects
            .iter()
            .filter(|e| e.expires_at_ms.is_none_or(|exp| exp > now_ms))
            .map(|e| e.key.as_str()),
    )
}

/// Saves the caster's world position for `i_save_position` skills (`4108`, `4689`).
pub(super) fn save_effect_origin_position(
    state: &mut WorldState,
    target_id: u32,
    x: f64,
    y: f64,
    z: f64,
) {
    if target_id == 0 || !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return;
    }
    state.npc_world.saved_positions.insert(target_id, (x, y, z));
}

/// Returns the saved `(x, y)` origin position for an active `i_save_position`
/// fear debuff on a player session, if present.
pub(super) fn player_fear_origin(
    state: &WorldState,
    session: &ConnSession,
    player_id: u32,
    now_ms: u64,
) -> Option<(f64, f64)> {
    let has_saved_fear = session.effects.iter().any(|e| {
        e.kind == EffectKind::Debuff
            && e.expires_at_ms.is_none_or(|exp| exp > now_ms)
            && (e.key == "fear" || e.category == "fear")
            && l2_skills_core::lifecycle::is_save_position_skill(e.id)
    });
    has_saved_fear
        .then(|| state.npc_world.saved_positions.get(&player_id))
        .flatten()
        .map(|&(x, y, _)| (x, y))
}

/// Returns the saved `(x, y)` origin position for an active `i_save_position`
/// fear debuff on `npc_id`, if present.
pub(super) fn npc_fear_origin(
    state: &WorldState,
    npc_id: u32,
    now_ms: u64,
) -> Option<(f64, f64)> {
    let has_saved_fear = state
        .npc_world
        .npc_effects
        .get(&npc_id)
        .is_some_and(|effects| {
            effects.iter().any(|e| {
                e.kind == EffectKind::Debuff
                    && e.expires_at_ms.is_none_or(|exp| exp > now_ms)
                    && (e.key == "fear" || e.category == "fear")
                    && l2_skills_core::lifecycle::is_save_position_skill(e.id)
            })
        });
    has_saved_fear
        .then(|| state.npc_world.saved_positions.get(&npc_id))
        .flatten()
        .map(|&(x, y, _)| (x, y))
}

/// Returns the caster entity id of an active `fear` debuff on a player session, if any.
pub(super) fn player_fear_source_id(session: &ConnSession, now_ms: u64) -> Option<u32> {
    session
        .effects
        .iter()
        .find(|e| {
            e.kind == EffectKind::Debuff
                && e.expires_at_ms.is_none_or(|exp| exp > now_ms)
                && (e.key == "fear" || e.category == "fear")
                && e.source_id != 0
        })
        .map(|e| e.source_id)
}

/// Returns the caster entity id of an active `fear` debuff on `npc_id`, if any.
pub(super) fn npc_fear_source_id(state: &WorldState, npc_id: u32, now_ms: u64) -> Option<u32> {
    state.npc_world.npc_effects.get(&npc_id).and_then(|effects| {
        effects
            .iter()
            .find(|e| {
                e.kind == EffectKind::Debuff
                    && e.expires_at_ms.is_none_or(|exp| exp > now_ms)
                    && (e.key == "fear" || e.category == "fear")
                    && e.source_id != 0
            })
            .map(|e| e.source_id)
    })
}

/// Applies `semantic.self_effect` (e.g. `Vengeance` 368 +5400 P.Def / +4050 M.Def
/// / immobile, `Evade Shot` 369 +6 evasion) to the casting player, optionally
/// doubling duration when Skill Mastery triggers.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_self_effect_from_semantic_with_mastery(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_conn_id: u64,
    caster_id: u32,
    skill_id: u32,
    skill_level: i32,
    skill_name: &str,
    self_eff: l2_skills_core::skill_rules::SelfEffectDef,
    double_duration: bool,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(key) = self_eff.effect.map(str::trim).filter(|k| !k.is_empty()) else {
        return false;
    };
    let raw_duration_ms = self_eff.duration_ms.unwrap_or(0).max(0) as u64;
    if raw_duration_ms == 0 {
        return false;
    }
    let duration_ms = skill_mastery_duration_ms(raw_duration_ms, double_duration);
    let kind = match self_eff.effect_type {
        Some("debuff") => EffectKind::Debuff,
        Some("item_passive") => EffectKind::ItemPassive,
        _ => EffectKind::Buff,
    };
    let mut stats = Vec::new();
    let mut bool_stats = Vec::new();
    for &(k, v) in self_eff.stats {
        match v {
            StatValue::Num(n) if n.is_finite() => stats.push((k.to_string(), n)),
            StatValue::Bool(b) => bool_stats.push((k.to_string(), b)),
            _ => {}
        }
    }
    let stack_family = self_eff.stack_family.map(str::to_string);
    let stats_refs: Vec<(&str, f64)> = stats.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    let stack_order = resolve_effect_stack_order(
        self_eff.stack_order,
        stack_family.as_deref(),
        &stats_refs,
        skill_level.max(1),
    );
    let category = self_eff.trait_name.unwrap_or(key);
    let effect = ActiveEffect {
        key: key.to_string(),
        id: skill_id,
        level: skill_level.max(1),
        name: skill_name.to_string(),
        kind,
        category: category.to_string(),
        stack_family,
        stack_order,
        dispellable: true,
        toggle: false,
        stats,
        conditional_stats: Vec::new(),
        bool_stats,
        dot: None,
        hot: None,
        mana_dot: None,
        mana_hot: None,
        source_id: caster_id,
        source_playable: false,
        expires_at_ms: Some(now_ms.saturating_add(duration_ms)),
        sequence: 0,
    };
    let new_has_stats = effect.has_stats();
    let mut next_seq = state.npc_world.next_effect_seq;
    let removed_opt = state
        .sessions
        .get_mut(&caster_conn_id)
        .and_then(|s| apply_to_store(&mut s.effects, &mut next_seq, effect, now_ms));
    state.npc_world.next_effect_seq = next_seq;
    let Some(removed) = removed_opt else {
        return false;
    };
    if let Some(s) = state.sessions.get_mut(&caster_conn_id) {
        s.next_effect_expiry_ms = next_expiry_ms(&s.effects);
    }
    let recompute = new_has_stats || removed.iter().any(ActiveEffect::has_stats);
    refresh_player_after_effect_change(
        world_data,
        store,
        state,
        caster_conn_id,
        now_ms,
        recompute,
        outbound,
    );
    true
}

/// Removes all active effects except the Henna passive stat carrier.
/// Returns `true` if any non-Henna effect was removed.
pub(super) fn clear_effects_preserving_henna(effects: &mut Vec<ActiveEffect>) -> bool {
    let before = effects.len();
    effects.retain(|e| {
        e.kind == EffectKind::ItemPassive && e.key == super::henna::HENNA_EFFECT_KEY
    });
    effects.len() != before
}

/// Returns `true` when `eff` is an active unexpired buff carrying
/// `bool_stats` `"preserveAbnormal" = true` (`p_preserve_abnormal`).
fn effect_preserves_abnormal(eff: &ActiveEffect, now_ms: u64) -> bool {
    eff.kind == EffectKind::Buff
        && !eff.toggle
        && eff.expires_at_ms.is_none_or(|exp| exp > now_ms)
        && eff
            .bool_stats
            .iter()
            .any(|(k, v)| k == "preserveAbnormal" && *v)
}

/// Clears active effects on player death. If any active unexpired buff carries
/// `p_preserve_abnormal` (e.g. Blessing of Noblesse 1323), consumes the
/// preserving effect(s) and removes debuffs while preserving all remaining
/// buffs (songs/dances/buffs) and Henna stats.
/// Returns `(changed, preserved_buffs)`.
pub(super) fn clear_effects_on_death(effects: &mut Vec<ActiveEffect>, now_ms: u64) -> (bool, bool) {
    let imp = compute_impairments(effects, now_ms);
    let has_preserve = l2_hot_combat_core::can_preserve_abnormal(&imp)
        && effects.iter().any(|e| effect_preserves_abnormal(e, now_ms));
    if !has_preserve {
        return (clear_effects_preserving_henna(effects), false);
    }
    let before = effects.len();
    effects.retain(|e| {
        if e.kind == EffectKind::ItemPassive && e.key == super::henna::HENNA_EFFECT_KEY {
            return true;
        }
        if effect_preserves_abnormal(e, now_ms) {
            return false;
        }
        e.kind == EffectKind::Buff
            && !e.toggle
            && e.expires_at_ms.is_none_or(|exp| exp > now_ms)
    });
    (effects.len() != before, true)
}

#[cfg(test)]
pub(super) fn clear_player_effects_on_death(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let had_any = state.sessions.get_mut(&conn_id).is_some_and(|s| {
        if clear_effects_preserving_henna(&mut s.effects) {
            s.next_effect_expiry_ms = None;
            true
        } else {
            false
        }
    });
    if had_any {
        refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, true, outbound,
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeriodicKind {
    Dot,
    Hot,
    ManaDot,
    ManaHot,
}

#[derive(Clone, Copy, Debug)]
struct PendingPeriodicTick {
    kind: PeriodicKind,
    amount: f64,
    source_id: u32,
    source_playable: bool,
    effect_id: u32,
    fatal_dot: bool,
}

fn advance_periodic_slot(
    slot: &mut Option<PeriodicTick>,
    now_ms: u64,
    kind: PeriodicKind,
    source_id: u32,
    source_playable: bool,
    effect_id: u32,
    fatal_dot: bool,
    events: &mut Vec<PendingPeriodicTick>,
) {
    let Some(tick) = slot.as_mut() else {
        return;
    };
    if tick.remaining == 0 || tick.next_at_ms > now_ms {
        return;
    }
    let (amount, more) = PeriodicTick::fire(tick, now_ms);
    events.push(PendingPeriodicTick {
        kind,
        amount,
        source_id,
        source_playable,
        effect_id,
        fatal_dot,
    });
    if !more {
        *slot = None;
    }
}

/// Removes Sleep debuffs from a player (wake on damage).
pub(super) fn wake_player_sleep(state: &mut WorldState, conn_id: u64) -> bool {
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return false;
    };
    let before = session.effects.len();
    session.effects.retain(|e| {
        e.kind != EffectKind::Debuff || !(e.key == "sleep" || e.category == "sleep")
    });
    if session.effects.len() == before {
        return false;
    }
    session.next_effect_expiry_ms = next_expiry_ms(&session.effects);
    true
}

/// Removes Sleep debuffs from an NPC and refreshes its NpcInfo viewers (wake on
/// direct damage; DoT keeps an NPC asleep, matching C4/Lisvus).
pub(super) fn wake_npc_sleep(
    state: &mut WorldState,
    npc_id: u32,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let mut removed = false;
    if let Some(effs) = state.npc_world.npc_effects.get_mut(&npc_id) {
        let before = effs.len();
        effs.retain(|e| {
            e.kind != EffectKind::Debuff || !(e.key == "sleep" || e.category == "sleep")
        });
        removed = effs.len() != before;
        if removed {
            let next = next_expiry_ms(effs);
            if effs.is_empty() {
                state.npc_world.npc_effects.remove(&npc_id);
            }
            state.npc_world.schedule_effect_expiry(npc_id, next);
        }
    }
    if removed {
        if let (Some(npc), Some(snap)) = (
            state.npc_world.npcs.get(&npc_id),
            state.hot_world.get_entity(npc_id),
        ) {
            let effs = state
                .npc_world
                .npc_effects
                .get(&npc_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let pkt =
                build_npc_info_packet_with_effects(npc, &snap, show_monster_level, effs, now_ms);
            broadcast_to_npc_viewers(state, npc_id, None, &pkt, outbound);
        }
    }
    removed
}

fn collect_player_periodic_events(
    state: &mut WorldState,
    now_ms: u64,
) -> Vec<(u64, u32, PendingPeriodicTick)> {
    let mut events = Vec::new();
    for (&conn_id, session) in &mut state.sessions {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(char_id) = session.actor.as_ref().map(|a| a.char_id as u32) else {
            continue;
        };
        for eff in &mut session.effects {
            let source_id = eff.source_id;
            let source_playable = eff.source_playable;
            let effect_id = eff.id;
            let fatal_dot = eff.bool_stats.iter().any(|(k, v)| k == "fatalDot" && *v);
            let mut local = Vec::new();
            advance_periodic_slot(
                &mut eff.dot,
                now_ms,
                PeriodicKind::Dot,
                source_id,
                source_playable,
                effect_id,
                fatal_dot,
                &mut local,
            );
            advance_periodic_slot(
                &mut eff.hot,
                now_ms,
                PeriodicKind::Hot,
                source_id,
                source_playable,
                effect_id,
                false,
                &mut local,
            );
            advance_periodic_slot(
                &mut eff.mana_dot,
                now_ms,
                PeriodicKind::ManaDot,
                source_id,
                source_playable,
                effect_id,
                false,
                &mut local,
            );
            advance_periodic_slot(
                &mut eff.mana_hot,
                now_ms,
                PeriodicKind::ManaHot,
                source_id,
                source_playable,
                effect_id,
                false,
                &mut local,
            );
            for tick in local {
                events.push((conn_id, char_id, tick));
            }
        }
    }
    events
}

fn collect_npc_periodic_events(
    state: &mut WorldState,
    now_ms: u64,
) -> Vec<(u32, PendingPeriodicTick)> {
    let mut events = Vec::new();
    for (&npc_id, effects) in state.npc_world.npc_effects.iter_mut() {
        for eff in effects.iter_mut() {
            let source_id = eff.source_id;
            let source_playable = eff.source_playable;
            let effect_id = eff.id;
            let fatal_dot = eff.bool_stats.iter().any(|(k, v)| k == "fatalDot" && *v);
            let mut local = Vec::new();
            advance_periodic_slot(
                &mut eff.dot,
                now_ms,
                PeriodicKind::Dot,
                source_id,
                source_playable,
                effect_id,
                fatal_dot,
                &mut local,
            );
            advance_periodic_slot(
                &mut eff.hot,
                now_ms,
                PeriodicKind::Hot,
                source_id,
                source_playable,
                effect_id,
                false,
                &mut local,
            );
            advance_periodic_slot(
                &mut eff.mana_dot,
                now_ms,
                PeriodicKind::ManaDot,
                source_id,
                source_playable,
                effect_id,
                false,
                &mut local,
            );
            advance_periodic_slot(
                &mut eff.mana_hot,
                now_ms,
                PeriodicKind::ManaHot,
                source_id,
                source_playable,
                effect_id,
                false,
                &mut local,
            );
            for tick in local {
                events.push((npc_id, tick));
            }
        }
    }
    events
}

/// Applies due periodic ticks on player targets: HP DoT (never the last HP),
/// HoT heal, MP drain/heal; wakes Sleep on damage and refreshes HP-threshold
/// conditional stats.
fn apply_player_periodic_events(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    events: Vec<(u64, u32, PendingPeriodicTick)>,
    outbound: &mut Vec<OutboundCmd>,
) {
    for (conn_id, char_id, tick) in events {
        let target_conn = state
            .char_to_conn
            .get(&i64::from(char_id))
            .copied()
            .unwrap_or(conn_id);
        let Some(snap) = state.hot_world.get_entity(char_id) else {
            continue;
        };
        if (snap.flags & l2_hot_world_core::FLAG_ALIVE) == 0 {
            continue;
        }
        let target_imp = state
            .sessions
            .get(&target_conn)
            .map(|s| player_impairments(s, now_ms))
            .unwrap_or_default();
        match tick.kind {
            PeriodicKind::Dot => {
                if !can_change_hp(&target_imp) {
                    continue;
                }
                let (new_hp, new_cp) = if tick.fatal_dot {
                    let taken = dot_tick_damage(f64::from(snap.hp), tick.amount, true) as f32;
                    if taken <= 0.0 {
                        continue;
                    }
                    ((snap.hp - taken).max(0.0), snap.cp)
                } else {
                    // C4 player DoT drains CP first only for playable attackers
                    // (other players, summons, pets); monster/NPC and self DoTs
                    // bypass CP directly to HP (floor 1.0).
                    let dmg = if tick.amount.is_finite() {
                        tick.amount.max(0.0)
                    } else {
                        0.0
                    };
                    if dmg <= 0.0 {
                        continue;
                    }
                    // C4 player DoT drains CP first only when captured as a playable
                    // attacker at apply time (other players, bots, or another player's
                    // summon/pet); monster/NPC, own-summon, and self DoTs bypass CP.
                    let (cp_absorbed, next_cp) = if tick.source_playable {
                        let cp_f = f64::from(snap.cp.max(0.0));
                        let absorbed = cp_f.min(dmg);
                        let next = (cp_f - absorbed)
                            .clamp(0.0, f64::from(snap.max_cp.max(0.0)))
                            as f32;
                        (absorbed, next)
                    } else {
                        (0.0, snap.cp)
                    };
                    let hp_overflow = (dmg - cp_absorbed).max(0.0);
                    let hp_taken = dot_tick_damage(f64::from(snap.hp), hp_overflow, false);
                    let next_hp = (f64::from(snap.hp) - hp_taken).max(1.0) as f32;
                    if (next_cp - snap.cp).abs() <= f32::EPSILON
                        && (next_hp - snap.hp).abs() <= f32::EPSILON
                    {
                        continue;
                    }
                    (next_hp, next_cp)
                };
                let _ = state.hot_world.set_vitals(
                    char_id,
                    new_hp,
                    snap.max_hp,
                    snap.mp,
                    snap.max_mp,
                    new_cp,
                    snap.max_cp,
                );
                let status = build_vitals_status_update(
                    char_id as i32,
                    f64::from(new_hp),
                    f64::from(snap.max_hp),
                    f64::from(snap.mp),
                    f64::from(snap.max_mp),
                    f64::from(new_cp),
                    f64::from(snap.max_cp),
                );
                queue_send(&mut state.sessions, target_conn, &status, outbound);
                if tick.fatal_dot && new_hp <= 0.0 {
                    let killer_id = if tick.source_id != 0 {
                        tick.source_id
                    } else {
                        char_id
                    };
                    super::movement::apply_lethal_non_combat_death(
                        world_data,
                        store,
                        state,
                        target_conn,
                        i64::from(char_id),
                        char_id,
                        killer_id,
                        snap.flags,
                        now_ms,
                        false,
                        outbound,
                    );
                    continue;
                }
                if wake_player_sleep(state, target_conn) {
                    refresh_player_after_effect_change(
                        world_data,
                        store,
                        state,
                        target_conn,
                        now_ms,
                        false,
                        outbound,
                    );
                }
                super::items::refresh_player_conditional_stats_after_hp_change(
                    world_data,
                    store,
                    state,
                    target_conn,
                    super::items::HpRefreshChange {
                        old_hp: f64::from(snap.hp),
                        new_hp: f64::from(new_hp),
                        send_status_update: false,
                    },
                    outbound,
                );
            }
            PeriodicKind::Hot => {
                if !can_change_hp(&target_imp) {
                    continue;
                }
                let new_hp = (snap.hp + tick.amount as f32).min(snap.max_hp);
                if new_hp <= snap.hp {
                    continue;
                }
                let _ = state.hot_world.set_vitals(
                    char_id,
                    new_hp,
                    snap.max_hp,
                    snap.mp,
                    snap.max_mp,
                    snap.cp,
                    snap.max_cp,
                );
                let status = build_vitals_status_update(
                    char_id as i32,
                    f64::from(new_hp),
                    f64::from(snap.max_hp),
                    f64::from(snap.mp),
                    f64::from(snap.max_mp),
                    f64::from(snap.cp),
                    f64::from(snap.max_cp),
                );
                queue_send(&mut state.sessions, target_conn, &status, outbound);
                super::items::refresh_player_conditional_stats_after_hp_change(
                    world_data,
                    store,
                    state,
                    target_conn,
                    super::items::HpRefreshChange {
                        old_hp: f64::from(snap.hp),
                        new_hp: f64::from(new_hp),
                        send_status_update: false,
                    },
                    outbound,
                );
            }
            PeriodicKind::ManaDot => {
                if !can_change_mp(&target_imp) {
                    continue;
                }
                let new_mp = (snap.mp - tick.amount as f32).max(0.0);
                if new_mp >= snap.mp {
                    continue;
                }
                let _ = state.hot_world.set_vitals(
                    char_id,
                    snap.hp,
                    snap.max_hp,
                    new_mp,
                    snap.max_mp,
                    snap.cp,
                    snap.max_cp,
                );
                let status = build_vitals_status_update(
                    char_id as i32,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                    f64::from(new_mp),
                    f64::from(snap.max_mp),
                    f64::from(snap.cp),
                    f64::from(snap.max_cp),
                );
                queue_send(&mut state.sessions, target_conn, &status, outbound);
            }
            PeriodicKind::ManaHot => {
                if !can_change_mp(&target_imp) {
                    continue;
                }
                let new_mp = (snap.mp + tick.amount as f32).min(snap.max_mp);
                if new_mp <= snap.mp {
                    continue;
                }
                let _ = state.hot_world.set_vitals(
                    char_id,
                    snap.hp,
                    snap.max_hp,
                    new_mp,
                    snap.max_mp,
                    snap.cp,
                    snap.max_cp,
                );
                let status = build_vitals_status_update(
                    char_id as i32,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                    f64::from(new_mp),
                    f64::from(snap.max_mp),
                    f64::from(snap.cp),
                    f64::from(snap.max_cp),
                );
                queue_send(&mut state.sessions, target_conn, &status, outbound);
            }
        }
        let _ = tick.effect_id;
    }
}

/// Applies due periodic ticks on NPC/summon targets. DoT damage is attributed
/// to `source_id` for aggro/combat entry but does not wake a sleeping NPC.
fn apply_npc_periodic_events(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    events: Vec<(u32, PendingPeriodicTick)>,
    outbound: &mut Vec<OutboundCmd>,
) {
    for (npc_id, tick) in events {
        let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
            continue;
        };
        if npc.dead {
            continue;
        }
        let attackable = npc.template.is_attackable();
        let killable = npc.template.is_killable();
        let Some(snap) = state.hot_world.get_entity(npc_id) else {
            continue;
        };
        let npc_imp = npc_impairments(state, npc_id, now_ms);
        let (new_hp, new_mp) = match tick.kind {
            PeriodicKind::Dot => {
                if !can_change_hp(&npc_imp) {
                    continue;
                }
                let can_kill = tick.fatal_dot && killable;
                let taken = dot_tick_damage(f64::from(snap.hp), tick.amount, can_kill) as f32;
                if taken <= 0.0 {
                    continue;
                }
                if can_kill && snap.hp - taken <= 0.0 {
                    super::combat::apply_damage_with_stats_overhit_flags(
                        world_data,
                        store,
                        state,
                        tick.source_id,
                        npc_id,
                        taken.ceil().max(1.0) as i32,
                        now_ms,
                        false,
                        false,
                        false,
                        outbound,
                    );
                    continue;
                }
                (
                    if can_kill {
                        (snap.hp - taken).max(0.0)
                    } else {
                        (snap.hp - taken).max(1.0)
                    },
                    snap.mp,
                )
            }
            PeriodicKind::Hot => {
                if !can_change_hp(&npc_imp) {
                    continue;
                }
                ((snap.hp + tick.amount as f32).min(snap.max_hp), snap.mp)
            }
            PeriodicKind::ManaDot => {
                if !can_change_mp(&npc_imp) {
                    continue;
                }
                (snap.hp, (snap.mp - tick.amount as f32).max(0.0))
            }
            PeriodicKind::ManaHot => {
                if !can_change_mp(&npc_imp) {
                    continue;
                }
                (snap.hp, (snap.mp + tick.amount as f32).min(snap.max_mp))
            }
        };
        if new_hp == snap.hp && new_mp == snap.mp {
            continue;
        }
        let _ = state.hot_world.set_vitals(
            npc_id,
            new_hp,
            snap.max_hp,
            new_mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        let status = build_vitals_status_update(
            npc_id as i32,
            f64::from(new_hp),
            f64::from(snap.max_hp),
            f64::from(new_mp),
            f64::from(snap.max_mp),
            0.0,
            0.0,
        );
        broadcast_to_npc_viewers(state, npc_id, Some(tick.source_id), &status, outbound);
        if tick.kind == PeriodicKind::Dot && attackable && tick.source_id != 0 {
            let taken = (snap.hp - new_hp).max(0.0);
            if taken > 0.0 {
                let (acting_lvl, attacker_lvl) =
                    super::combat::attacker_drop_levels(state, tick.source_id);
                state
                    .npc_world
                    .record_drop_attacker_levels(npc_id, acting_lvl, attacker_lvl);
                let contrib_lvl = if acting_lvl > 0.0 {
                    acting_lvl
                } else {
                    attacker_lvl
                };
                let contrib_owner = state
                    .npc_world
                    .summons
                    .get(&tick.source_id)
                    .map(|s| s.owner_char_id as u32)
                    .unwrap_or(tick.source_id);
                state.npc_world.record_npc_damage_contrib(
                    npc_id,
                    contrib_owner,
                    contrib_lvl,
                    f64::from(taken),
                );
            }
            super::combat::enter_npc_combat(state, npc_id, tick.source_id, now_ms, outbound);
        }
        let _ = tick.effect_id;
    }
}

/// Processes due effect expirations and pending death-effect stat recomputes on the tick clock.
pub(super) fn tick_effects(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    // Periodic ticks run before expiry pruning so a tick due at expires_at
    // still fires on the final tick (JS setInterval + timeout ordering).
    let player_ticks = collect_player_periodic_events(state, now_ms);
    apply_player_periodic_events(world_data, store, state, now_ms, player_ticks, outbound);
    let npc_ticks = collect_npc_periodic_events(state, now_ms);
    apply_npc_periodic_events(world_data, store, state, now_ms, npc_ticks, outbound);

    let mut refresh_conns: Vec<(u64, bool)> = Vec::new();
    for (&conn_id, session) in &mut state.sessions {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        if session.pending_death_effect_recompute {
            session.pending_death_effect_recompute = false;
            refresh_conns.push((conn_id, true));
            continue;
        }
        let Some(due_ms) = session.next_effect_expiry_ms else {
            continue;
        };
        if now_ms < due_ms {
            continue;
        }
        let removed = prune_expired(&mut session.effects, now_ms);
        session.next_effect_expiry_ms = next_expiry_ms(&session.effects);
        sync_elemental_seeds_with_effects(&mut session.elemental_seeds, &session.effects, now_ms);
        if !removed.is_empty() {
            let recompute = removed.iter().any(ActiveEffect::has_stats);
            refresh_conns.push((conn_id, recompute));
        }
    }

    for (conn_id, recompute) in refresh_conns {
        refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, recompute, outbound,
        );
    }

    let mut expired_npcs: Vec<u32> = Vec::new();
    let mut seen_npcs: HashSet<u32> = HashSet::new();
    while let Some(top) = state.npc_world.pending_effect_expiries.peek() {
        if top.0.at_ms > now_ms {
            break;
        }
        let npc_id = state.npc_world.pending_effect_expiries.pop().unwrap().0.npc_id;
        if !seen_npcs.insert(npc_id) {
            continue;
        }
        let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
            let detached_owner_conn = state
                .npc_world
                .summons
                .get(&npc_id)
                .filter(|s| {
                    state.npc_world.owner_to_summon.get(&s.owner_char_id).copied() == Some(npc_id)
                })
                .and_then(|s| state.char_to_conn.get(&s.owner_char_id).copied())
                .filter(|conn| {
                    state.sessions.get(conn).is_some_and(|sess| {
                        sess.pending_appear.as_ref().is_some_and(|p| {
                            p.moved_summon
                                .as_ref()
                                .is_some_and(|m| m.npc_id() == npc_id && !m.is_dead())
                        })
                    })
                });
            if let Some(owner_conn) = detached_owner_conn {
                let mut next_ms = None;
                let mut any_removed = false;
                if let Some(effs) = state.npc_world.npc_effects.get_mut(&npc_id) {
                    let removed = prune_expired(effs, now_ms);
                    any_removed = !removed.is_empty();
                    next_ms = next_expiry_ms(effs);
                    if effs.is_empty() {
                        state.npc_world.npc_effects.remove(&npc_id);
                    }
                }
                state.npc_world.schedule_effect_expiry(npc_id, next_ms);
                if any_removed {
                    super::progression::mark_pending_summon_effect_refresh(state, owner_conn);
                }
                continue;
            }
            state.npc_world.npc_effects.remove(&npc_id);
            continue;
        };
        if npc.dead {
            state.npc_world.npc_effects.remove(&npc_id);
            continue;
        }
        let mut next_ms = None;
        let mut any_removed = false;
        if let Some(effs) = state.npc_world.npc_effects.get_mut(&npc_id) {
            let removed = prune_expired(effs, now_ms);
            any_removed = !removed.is_empty();
            next_ms = next_expiry_ms(effs);
            if effs.is_empty() {
                state.npc_world.npc_effects.remove(&npc_id);
            }
        }
        state.npc_world.schedule_effect_expiry(npc_id, next_ms);
        if any_removed {
            expired_npcs.push(npc_id);
        }
    }

    for npc_id in expired_npcs {
        if let (Some(npc), Some(snap)) = (
            state.npc_world.npcs.get(&npc_id),
            state.hot_world.get_entity(npc_id),
        ) {
            let effs = state
                .npc_world
                .npc_effects
                .get(&npc_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let npc_pkt =
                build_npc_info_packet_with_effects(npc, &snap, show_monster_level, effs, now_ms);
            broadcast_to_npc_viewers(state, npc_id, None, &npc_pkt, outbound);
            if state.npc_world.summons.contains_key(&npc_id) {
                super::summon::send_summon_status_to_owner(state, npc_id, now_ms, outbound);
            }
        }
    }

    // C4 sonic/force charge stack expiry and death cleanup.
    super::skill_requirements::tick_charges(state, now_ms, outbound);
    // Toggle upkeep (MP/HP drains, Relax seated/full-HP, Fake Death auto-off).
    super::toggle_skills::tick_toggle_state(world_data, store, state, now_ms, outbound);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{SkillDef, SkillLevelDef};
    use crate::persistence::{NewCharacterSpec, NewSkillSpec, WorldStore};
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn passive_npc_protection_survives_a_temporary_modifier_and_its_expiry() {
        use crate::game_server::teleport::tests::{setup_runtime, spawn_npc_in_world};
        let (_dir, runtime) = setup_runtime();
        let world = &runtime.world_data;
        let mut state = runtime.state.lock().unwrap();
        let id = spawn_npc_in_world(world, &mut state, 12002, 0, 0, 0);
        let read = |s: &WorldState, at: u64, name: &str| {
            effect_target_land_info(world, s, id, at, Some(name), "water")
                .unwrap().trait_resist_modifier
        };
        assert_eq!(read(&state, 1000, "shock"), 0.1);
        assert_eq!(read(&state, 1000, "confusion"), 0.0);
        let sem = resolve_rule(1040, 1, "Shield", 0., 1200., true, 400.);
        let mut effect = build_effect_from_semantic(1040, 1, "Shield", 1200, &sem, 1000).unwrap();
        effect.stats = vec![("stunVuln".into(), 0.5), ("stunResist".into(), 20.)];
        state.npc_world.npc_effects.insert(id, vec![effect]);
        assert!((read(&state, 2199, "shock") - 0.04).abs() < 1e-9);
        assert_eq!(read(&state, 2200, "shock"), 0.1);
        assert_eq!(read(&state, 2200, "paralyze"), 0.1);
    }

    fn buff_test_world() -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, u32) {
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.add_test_skill(SkillDef {
            self_id: 1040,
            name: "Shield".to_string(),
            passive: false,
            spell: true,
            distance: 400,
            hit_time: 4000,
            reuse: 6000,
            buff: 1_200_000,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
                summon_activation_time_s: 0,
                summon_activation_chance: 0,
                summon_save_cubic_on_exit: false,
            levels: vec![1, 2, 3],
            level_defs: vec![
                SkillLevelDef { level: 1, power: 1.0, mp: 10.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0, magic_level: None, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                SkillLevelDef { level: 2, power: 1.0, mp: 23.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0, magic_level: None, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                SkillLevelDef { level: 3, power: 1.0, mp: 39.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0, magic_level: None, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
            ],
        });
        world_data.add_test_skill(SkillDef {
            self_id: 1068,
            name: "Might".to_string(),
            passive: false,
            spell: true,
            distance: 400,
            hit_time: 4000,
            reuse: 6000,
            buff: 1_200_000,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
                summon_activation_time_s: 0,
                summon_activation_chance: 0,
                summon_save_cubic_on_exit: false,
            levels: vec![1, 2, 3],
            level_defs: vec![
                SkillLevelDef { level: 1, power: 1.0, mp: 10.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0, magic_level: None, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                SkillLevelDef { level: 2, power: 1.0, mp: 20.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0, magic_level: None, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                SkillLevelDef { level: 3, power: 1.0, mp: 35.0, mp_consume1: 0.0, mp_consume2: 0.0, hp: 0.0, magic_level: None, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
            ],
        });

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!(
            "l2_effects_unit_{}_{nanos}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        let _ = std::fs::remove_file(&db_path);

        store.ensure_account("headless_3", "").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_3".to_string(),
                name: "WireMystic3".to_string(),
                class_id: 10,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 300.0,
                max_hp: 300.0,
                mp: 400.0,
                max_mp: 400.0,
                cp: 120.0,
                max_cp: 120.0,
                loc_x: -81392,
                loc_y: 243424,
                loc_z: -3720,
                starter_items: Vec::new(),
                starter_skills: vec![
                    NewSkillSpec { self_id: 1040, name: "Shield".to_string(), passive: false, level: 1 },
                    NewSkillSpec { self_id: 1068, name: "Might".to_string(), passive: false, level: 1 },
                ],
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let player_id = ch.id as u32;
        let ch_rec = store.character_by_id(ch.id).unwrap();
        let (_, view, max_hp, max_mp, max_cp) = build_user_info_and_view_with_effects(
            &ch_rec,
            &world_data,
            0,
            true,
            0,
            false,
            &EffectStatModifiers::default(),
            0,
            false,
        );

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let npc_world = NpcWorld::new(7);
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: max_hp as f32,
                max_hp: max_hp as f32,
                mp: max_mp as f32,
                max_mp: max_mp as f32,
                cp: max_cp as f32,
                max_cp: max_cp as f32,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: -81392.0,
                y: 243424.0,
                z: -3720.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_id, -81392.0, 243424.0);

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.known_skills.insert(1040, (1, false));
        session.known_skills.insert(1068, (1, false));
        session.target_id = Some(player_id as i32);

        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(ch.id, 1u64);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        (world_data, Arc::new(Mutex::new(store)), state, player_id)
    }

    fn packets_of(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn serialize_restore_keeps_conditional_bool_and_periodic_fields() {
        let now = 10_000u64;
        let cond = EffectConditionalStat {
            condition: l2_skills_core::skill_rules::CondStatConditionDef {
                actor_hp_percent_at_most: Some(60.0),
                moving: None,
                seated: None,
                walking: None,
            },
            requires: None,
            stats: vec![("p_atk".to_string(), 1.5)],
        };
        let make = |stats: Vec<(String, f64)>,
                    conditional: Vec<EffectConditionalStat>,
                    bools: Vec<(String, bool)>,
                    dot: Option<PeriodicTick>,
                    hot: Option<PeriodicTick>| ActiveEffect {
            key: "combo".to_string(),
            id: 9900,
            level: 1,
            name: "Combo".to_string(),
            kind: EffectKind::Buff,
            category: "combo".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats,
            conditional_stats: conditional,
            bool_stats: bools,
            dot,
            hot,
            mana_dot: None,
            mana_hot: None,
            source_id: 9001,
            source_playable: false,
            expires_at_ms: Some(now + 60_000),
            sequence: 1,
        };
        let tick = |amount: f64| PeriodicTick {
            interval_ms: 1_000,
            remaining: 3,
            amount,
            next_at_ms: now + 1_000,
        };
        let eff = make(
            vec![("p_def".to_string(), 5.0)],
            vec![cond.clone()],
            vec![("silentMoving".to_string(), true)],
            Some(tick(10.0)),
            Some(tick(20.0)),
        );
        assert!(eff.has_stats(), "stats/conditional/bool keep has_stats true");
        let json = serialize_effects_json(std::slice::from_ref(&eff), now);
        assert!(json.contains("\"conditionalStats\""), "conditionalStats persisted: {json}");
        assert!(json.contains("\"silentMoving\":true"), "bool stats persisted in stats: {json}");
        assert!(json.contains("\"dot\""), "periodic tick state is persisted: {json}");
        let mut next_seq = 2;
        let restored = restore_effects_from_json(&json, now + 500, &mut next_seq);
        assert_eq!(restored.len(), 1, "buff restored");
        let r = &restored[0];
        assert!(
            r.stats.iter().any(|(k, v)| k == "p_def" && (*v - 5.0).abs() < 1e-9),
            "numeric stats restored: {:?}",
            r.stats
        );
        assert_eq!(r.conditional_stats, eff.conditional_stats);
        assert_eq!(r.bool_stats, eff.bool_stats);
        let rdot = r.dot.as_ref().expect("DoT tick state restored");
        let rhot = r.hot.as_ref().expect("HoT tick state restored");
        assert_eq!(rdot.amount, 10.0);
        assert_eq!(rdot.remaining, 3);
        assert_eq!(rdot.interval_ms, 1000);
        assert_eq!(rhot.amount, 20.0);
        assert_eq!(rhot.remaining, 3);

        // Debuff with mana_dot/mana_hot round-trips; expired debuff and toggles are dropped.
        let mut debuff = make(vec![("pAtkMul".to_string(), 0.9)], Vec::new(), Vec::new(), None, None);
        debuff.key = "test_debuff".to_string();
        debuff.id = 9903;
        debuff.kind = EffectKind::Debuff;
        debuff.mana_dot = Some(tick(7.0));
        debuff.mana_hot = Some(tick(3.0));
        let mut toggle_eff = make(vec![("pAtkAdd".to_string(), 10.0)], Vec::new(), Vec::new(), None, None);
        toggle_eff.key = "test_toggle".to_string();
        toggle_eff.id = 9904;
        toggle_eff.toggle = true;
        toggle_eff.expires_at_ms = None;
        let mut expired_debuff = debuff.clone();
        expired_debuff.key = "expired_debuff".to_string();
        expired_debuff.id = 9905;
        expired_debuff.expires_at_ms = Some(now);
        let mixed_json = serialize_effects_json(&[debuff, toggle_eff, expired_debuff], now);
        assert!(mixed_json.contains("test_toggle"), "toggles must persist across relogin");
        assert!(!mixed_json.contains("expired_debuff"), "expired debuffs must not persist");
        let mut seq2 = 1;
        let mixed_restored = restore_effects_from_json(&mixed_json, now, &mut seq2);
        assert_eq!(mixed_restored.len(), 2);
        let restored_debuff = mixed_restored.iter().find(|e| e.key == "test_debuff").unwrap();
        assert_eq!(restored_debuff.kind, EffectKind::Debuff);
        assert_eq!(restored_debuff.mana_dot.as_ref().map(|t| t.amount), Some(7.0));
        assert_eq!(restored_debuff.mana_hot.as_ref().map(|t| t.amount), Some(3.0));
        let restored_toggle = mixed_restored.iter().find(|e| e.key == "test_toggle").unwrap();
        assert!(restored_toggle.toggle);
        assert!(restored_toggle.expires_at_ms.is_none());

        // Corrupt oversized periodic ticks are rejected by parse_periodic_tick_json.
        let bad_tick = parse_json("{\"intervalMs\":999999999,\"remaining\":999999,\"amount\":10,\"nextAt\":0}").unwrap();
        assert!(parse_periodic_tick_json(Some(&bad_tick), now, unix_now_ms()).is_none());
        assert!(r.has_stats());
        // has_stats also holds when only conditional stats are present, and stays
        // false for a periodic-only effect with no stat payload.
        let conditional_only = make(Vec::new(), vec![cond], Vec::new(), None, None);
        assert!(conditional_only.has_stats());
        let periodic_only = make(Vec::new(), Vec::new(), Vec::new(), Some(tick(10.0)), None);
        assert!(!periodic_only.has_stats());
    }

    #[test]
    fn self_buff_updates_stats_emits_abnormal_expires_and_persists() {
        let (world_data, store, mut state, player_id) = buff_test_world();
        let base_p_def = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat.p_def;
        let t0 = state.wall_clock.now_ms();

        // 1. Cast Shield Lv1 (1040) on self via handle_skill_use_request + tick_combat
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1040, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48)); // SkillStarted
        let land_at = state
            .sessions
            .get(&1)
            .unwrap()
            .combat
            .active_cast
            .as_ref()
            .expect("active Shield cast")
            .land_at_ms;
        out.clear();
        tick_combat(&world_data, &store, &mut state, land_at, &mut out);
        let pkts = packets_of(&out);
        let abn = pkts.iter().find(|p| p[0] == 0x7f).expect("AbnormalStatusUpdate");
        let mut r = PacketReader::new(abn);
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1040);
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1200);

        let buffed_p_def = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat.p_def;
        assert!(
            buffed_p_def > base_p_def,
            "Shield must raise p_def ({base_p_def} -> {buffed_p_def})"
        );

        // 2. Serialization + DB persistence + restoration roundtrip preserves remaining buff
        let json = serialize_effects_json(&state.sessions.get(&1).unwrap().effects, t0 + 4000);
        {
            let mut st = store.lock().unwrap();
            st.save_character_effects(i64::from(player_id), &json).unwrap();
            assert_eq!(st.fetch_character_effects(i64::from(player_id)), json);
        }
        let mut seq = 10;
        let restored = restore_effects_from_json(&json, t0 + 5000, &mut seq);
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, 1040);

        // 3. Expiry on tick clock removes buff, emits empty AbnormalStatusUpdate, reverts p_def.
        // Tick at the effect's actual expiry (land_at + duration): the cast can start
        // a millisecond or more after t0 on a loaded host, and ticking at
        // t0 + 4000 + 1_200_000 would then land just before the effect expires.
        let expire_at = state
            .sessions
            .get(&1)
            .unwrap()
            .effects
            .iter()
            .find(|effect| effect.id == 1040)
            .and_then(|effect| effect.expires_at_ms)
            .expect("Shield has an expiry timestamp");
        out.clear();
        tick_effects(&world_data, &store, &mut state, expire_at, true, &mut out);
        let exp_pkts = packets_of(&out);
        let empty_abn = exp_pkts
            .iter()
            .find(|p| p[0] == 0x7f)
            .expect("empty AbnormalStatusUpdate on expiry");
        assert_eq!(PacketReader::new(empty_abn).read_h().unwrap(), 0);
        assert_eq!(
            state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat.p_def,
            base_p_def
        );

        // 4. Death clears active effects too
        out.clear();
        assert!(apply_skill_effect_to_target(
            &world_data,
            &store,
            &mut state,
            player_id,
            player_id,
            1068,
            1,
            t0 + 2_000_000,
            true,
            &mut out,
        ));
        assert!(!state.sessions.get(&1).unwrap().effects.is_empty());
        out.clear();
        clear_player_effects_on_death(
            &world_data,
            &store,
            &mut state,
            1,
            t0 + 2_000_100,
            &mut out,
        );
        assert!(state.sessions.get(&1).unwrap().effects.is_empty());
        let death_abn = packets_of(&out)
            .into_iter()
            .find(|p| p[0] == 0x7f)
            .expect("empty AbnormalStatusUpdate on death");
        assert_eq!(PacketReader::new(&death_abn).read_h().unwrap(), 0);
    }

    #[test]
    fn arcane_chaos_and_vortex_share_single_multi_debuff_slot() {
        let now = 1_000u64;
        let make = |id: u32, key: &str, family: Option<&str>, seq: u64| ActiveEffect {
            key: key.to_string(),
            id,
            level: 1,
            name: key.to_string(),
            kind: EffectKind::Debuff,
            category: "debuff".to_string(),
            stack_family: family.map(str::to_string),
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now + 30_000),
            sequence: seq,
        };
        let arcane = make(1338, "arcane_chaos", Some("multiple_debuff"), 1);
        let fire = make(1339, "fire_vortex", Some("multiple_debuff"), 2);

        // Equal-order debuffs refresh inside the unified C4 20-slot effect pool.
        let mut next_seq = 2;
        let mut store = vec![fire.clone()];
        assert!(
            apply_to_store(&mut store, &mut next_seq, arcane.clone(), now).is_some(),
            "Arcane Chaos (1338) refreshes Fire Vortex (1339) at equal stack order"
        );
        assert_eq!(store.len(), 1);
        assert_eq!(store[0].id, 1338);

        let mut store = vec![arcane.clone()];
        assert!(
            apply_to_store(&mut store, &mut next_seq, fire, now).is_some(),
            "Fire Vortex refreshes Arcane Chaos at equal stack order"
        );
        assert_eq!(store.len(), 1);
        assert_eq!(store[0].id, 1339);

        // Negative control: a debuff from another family still stacks with Arcane Chaos.
        let poison = make(129, "poison", None, 3);
        let mut store = vec![arcane];
        assert!(
            apply_to_store(&mut store, &mut next_seq, poison, now).is_some(),
            "unrelated poison debuff must still apply"
        );
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn focus_attack_bool_stat_and_dagger_situational_modifiers_resolve() {
        use l2_hot_combat_core::WeaponKind;
        use l2_skills_core::skill_rules::resolve_rule;

        let sem_317 = resolve_rule(317, 1, "Focus Attack", 0.0, 0.0, false, 0.0);
        let eff_317 = build_effect_from_semantic(317, 1, "Focus Attack", 0, &sem_317, 1000)
            .expect("Focus Attack toggle effect must build");
        let mods_317 = compute_modifiers(&[eff_317], 1000);
        assert!(mods_317.hit_main_target, "Focus Attack (317) must propagate hitMainTarget=true");

        let sem_356 = resolve_rule(356, 1, "Focus Chance", 0.0, 120000.0, false, 0.0);
        let eff_356 = build_effect_from_semantic(356, 1, "Focus Chance", 120000, &sem_356, 1000)
            .expect("Focus Chance buff must build");
        let sem_355 = resolve_rule(355, 1, "Focus Death", 0.0, 120000.0, false, 0.0);
        let eff_355 = build_effect_from_semantic(355, 1, "Focus Death", 120000, &sem_355, 1000)
            .expect("Focus Death buff must build");
        let mut data = LoadedWorldData::minimal_builtin();
        for (self_id, name) in [(355, "Focus Death"), (356, "Focus Chance")] {
            data.add_test_skill(SkillDef {
                self_id,
                name: name.to_string(),
                passive: false,
                spell: false,
                distance: 0,
                hit_time: 0,
                reuse: 0,
                buff: 120_000,
                summon_total_life_time: 0,
                summon_time_lost_idle: 0,
                summon_time_lost_active: 0,
                summon_item_id_ot: 0,
                summon_item_consume_steps: 0,
                summon_is_cubic: false,
                summon_activation_time_s: 0,
                summon_activation_chance: 0,
                summon_save_cubic_on_exit: false,
                levels: vec![1],
                level_defs: vec![SkillLevelDef {
                    level: 1,
                    power: 0.0,
                    mp: 0.0,
                    mp_consume1: 0.0,
                    mp_consume2: 0.0,
                    hp: 0.0,
                    magic_level: None,
                    item_id: 0,
                    item_count: 0,
                    item_count_ot: 0,
                    npc_id: 0,
                    reuse: None,
                }],
            });
        }
        let behind_knife = compute_situational_modifiers(
            &data,
            &[eff_356.clone(), eff_355.clone()],
            1000,
            "behind",
            WeaponKind::Knife,
        );
        let front_knife = compute_situational_modifiers(
            &data,
            &[eff_356.clone(), eff_355.clone()],
            1000,
            "front",
            WeaponKind::Knife,
        );
        let behind_sword = compute_situational_modifiers(
            &data,
            &[eff_356, eff_355],
            1000,
            "behind",
            WeaponKind::Sword,
        );
        assert!((behind_knife.p_crit_rate_mul - 1.6).abs() < 1e-6);
        assert!((front_knife.p_crit_rate_mul - 0.7).abs() < 1e-6);
        assert!((behind_knife.p_crit_damage_mul - 1.9).abs() < 1e-6);
        assert!((front_knife.p_crit_damage_mul - 0.7).abs() < 1e-6);
        assert!((behind_sword.p_crit_rate_mul - 1.0).abs() < 1e-6, "knife-only crit rate must not boost sword");
    }

    #[test]
    fn slot_level_uses_stack_order_and_seed_sync_tracks_effects() {
        let mut data = LoadedWorldData::minimal_builtin();
        for (id, name, levels) in [
            (1069u32, "Sleep", 24i32),
            (1201, "Dryad Root", 33),
            (1160, "Slow", 15),
            (1206, "Wind Shackle", 19),
            (1097, "Dreaming Spirit", 20),
            (1204, "Wind Walk", 2),
            (86, "Reflect Damage", 3),
            (2077, "Quick Step Potion", 1),
            (223, "Sting", 49),
            (4088, "Bleed", 12),
        ] {
            data.skill_defs.insert(
                id,
                crate::data_loader::SkillDef {
                    self_id: id,
                    name: name.to_string(),
                    passive: false,
                    spell: true,
                    distance: 600,
                    hit_time: 1500,
                    reuse: 6000,
                    buff: 30_000,
                    summon_total_life_time: 0,
                    summon_time_lost_idle: 0,
                    summon_time_lost_active: 0,
                    summon_item_id_ot: 0,
                    summon_item_consume_steps: 0,
                    summon_is_cubic: false,
                    summon_activation_time_s: 0,
                    summon_activation_chance: 0,
                    summon_save_cubic_on_exit: false,
                    levels: (1..=levels).collect(),
                    level_defs: (1..=levels)
                        .map(|lv| SkillLevelDef {
                            level: lv,
                            power: 1.0,
                            mp: 10.0,
                            mp_consume1: 2.0,
                            mp_consume2: 8.0,
                            hp: 0.0,
                            magic_level: None,
                            item_id: 0,
                            item_count: 0,
                            item_count_ot: 0,
                            npc_id: 0,
                            reuse: None,
                        })
                        .collect(),
                },
            );
        }
        let mk = |id: u32, level: i32, exp: u64| ActiveEffect {
            key: format!("k_{id}"),
            id,
            level,
            name: String::new(),
            kind: EffectKind::Debuff,
            category: String::new(),
            stack_family: None,
            stack_order: 0.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 1,
            source_playable: false,
            expires_at_ms: Some(exp),
            sequence: 1,
        };
        assert_eq!(effect_slot_level(&data, &mk(1069, 24, 9_000)), 1);
        assert_eq!(effect_slot_level(&data, &mk(1201, 33, 9_000)), 1);
        assert_eq!(effect_slot_level(&data, &mk(1160, 1, 9_000)), 2);
        assert_eq!(effect_slot_level(&data, &mk(1160, 15, 9_000)), 3);
        assert_eq!(effect_slot_level(&data, &mk(1206, 19, 9_000)), 3);
        assert_eq!(effect_slot_level(&data, &mk(1097, 20, 9_000)), 1);
        assert_eq!(effect_slot_level(&data, &mk(1204, 2, 9_000)), 2);
        assert_eq!(effect_slot_level(&data, &mk(86, 3, 9_000)), 3);
        assert_eq!(effect_slot_level(&data, &mk(2077, 1, 9_000)), 1);
        assert_eq!(effect_slot_level(&data, &mk(223, 49, 9_000)), 9);
        assert_eq!(effect_slot_level(&data, &mk(4088, 12, 9_000)), 9);
        assert_eq!(l2_skills_core::lifecycle::cancel_rate(effect_slot_level(&data, &mk(1204, 2, 9_000))), 75.0);
        assert_eq!(l2_skills_core::lifecycle::cancel_rate(effect_slot_level(&data, &mk(86, 3, 9_000))), 75.0);

        // Seed sync & consumed visual removal.
        let mut effects = vec![mk(1285, 1, 10_000), mk(1286, 1, 10_000)];
        let mut seeds = vec![
            ("fire".to_string(), 10_000),
            ("water".to_string(), 10_000),
            ("wind".to_string(), 10_000),
        ];
        sync_elemental_seeds_with_effects(&mut seeds, &effects, 1_000);
        assert_eq!(seeds.len(), 2, "wind without active 1287 effect must be pruned");
        seeds.retain(|(e, _)| e != "fire");
        assert!(remove_consumed_seed_effects(&mut effects, &seeds, 1_000));
        assert!(effects.iter().all(|e| e.id != 1285));
        assert!(effects.iter().any(|e| e.id == 1286));
    }

    #[test]
    fn clear_effects_on_death_preserves_buffs_drops_debuffs_and_toggles() {
        let now = 10_000u64;
        let mk = |id: u32, key: &str, kind: EffectKind, category: &str, toggle: bool, exp: Option<u64>| ActiveEffect {
            key: key.to_string(),
            id,
            level: 1,
            name: key.to_string(),
            kind,
            category: category.to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: exp,
            sequence: u64::from(id),
        };
        let mut with_blessing = vec![
            mk(1323, "blessing_of_noblesse", EffectKind::Buff, "buff", false, Some(now + 60_000)),
            mk(1068, "might", EffectKind::Buff, "buff", false, Some(now + 60_000)),
            mk(1040, "shield_expired", EffectKind::Buff, "buff", false, Some(now)),
            mk(0, super::super::henna::HENNA_EFFECT_KEY, EffectKind::ItemPassive, "henna", false, None),
            mk(9001, "other_passive", EffectKind::ItemPassive, "buff", false, None),
            mk(129, "poison", EffectKind::Debuff, "poison", false, Some(now + 30_000)),
            mk(4515, "raid_petrification", EffectKind::Debuff, "paralyze", false, Some(now + 120_000)),
            mk(1376, "heroic_dread", EffectKind::Debuff, "fear", false, Some(now + 30_000)),
            mk(312, "vicious_stance", EffectKind::Buff, "buff", true, None),
        ];
        with_blessing[0].bool_stats.push(("preserveAbnormal".to_string(), true));
        let (changed, preserved) = clear_effects_on_death(&mut with_blessing, now);
        assert!(changed);
        assert!(preserved);
        let kept_keys: Vec<&str> = with_blessing.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(kept_keys, vec!["might", super::super::henna::HENNA_EFFECT_KEY]);

        // Generic non-1323 preserveAbnormal effect also preserves buffs and is consumed itself.
        let mut custom_preserve = vec![
            mk(9999, "custom_preserve", EffectKind::Buff, "buff", false, Some(now + 60_000)),
            mk(1068, "might", EffectKind::Buff, "buff", false, Some(now + 60_000)),
            mk(129, "poison", EffectKind::Debuff, "poison", false, Some(now + 30_000)),
        ];
        custom_preserve[0].bool_stats.push(("preserveAbnormal".to_string(), true));
        let (c_changed, c_preserved) = clear_effects_on_death(&mut custom_preserve, now);
        assert!(c_changed && c_preserved);
        assert_eq!(
            custom_preserve.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(),
            vec!["might"]
        );

        let mut without_blessing = vec![
            mk(1068, "might", EffectKind::Buff, "buff", false, Some(now + 60_000)),
            mk(0, super::super::henna::HENNA_EFFECT_KEY, EffectKind::ItemPassive, "henna", false, None),
            mk(129, "poison", EffectKind::Debuff, "poison", false, Some(now + 30_000)),
        ];
        let (changed2, preserved2) = clear_effects_on_death(&mut without_blessing, now);
        assert!(changed2);
        assert!(!preserved2);
        let kept_keys2: Vec<&str> = without_blessing.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(kept_keys2, vec![super::super::henna::HENNA_EFFECT_KEY]);
    }

    #[test]
    fn enchanted_effect_normalizes_cleanse_stack_order_and_landed_duration() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        // 1. Cleanse normalization: Bleed 96 (base max 6 -> 101/141), Curse Poison 1168 (7 -> 101/141),
        //    Paralyze 1170 (1 -> 101/141) must match Cure/Purify max_level<=9 checks.
        for (sid, expected_base, key, cat, cap) in [
            (96u32, 6, "bleed", "bleed", 9),
            (1168u32, 7, "poison", "poison", 9),
            (1170u32, 13, "paralyze", "paralyze", 13),
        ] {
            for wire_lv in [101, 141] {
                let norm = normalize_effect_base_level(&wd, sid, wire_lv);
                assert_eq!(norm, expected_base, "skill {sid} wire {wire_lv} -> base {expected_base}");
                assert!(!l2_skills_core::lifecycle::cleanse_matches(
                    key, cat, sid as i32, wire_lv, Some(cat), None, Some(cap),
                ));
                assert!(l2_skills_core::lifecycle::cleanse_matches(
                    key, cat, sid as i32, norm, Some(cat), None, Some(cap),
                ));
            }
        }

        // 2. Stack order & displacement: +1 Cost (141) < +30 Power (130), +1 Power (101) refreshes +1 Cost (141),
        //    and key-only enchanted lower base (3+1=101 -> 3.001) yields to unenchanted lv 9 (9.000).
        let mk_sem = |key: &str, fam: Option<&str>| {
            let mut s = resolve_rule(1035, 4, "Test", 0.0, 60_000.0, true, 600.0);
            s.skill_type = "effect".to_string();
            s.target = "enemy".to_string();
            s.effect = Some(key.to_string());
            s.effect_type = Some("debuff".to_string());
            s.stack_family = fam.map(str::to_string);
            s.stack_order = None;
            s
        };
        let sem_ms = mk_sem("mental_shield", None);
        let cost1 = build_effect_from_semantic_with_base_level(1035, 141, 4, "MS", 60_000, &sem_ms, 0).unwrap();
        let pow1 = build_effect_from_semantic_with_base_level(1035, 101, 4, "MS", 60_000, &sem_ms, 0).unwrap();
        let pow30 = build_effect_from_semantic_with_base_level(1035, 130, 4, "MS", 60_000, &sem_ms, 0).unwrap();
        assert_eq!(cost1.level, 141);
        assert_eq!(pow30.level, 130);
        assert!((cost1.stack_order - 4.001).abs() < 1e-9);
        assert!((pow1.stack_order - 4.001).abs() < 1e-9);
        assert!((pow30.stack_order - 4.030).abs() < 1e-9);

        let mut seq = 0u64;
        let mut store_vec = vec![cost1.clone()];
        assert!(apply_to_store(&mut store_vec, &mut seq, pow30, 0).is_some(), "+30 Power must replace +1 Cost");
        assert_eq!(store_vec[0].level, 130);
        assert!(apply_to_store(&mut store_vec, &mut seq, cost1.clone(), 0).is_none(), "+1 Cost must not replace +30 Power");
        let mut eq_vec = vec![cost1];
        assert!(apply_to_store(&mut eq_vec, &mut seq, pow1, 0).is_some(), "+1 Power must refresh +1 Cost");
        assert_eq!(eq_vec[0].level, 101);

        let sem_p = mk_sem("poison", None);
        let p_low_ench = build_effect_from_semantic_with_base_level(129, 101, 3, "Poison", 30_000, &sem_p, 0).unwrap();
        let p_high_base = build_effect_from_semantic_with_base_level(1168, 9, 9, "Poison", 30_000, &sem_p, 0).unwrap();
        let mut cross_vec = vec![p_low_ench.clone()];
        assert!(apply_to_store(&mut cross_vec, &mut seq, p_high_base, 0).is_some(), "unenchanted lv 9 must replace lv 3+1");
        assert_eq!(cross_vec[0].level, 9);
        assert!(apply_to_store(&mut cross_vec, &mut seq, p_low_ench, 0).is_none(), "lv 3+1 must not replace unenchanted lv 9");

        // 3. Landed Bluff (358) duration_mul must scale with enchanted wire level (101 -> +10% duration).
        let db = std::env::temp_dir().join(format!("l2-eff-ench-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&db);
        let (st, _) = WorldStore::open(&db).expect("open db");
        let st_m = Arc::new(Mutex::new(st));
        let mut hot_world = l2_hot_world_core::HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = super::super::npc_world::NpcWorld::new(1);
        let mob_id = 0x4000_0099u32;
        let tmpl = Arc::clone(wd.npc_templates.values().find(|t| t.is_attackable()).expect("attackable npc"));
        npc_world.npcs.insert(
            mob_id,
            super::super::npc_world::NpcInstance {
                id: mob_id, template: tmpl, blueprint: None, head: 0, dead: false,
                state_run: false, show_summon_animation: false, state_attack: false,
                combat: None, spoil: None, sown: None, home_x: 0, home_y: 0, home_z: 0,
            },
        );
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: mob_id, flags: FLAG_ALIVE, hp: 5000.0, max_hp: 5000.0,
            mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0, hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: 0.0, y: 0.0, z: 0.0, move_speed: 0.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world,
            ground_items: super::super::ground_items::GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut out = Vec::new();
        assert!(apply_landed_skill_effect_to_target(&wd, &st_m, &mut state, 1001, mob_id, 358, 1, 1_000, false, &mut out));
        let base_dur = state.npc_world.npc_effects[&mob_id][0].expires_at_ms.unwrap() - 1_000;
        state.npc_world.npc_effects.remove(&mob_id);
        assert!(apply_landed_skill_effect_to_target(&wd, &st_m, &mut state, 1001, mob_id, 358, 101, 1_000, false, &mut out));
        let ench_eff = &state.npc_world.npc_effects[&mob_id][0];
        let ench_dur = ench_eff.expires_at_ms.unwrap() - 1_000;
        assert_eq!(ench_eff.level, 101, "wire level preserved on ActiveEffect");
        assert_eq!(ench_dur, (base_dur as f64 * 1.10).round() as u64, "Bluff 101 must scale duration by 1.10x: {base_dur} -> {ench_dur}");
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn apply_to_store_20_debuffs_rejects_buff_and_evicts_oldest_debuff() {
        let now = 10_000u64;
        let mk_effect = |id: u32, key: &str, kind: EffectKind, seq: u64, expires_at_ms: u64| {
            ActiveEffect {
                key: key.to_string(),
                id,
                level: 1,
                name: key.to_string(),
                kind,
                category: if kind == EffectKind::Debuff { "debuff" } else { "buff" }.to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: 0,
                source_playable: false,
                expires_at_ms: Some(expires_at_ms),
                sequence: seq,
            }
        };

        // 20 active debuffs + incoming regular buff -> rejected, debuffs and next_seq unchanged.
        let mut store: Vec<ActiveEffect> = (1..=20u32)
            .map(|i| mk_effect(2000 + i, &format!("d{i}"), EffectKind::Debuff, u64::from(i), now + 60_000))
            .collect();
        let mut next_seq = 20u64;
        let inc_buff = mk_effect(1040, "inc_buff", EffectKind::Buff, 0, now + 60_000);
        assert!(apply_to_store(&mut store, &mut next_seq, inc_buff.clone(), now).is_none());
        assert_eq!(store.len(), 20);
        assert_eq!(next_seq, 20);
        assert!(store.iter().all(|e| e.kind == EffectKind::Debuff));

        // Enchanted regular buff (level 101 fast path) is also rejected when 20 debuffs occupy the pool.
        let mut inc_ench_buff = inc_buff.clone();
        inc_ench_buff.level = 101;
        assert!(apply_to_store(&mut store, &mut next_seq, inc_ench_buff, now).is_none());
        assert_eq!(store.len(), 20);
        assert_eq!(next_seq, 20);

        // Positive control: 20 debuffs where d1 is already expired -> pruning frees slot for buff.
        let mut store_with_expired = store.clone();
        store_with_expired[0].expires_at_ms = Some(now - 1);
        let mut next_seq_exp = 20u64;
        let removed_exp = apply_to_store(&mut store_with_expired, &mut next_seq_exp, inc_buff, now)
            .expect("pruning expired debuff must allow incoming buff");
        assert_eq!(removed_exp.len(), 1);
        assert_eq!(removed_exp[0].key, "d1");
        assert_eq!(store_with_expired.len(), 20);
        assert_eq!(next_seq_exp, 21);
        assert!(store_with_expired.iter().any(|e| e.key == "inc_buff"));

        // 20 active debuffs + 21st debuff -> accepted, evicts oldest debuff (d1), leaves 20 debuffs.
        let inc_debuff = mk_effect(2021, "d21", EffectKind::Debuff, 0, now + 60_000);
        let removed = apply_to_store(&mut store, &mut next_seq, inc_debuff, now)
            .expect("21st debuff must be accepted");
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].key, "d1");
        assert_eq!(store.len(), 20);
        assert_eq!(next_seq, 21);
        assert!(store.iter().any(|e| e.key == "d21"));
        assert!(!store.iter().any(|e| e.key == "d1"));
    }

    #[test]
    fn apply_to_store_with_limits_and_pack_unpack_roundtrip() {
        // Pack/unpack roundtrip covers default, custom, and clamped extremes.
        for (input, expected) in [
            (EffectSlotLimits::CANONICAL_C4, EffectSlotLimits { buff_limit: 20, debuff_reserved_slots: 0 }),
            (EffectSlotLimits::clamped(20, 10), EffectSlotLimits { buff_limit: 20, debuff_reserved_slots: 10 }),
            (EffectSlotLimits { buff_limit: 0, debuff_reserved_slots: 0 }, EffectSlotLimits { buff_limit: 1, debuff_reserved_slots: 0 }),
            (EffectSlotLimits { buff_limit: 99, debuff_reserved_slots: 0 }, EffectSlotLimits { buff_limit: 30, debuff_reserved_slots: 0 }),
            (EffectSlotLimits { buff_limit: 25, debuff_reserved_slots: 20 }, EffectSlotLimits { buff_limit: 25, debuff_reserved_slots: 5 }),
            (EffectSlotLimits { buff_limit: usize::MAX, debuff_reserved_slots: usize::MAX }, EffectSlotLimits { buff_limit: 30, debuff_reserved_slots: 0 }),
        ] {
            assert_eq!(unpack_effect_slot_limits(pack_effect_slot_limits(input)), expected);
        }

        let now = 20_000u64;
        let mk_effect = |id: u32, key: &str, kind: EffectKind, seq: u64, level: i32| ActiveEffect {
            key: key.to_string(),
            id,
            level,
            name: key.to_string(),
            kind,
            category: if kind == EffectKind::Debuff { "debuff" } else { "buff" }.to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now + 60_000),
            sequence: seq,
        };
        let canonical = EffectSlotLimits::CANONICAL_C4;
        let expanded = EffectSlotLimits::clamped(20, 10);

        // 20 buffs + 1 stun: canonical (20, 0) evicts oldest buff; expanded (20, 10) keeps all 20.
        let buffs20: Vec<ActiveEffect> = (1..=20u32)
            .map(|i| mk_effect(1000 + i, &format!("b{i}"), EffectKind::Buff, u64::from(i), 1))
            .collect();
        let mut s_canon = buffs20.clone();
        let mut seq_canon = 20u64;
        let rem_canon = apply_to_store_with_limits(
            &mut s_canon,
            &mut seq_canon,
            mk_effect(2001, "stun", EffectKind::Debuff, 0, 1),
            now,
            canonical,
        )
        .expect("stun accepted under (20, 0)");
        assert_eq!(rem_canon.len(), 1);
        assert_eq!(rem_canon[0].key, "b1");
        assert_eq!(s_canon.len(), 20);

        let mut s_exp = buffs20;
        let mut seq_exp = 20u64;
        let rem_exp = apply_to_store_with_limits(
            &mut s_exp,
            &mut seq_exp,
            mk_effect(2001, "d1", EffectKind::Debuff, 0, 1),
            now,
            expanded,
        )
        .expect("stun accepted under (20, 10)");
        assert!(rem_exp.is_empty());
        assert_eq!(s_exp.len(), 21);

        // Fill remaining 9 reserved debuff slots (total 20 buffs + 10 debuffs = 30) with zero evictions.
        for i in 2..=10u32 {
            let rem = apply_to_store_with_limits(
                &mut s_exp,
                &mut seq_exp,
                mk_effect(2000 + i, &format!("d{i}"), EffectKind::Debuff, 0, 1),
                now,
                expanded,
            )
            .expect("reserved debuff slot accepted");
            assert!(rem.is_empty());
        }
        assert_eq!(s_exp.len(), 30);

        // 21st buff with 10 debuffs evicts oldest buff (b1).
        let mut s_buff_over = s_exp.clone();
        let mut seq_buff_over = seq_exp;
        let rem_buff = apply_to_store_with_limits(
            &mut s_buff_over,
            &mut seq_buff_over,
            mk_effect(1021, "b21", EffectKind::Buff, 0, 1),
            now,
            expanded,
        )
        .expect("21st buff accepted");
        assert_eq!(rem_buff.len(), 1);
        assert_eq!(rem_buff[0].key, "b1");
        assert_eq!(s_buff_over.len(), 30);

        // 11th debuff with 20 buffs evicts oldest buff (b1).
        let rem_debuff = apply_to_store_with_limits(
            &mut s_exp,
            &mut seq_exp,
            mk_effect(2011, "d11", EffectKind::Debuff, 0, 1),
            now,
            expanded,
        )
        .expect("11th debuff accepted");
        assert_eq!(rem_debuff.len(), 1);
        assert_eq!(rem_debuff[0].key, "b1");
        assert_eq!(s_exp.len(), 30);

        // 20 debuffs allows buff under (20, 10) (normal and enchanted fast-path) and rejects under (20, 0).
        let debuffs20: Vec<ActiveEffect> = (1..=20u32)
            .map(|i| mk_effect(2000 + i, &format!("d{i}"), EffectKind::Debuff, u64::from(i), 1))
            .collect();
        let mut d20_canon = debuffs20.clone();
        let mut seq_dc = 20u64;
        assert!(apply_to_store_with_limits(
            &mut d20_canon,
            &mut seq_dc,
            mk_effect(1099, "buff_ok", EffectKind::Buff, 0, 1),
            now,
            canonical,
        )
        .is_none());

        let mut d20_exp = debuffs20;
        let mut seq_de = 20u64;
        let rem_allow = apply_to_store_with_limits(
            &mut d20_exp,
            &mut seq_de,
            mk_effect(1099, "buff_ok", EffectKind::Buff, 0, 1),
            now,
            expanded,
        )
        .expect("20 debuffs must allow buff under (20, 10)");
        assert!(rem_allow.is_empty());
        assert_eq!(d20_exp.len(), 21);

        // Enchanted buff refresh fast-path with 25 debuffs (< total_pool 30) succeeds.
        let mut d25_exp: Vec<ActiveEffect> = (1..=25u32)
            .map(|i| mk_effect(2000 + i, &format!("d{i}"), EffectKind::Debuff, u64::from(i), 1))
            .collect();
        let mut seq_d25 = 25u64;
        let rem_ench = apply_to_store_with_limits(
            &mut d25_exp,
            &mut seq_d25,
            mk_effect(1099, "ench_buff", EffectKind::Buff, 0, 101),
            now,
            expanded,
        )
        .expect("25 debuffs must allow enchanted buff under (20, 10)");
        assert!(rem_ench.is_empty());
        assert_eq!(d25_exp.len(), 26);

        // 30 debuffs rejects buff (normal and enchanted) under (20, 10), while 31st debuff evicts oldest.
        let mut d30_exp: Vec<ActiveEffect> = (1..=30u32)
            .map(|i| mk_effect(2000 + i, &format!("d{i}"), EffectKind::Debuff, u64::from(i), 1))
            .collect();
        let mut seq_d30 = 30u64;
        assert!(apply_to_store_with_limits(
            &mut d30_exp,
            &mut seq_d30,
            mk_effect(1099, "blocked", EffectKind::Buff, 0, 1),
            now,
            expanded,
        )
        .is_none());
        assert!(apply_to_store_with_limits(
            &mut d30_exp,
            &mut seq_d30,
            mk_effect(1099, "blocked_ench", EffectKind::Buff, 0, 101),
            now,
            expanded,
        )
        .is_none());
        let rem_d31 = apply_to_store_with_limits(
            &mut d30_exp,
            &mut seq_d30,
            mk_effect(2031, "d31", EffectKind::Debuff, 0, 1),
            now,
            expanded,
        )
        .expect("31st debuff accepted under (20, 10)");
        assert_eq!(rem_d31.len(), 1);
        assert_eq!(rem_d31[0].key, "d1");
        assert_eq!(d30_exp.len(), 30);
    }

    #[test]
    fn block_buff_debuff_control_and_hp_mp_flags_gate_store_and_periodic_ticks() {
        let now = 50_000u64;
        let mk = |id: u32, key: &str, kind: EffectKind, stack_family: Option<&str>, bool_stats: Vec<(&str, bool)>| {
            ActiveEffect {
                key: key.to_string(),
                id,
                level: 1,
                name: key.to_string(),
                kind,
                category: key.to_string(),
                stack_family: stack_family.map(str::to_string),
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: bool_stats.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: 1,
                source_playable: false,
                expires_at_ms: Some(now + 60_000),
                sequence: 1,
            }
        };

        // blockBuff rejects incoming Buff while allowing Debuff.
        let mut s_buff_blk = vec![mk(9001, "b_blk", EffectKind::Buff, None, vec![("blockBuff", true)])];
        let mut seq = 1u64;
        assert!(apply_to_store(&mut s_buff_blk, &mut seq, mk(1068, "might", EffectKind::Buff, None, vec![]), now).is_none());
        assert!(apply_to_store(&mut s_buff_blk, &mut seq, mk(1168, "poison", EffectKind::Debuff, None, vec![]), now).is_some());

        // Passive 4122 (Antharas Body) blocks Debuff while allowing Buff.
        let mut s_debuff_blk = vec![mk(4122, "antaras_body", EffectKind::ItemPassive, None, vec![])];
        assert!(apply_to_store(&mut s_debuff_blk, &mut seq, mk(1168, "poison", EffectKind::Debuff, None, vec![]), now).is_none());
        assert!(apply_to_store(&mut s_debuff_blk, &mut seq, mk(1068, "might", EffectKind::Buff, None, vec![]), now).is_some());

        // Passive 4390 blocks both Buff and Debuff.
        let mut s_all_blk = vec![mk(4390, "abn_imm", EffectKind::ItemPassive, None, vec![])];
        assert!(apply_to_store(&mut s_all_blk, &mut seq, mk(1068, "might", EffectKind::Buff, None, vec![]), now).is_none());
        assert!(apply_to_store(&mut s_all_blk, &mut seq, mk(1168, "poison", EffectKind::Debuff, None, vec![]), now).is_none());

        // 4108 sets block_control; 367 turn_stone sets petrified + all four block flags.
        let fear_imp = compute_impairments(&[mk(4108, "fear", EffectKind::Debuff, None, vec![])], now);
        assert!(fear_imp.block_control && !l2_hot_combat_core::can_move(&fear_imp));
        let stone_imp = compute_impairments(&[mk(367, "petrification", EffectKind::Debuff, Some("turn_stone"), vec![])], now);
        assert!(stone_imp.petrified && stone_imp.block_hp && stone_imp.block_mp && stone_imp.block_buff && stone_imp.block_debuff);

        // Periodic tick gating: non-petrified blockHp blocks HP DoT/HoT while letting MP ticks run; blockMp does the inverse.
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        let db = std::env::temp_dir().join(format!("l2_eff_blk_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&db);
        let (store, _) = WorldStore::open(&db).expect("open db");
        let store_m = Arc::new(Mutex::new(store));
        let mut hot_world = l2_hot_world_core::HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let pid = 55_001u32;
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: pid,
            flags: FLAG_ALIVE,
            hp: 500.0, max_hp: 1000.0, mp: 500.0, max_mp: 1000.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0, x: 0.0, y: 0.0, z: 0.0,
            move_speed: 115.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: super::super::npc_world::NpcWorld::new(1),
            ground_items: super::super::ground_items::GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.effects.push(mk(9010, "hp_block", EffectKind::Buff, None, vec![("blockHp", true)]));
        state.sessions.insert(1, sess);
        state.char_to_conn.insert(i64::from(pid), 1);
        let mut out = Vec::new();
        let events = vec![
            (1, pid, PendingPeriodicTick { kind: PeriodicKind::Dot, amount: 50.0, source_id: 2, source_playable: true, effect_id: 1168, fatal_dot: false }),
            (1, pid, PendingPeriodicTick { kind: PeriodicKind::Hot, amount: 50.0, source_id: 2, source_playable: true, effect_id: 1077, fatal_dot: false }),
            (1, pid, PendingPeriodicTick { kind: PeriodicKind::ManaDot, amount: 40.0, source_id: 2, source_playable: true, effect_id: 1167, fatal_dot: false }),
        ];
        apply_player_periodic_events(&wd, &store_m, &mut state, now, events, &mut out);
        let snap1 = state.hot_world.get_entity(pid).unwrap();
        assert_eq!(snap1.hp, 500.0, "blockHp must block DoT and HoT");
        assert_eq!(snap1.mp, 460.0, "blockHp must still allow ManaDot");

        // Switch to blockMp only: MP ticks blocked, HP HoT allowed.
        state.sessions.get_mut(&1).unwrap().effects = vec![mk(9011, "mp_block", EffectKind::Buff, None, vec![("blockMp", true)])];
        let events2 = vec![
            (1, pid, PendingPeriodicTick { kind: PeriodicKind::Hot, amount: 50.0, source_id: 2, source_playable: true, effect_id: 1077, fatal_dot: false }),
            (1, pid, PendingPeriodicTick { kind: PeriodicKind::ManaHot, amount: 40.0, source_id: 2, source_playable: true, effect_id: 1078, fatal_dot: false }),
            (1, pid, PendingPeriodicTick { kind: PeriodicKind::ManaDot, amount: 40.0, source_id: 2, source_playable: true, effect_id: 1167, fatal_dot: false }),
        ];
        apply_player_periodic_events(&wd, &store_m, &mut state, now, events2, &mut out);
        let snap2 = state.hot_world.get_entity(pid).unwrap();
        assert_eq!(snap2.hp, 550.0, "blockMp must still allow HP HoT");
        assert_eq!(snap2.mp, 460.0, "blockMp must block ManaHot and ManaDot");
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(format!("{}-wal", db.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db.display()));
    }

    #[test]
    fn restore_effects_from_json_preserves_effects_after_block_flags_and_petrification() {
        let now = 100_000u64;
        let saved = vec![
            ActiveEffect {
                key: "petrification".to_string(),
                id: 367,
                level: 1,
                name: "Dance of Medusa".to_string(),
                kind: EffectKind::Debuff,
                category: "paralyze".to_string(),
                stack_family: Some("turn_stone".to_string()),
                stack_order: 30.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: vec![("blockBuff".to_string(), true), ("blockDebuff".to_string(), true)],
                dot: None, hot: None, mana_dot: None, mana_hot: None,
                source_id: 0, source_playable: false, expires_at_ms: Some(now + 30_000), sequence: 1,
            },
            ActiveEffect {
                key: "might".to_string(),
                id: 1068,
                level: 1,
                name: "Might".to_string(),
                kind: EffectKind::Buff,
                category: "buff".to_string(),
                stack_family: Some("pAtk".to_string()),
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: vec![("pAtkMul".to_string(), 1.08)],
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None, hot: None, mana_dot: None, mana_hot: None,
                source_id: 0, source_playable: false, expires_at_ms: Some(now + 60_000), sequence: 2,
            },
            ActiveEffect {
                key: "poison".to_string(),
                id: 1168,
                level: 1,
                name: "Curse Poison".to_string(),
                kind: EffectKind::Debuff,
                category: "poison".to_string(),
                stack_family: None,
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None, hot: None, mana_dot: None, mana_hot: None,
                source_id: 0, source_playable: false, expires_at_ms: Some(now + 30_000), sequence: 3,
            },
        ];
        let json = serialize_effects_json(&saved, now);
        let mut next_seq = 0u64;
        let restored = restore_effects_from_json(&json, now, &mut next_seq);
        let keys: Vec<&str> = restored.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["petrification", "might", "poison"],
            "relog restore must not drop saved buffs/debuffs ordered after petrification/blockBuff"
        );
    }

    #[test]
    fn skill_mastery_double_duration_doubles_non_toggle_effect_only() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        let db = std::env::temp_dir().join(format!("l2_eff_mastery_{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&db);
        let (store, _) = WorldStore::open(&db).expect("open db");
        let store_m = Arc::new(Mutex::new(store));
        let mut hot_world = l2_hot_world_core::HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = super::super::npc_world::NpcWorld::new(1);
        let mob_id = 0x4000_0098u32;
        let tmpl = Arc::clone(wd.npc_templates.values().find(|t| t.is_attackable()).expect("attackable npc"));
        npc_world.npcs.insert(mob_id, super::super::npc_world::NpcInstance {
            id: mob_id, template: tmpl, blueprint: None, head: 0, dead: false,
            state_run: false, state_attack: false, show_summon_animation: false, combat: None,
            spoil: None, sown: None, home_x: 0, home_y: 0, home_z: 0,
        });
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: mob_id, flags: FLAG_ALIVE,
            hp: 1000.0, max_hp: 1000.0, mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0, x: 0.0, y: 0.0, z: 0.0,
            move_speed: 100.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world,
            ground_items: super::super::ground_items::GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut out = Vec::new();
        assert!(apply_skill_effect_to_target_with_mastery(&wd, &store_m, &mut state, 1, mob_id, 1068, 1, false, 1_000, false, &mut out));
        let base_dur = state.npc_world.npc_effects[&mob_id][0].expires_at_ms.unwrap() - 1_000;
        state.npc_world.npc_effects.remove(&mob_id);
        assert!(apply_skill_effect_to_target_with_mastery(&wd, &store_m, &mut state, 1, mob_id, 1068, 1, true, 1_000, false, &mut out));
        let doubled_dur = state.npc_world.npc_effects[&mob_id][0].expires_at_ms.unwrap() - 1_000;
        assert!(base_dur > 0);
        assert_eq!(doubled_dur, base_dur * 2, "double_duration must double timed effect duration");
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(format!("{}-wal", db.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db.display()));
    }

    #[test]
    fn fatal_dot_kills_player_while_normal_dot_clamps_to_1hp_and_regen_respects_block() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let now = 20_000u64;
        let db = std::env::temp_dir().join(format!(
            "l2solo_fatal_dot_{}_{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let (mut raw_store, _) = WorldStore::open(&db).expect("open temp store");
        raw_store.set_world_data(Arc::clone(&wd));
        raw_store.ensure_account("headless_dot", "test").unwrap();
        let ch = raw_store
            .create_character(NewCharacterSpec {
                username: "headless_dot".to_string(),
                name: "HeadlessDotA".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 10.0,
                max_hp: 500.0,
                mp: 100.0,
                max_mp: 200.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let (_, view) = super::super::packets::build_user_info_and_view(&ch, &wd, 0);
        let store_m = Arc::new(Mutex::new(raw_store));
        let mut hot_world =
            l2_hot_world_core::HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let pid = ch.id as u32;
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: pid,
            flags: FLAG_ALIVE,
            hp: 10.0,
            max_hp: 500.0,
            mp: 100.0,
            max_mp: 200.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 5.0,
            mp_regen: 3.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let wall_clock = WallClock::new();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: super::super::npc_world::NpcWorld::new(1),
            ground_items: super::super::ground_items::GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock,
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: now,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.actor = Some(view);
        state.sessions.insert(1, sess);
        state.char_to_conn.insert(i64::from(pid), 1);
        let mut out = Vec::new();

        // Check set_player_regen_gated_at positive and negative controls through step_vitals.
        set_player_regen_gated_at(&mut state, pid, now, 5.0, 3.0, 0.0);
        assert_eq!(state.hot_world.get_regen(pid), Some((5.0, 3.0, 0.0)));
        state.sessions.get_mut(&1).unwrap().effects.push(ActiveEffect {
            key: "blk_hp".to_string(),
            id: 9010,
            level: 1,
            name: "blk_hp".to_string(),
            kind: EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: vec![],
            conditional_stats: vec![],
            bool_stats: vec![("blockHp".to_string(), true)],
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now + 10_000),
            sequence: 1,
        });
        set_player_regen_gated_at(&mut state, pid, now, 5.0, 3.0, 0.0);
        assert_eq!(state.hot_world.get_regen(pid), Some((0.0, 3.0, 0.0)));
        let _ = state.hot_world.step_vitals(1.0, false);
        assert_eq!(state.hot_world.get_entity(pid).unwrap().hp, 10.0, "blockHp must keep HP flat across step_vitals");
        assert!(state.hot_world.get_entity(pid).unwrap().mp > 100.0, "blockHp must still allow MP regen");
        state.sessions.get_mut(&1).unwrap().effects.clear();
        let _ = state.hot_world.set_vitals(pid, 5.0, 500.0, 100.0, 200.0, 0.0, 0.0);

        // Negative control: normal DoT built from real semantic clamps HP at 1 and leaves player alive.
        let sem_1168 = l2_skills_core::skill_rules::resolve_rule(1168, 1, "Curse: Poison", 0.0, 30_000.0, true, 600.0);
        let eff_1168 = build_effect_from_semantic_with_base_level(1168, 1, 1, "Curse: Poison", 30_000, &sem_1168, now).expect("build 1168");
        assert!(!eff_1168.bool_stats.iter().any(|(k, v)| k == "fatalDot" && *v));
        let due_1168 = eff_1168.dot.as_ref().expect("1168 dot").next_at_ms;
        state.sessions.get_mut(&1).unwrap().effects.push(eff_1168);
        let normal_events = collect_player_periodic_events(&mut state, due_1168);
        assert_eq!(normal_events.len(), 1);
        apply_player_periodic_events(&wd, &store_m, &mut state, due_1168, normal_events, &mut out);
        let snap_normal = state.hot_world.get_entity(pid).unwrap();
        assert_eq!(snap_normal.hp, 1.0, "normal t_hp DoT (8 dmg from 5 HP) must clamp at 1 HP");
        assert_ne!(snap_normal.flags & FLAG_ALIVE, 0, "normal t_hp DoT must not kill");
        state.sessions.get_mut(&1).unwrap().effects.clear();
        let _ = state.hot_world.set_vitals(pid, 10.0, 500.0, 100.0, 200.0, 0.0, 0.0);

        // Positive control: Quest Fatal Poison (4082) built via real pipeline kills player at 0 HP
        // and clears pending_resurrect / elemental_seeds.
        let sem_4082 = l2_skills_core::skill_rules::resolve_rule(4082, 1, "Poison of Death", 0.0, 4_200_000.0, true, 600.0);
        assert!(sem_4082.fatal_dot, "skill 4082 must resolve with fatal_dot = true");
        let mut eff_4082 = build_effect_from_semantic_with_base_level(4082, 1, 1, "Poison of Death", 4_200_000, &sem_4082, now).expect("build 4082");
        eff_4082.source_id = 777;
        assert!(eff_4082.bool_stats.iter().any(|(k, v)| k == "fatalDot" && *v));
        let due_4082 = eff_4082.dot.as_ref().expect("4082 dot").next_at_ms;
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.pending_resurrect = Some(l2_c4_rules_core::skills_buffs::PendingResurrectOffer {
                requester_id: 999,
                restore_pct: 70.0,
                expires_at_ms: (due_4082 + 10_000) as i64,
            });
            s.elemental_seeds.push(("fire".to_string(), due_4082 + 10_000));
            s.effects.push(eff_4082.clone());
        }
        let fatal_events = collect_player_periodic_events(&mut state, due_4082);
        assert_eq!(fatal_events.len(), 1);
        assert!(fatal_events[0].2.fatal_dot);
        assert_eq!(fatal_events[0].2.source_id, 777, "fatal DoT tick must preserve non-self source_id");
        apply_player_periodic_events(&wd, &store_m, &mut state, due_4082, fatal_events, &mut out);
        let snap_fatal = state.hot_world.get_entity(pid).unwrap();
        assert_eq!(snap_fatal.hp, 0.0, "fatal t_hp_fatal DoT must drop HP to 0");
        assert_eq!(snap_fatal.flags & FLAG_ALIVE, 0, "fatal t_hp_fatal DoT must kill player");
        assert!(state.sessions[&1].pending_resurrect.is_none(), "fatal DoT death must clear pending_resurrect");
        assert!(state.sessions[&1].elemental_seeds.is_empty(), "fatal DoT death must clear elemental_seeds");

        // Positive control: fatal DoT kills a killable NPC through the real collect/apply pipeline.
        let npc_id = 12345u32;
        // The later Madness roll depends on target level and resistances.
        // Use a known ordinary wolf instead of a random HashMap entry.
        let tmpl = Arc::clone(wd.npc_templates.get(&120).expect("Wolf"));
        assert!(tmpl.is_attackable() && tmpl.is_killable());
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: npc_id,
            flags: FLAG_ALIVE,
            hp: 10.0,
            max_hp: 100.0,
            mp: 0.0,
            max_mp: 0.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 100.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.npc_world.npcs.insert(
            npc_id,
            super::super::npc_world::NpcInstance {
                id: npc_id,
                template: Arc::clone(&tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        state.npc_world.npc_effects.insert(npc_id, vec![eff_4082]);
        let npc_events = collect_npc_periodic_events(&mut state, due_4082);
        assert_eq!(npc_events.len(), 1);
        apply_npc_periodic_events(&wd, &store_m, &mut state, due_4082, npc_events, &mut out);
        assert!(state.npc_world.npcs[&npc_id].dead, "fatal DoT must kill killable NPC");

        // Positive, negative, and boundary controls for p_abnormal_rate_limit
        // (10% cap) using deterministic RNG sequences with vuln multipliers = 1.0.
        let abn_npc_id = 12346u32;
        let mut abn_tmpl = (*tmpl).clone();
        abn_tmpl.m_def = 10.0;
        abn_tmpl.passive_abnormal_mods = l2_hot_combat_core::AbnormalResistMods::default();
        let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: abn_npc_id,
            flags: FLAG_ALIVE,
            hp: 100.0, max_hp: 100.0, mp: 0.0, max_mp: 0.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: 0.0, y: 0.0, z: 0.0, move_speed: 100.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        state.npc_world.npcs.insert(
            abn_npc_id,
            super::super::npc_world::NpcInstance {
                id: abn_npc_id,
                template: Arc::new(abn_tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().combat.m_atk = 50_000.0;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 80;
        let conf_sem = resolve_rule(1105, 1, "Madness", 0.0, 0.0, true, 600.0);
        // Find a roll near ~0.50 (lands without cap, blocked with 10% cap) and
        // a roll < 0.10 (still lands even with 10% cap active).
        let mut mid_seed = 1u64;
        for s in 1..500u64 {
            let mut probe = l2_hot_combat_core::CombatRng::new(s);
            let r = probe.next_f64();
            if r > 0.35 && r < 0.65 {
                mid_seed = s;
                break;
            }
        }
        let mut low_seed = 1u64;
        for s in 1..500u64 {
            let mut probe = l2_hot_combat_core::CombatRng::new(s);
            if probe.next_f64() < 0.08 {
                low_seed = s;
                break;
            }
        }
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(mid_seed);
        assert!(
            roll_effect_land(&wd, &mut state, pid, abn_npc_id, 1105, 1, true, &conf_sem, Some(80), true, now, &mut out),
            "without abnormal_rate_limit, mid roll must land"
        );
        if let Some(npc) = state.npc_world.npcs.get_mut(&abn_npc_id) {
            Arc::make_mut(&mut npc.template).passive_abnormal_mods.abnormal_rate_limit = true;
        }
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(mid_seed);
        assert!(
            !roll_effect_land(&wd, &mut state, pid, abn_npc_id, 1105, 1, true, &conf_sem, Some(80), true, now, &mut out),
            "with abnormal_rate_limit=true, mid roll must be blocked by 10% cap"
        );
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        assert!(
            roll_effect_land(&wd, &mut state, pid, abn_npc_id, 1105, 1, true, &conf_sem, Some(80), true, now, &mut out),
            "with abnormal_rate_limit=true, roll < 0.10 must still land"
        );
        // p_resist_abnormal_by_category: debuffVuln=0.0 blocks debuff landing.
        if let Some(npc) = state.npc_world.npcs.get_mut(&abn_npc_id) {
            let p = &mut Arc::make_mut(&mut npc.template).passive_abnormal_mods;
            p.abnormal_rate_limit = false;
            p.debuff_vuln_mul = 0.0;
        }
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(low_seed);
        let stun_sem = resolve_rule(100, 1, "Stun Attack", 0.0, 0.0, false, 40.0);
        assert!(
            !roll_effect_land(&wd, &mut state, pid, abn_npc_id, 100, 1, false, &stun_sem, Some(80), true, now, &mut out),
            "debuffVuln=0.0 passive must block debuff landing even on low roll"
        );

        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(format!("{}-wal", db.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db.display()));
    }

    #[cfg(feature = "bots")]
    #[test]
    fn emit_caster_effect_resisted_resolves_bot_display_name() {
        let wd = LoadedWorldData::minimal_builtin();
        let now = 10_000u64;
        let caster_id = 2_000_001u32;
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: super::super::npc_world::NpcWorld::new(1),
            ground_items: super::super::ground_items::GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock: WallClock::new(),
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: now,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        state.sessions.insert(1, sess);
        state.char_to_conn.insert(i64::from(caster_id), 1);
        let bot_id = 3_000_001i64;
        super::super::bots::bot_visibility::insert_test_bot_with_cp(
            &mut state, &wd, bot_id, 0, 0, 0, 0.0, 0.0, 0, 0,
        );
        let expected_name = super::super::bots::bot_display_name(&state, bot_id as u32)
            .expect("bot_display_name must resolve live bot");
        assert!(!expected_name.is_empty());

        let mut out = Vec::new();
        emit_caster_effect_resisted(&mut state, caster_id, bot_id as u32, 129, 1, &mut out);
        let body = out
            .iter()
            .find_map(|cmd| match cmd {
                OutboundCmd::Send(1, frame) => l2_c4_protocol::unframe_body(frame).ok(),
                _ => None,
            })
            .expect("expected SystemMessage 139");
        let mut r = l2_c4_protocol::PacketReader::new(&body);
        assert_eq!(r.opcode(), Some(0x64));
        assert_eq!(r.read_d().unwrap(), SYSMSG_RESISTED_SKILL);
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_s().unwrap(), expected_name);
        assert_eq!(r.read_d().unwrap(), 4);
        assert_eq!(r.read_d().unwrap(), 129);
        assert_eq!(r.read_d().unwrap(), 1);
    }

    #[test]
    fn player_dot_drains_cp_before_hp_and_preserves_fatal_dot() {
        struct CleanupDb(std::path::PathBuf);
        impl Drop for CleanupDb {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
                let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
                let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
            }
        }
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        let db = std::env::temp_dir().join(format!(
            "l2_eff_dot_cp_{}_{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _cleanup = CleanupDb(db.clone());
        let _ = std::fs::remove_file(&db);
        let (store, _) = WorldStore::open(&db).expect("open db");
        let store_m = Arc::new(Mutex::new(store));
        let mut hot_world = l2_hot_world_core::HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let pid = 55_002u32;
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: pid,
            flags: FLAG_ALIVE,
            hp: 500.0,
            max_hp: 1000.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 100.0,
            max_cp: 200.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let mut npc_world = super::super::npc_world::NpcWorld::new(1);
        let mob_id = npc_world.allocate_id();
        let mob_tmpl = Arc::clone(
            wd.npc_templates
                .values()
                .find(|t| t.is_attackable() && t.kind != "Summon" && t.kind != "Pet")
                .expect("monster template"),
        );
        npc_world.npcs.insert(
            mob_id,
            super::super::npc_world::NpcInstance {
                id: mob_id,
                template: mob_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let wall_clock = WallClock::new();
        let now = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world,
            ground_items: GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock,
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: now,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        state.sessions.insert(1, sess);
        state.char_to_conn.insert(i64::from(pid), 1);

        let mut out = Vec::new();
        // 1. Playable attacker fully absorbed by CP: CP 100 -> 60, HP stays 500.
        apply_player_periodic_events(
            &wd,
            &store_m,
            &mut state,
            now,
            vec![(
                1,
                pid,
                PendingPeriodicTick {
                    kind: PeriodicKind::Dot,
                    amount: 40.0,
                    source_id: 2,
                    source_playable: true,
                    effect_id: 1168,
                    fatal_dot: false,
                },
            )],
            &mut out,
        );
        let s1 = state.hot_world.get_entity(pid).unwrap();
        assert!((s1.cp - 60.0).abs() < 1e-4 && (s1.hp - 500.0).abs() < 1e-4);

        // 2. Partial CP overflow: CP 60 - 75 -> CP 0, HP 500 - 15 = 485.
        apply_player_periodic_events(
            &wd,
            &store_m,
            &mut state,
            now + 1000,
            vec![(
                1,
                pid,
                PendingPeriodicTick {
                    kind: PeriodicKind::Dot,
                    amount: 75.0,
                    source_id: 2,
                    source_playable: true,
                    effect_id: 1168,
                    fatal_dot: false,
                },
            )],
            &mut out,
        );
        let s2 = state.hot_world.get_entity(pid).unwrap();
        assert!((s2.cp - 0.0).abs() < 1e-4 && (s2.hp - 485.0).abs() < 1e-4);

        // 3. Non-fatal floor at 1 HP when CP is 0.
        apply_player_periodic_events(
            &wd,
            &store_m,
            &mut state,
            now + 2000,
            vec![(
                1,
                pid,
                PendingPeriodicTick {
                    kind: PeriodicKind::Dot,
                    amount: 999.0,
                    source_id: 2,
                    source_playable: true,
                    effect_id: 1168,
                    fatal_dot: false,
                },
            )],
            &mut out,
        );
        let s3 = state.hot_world.get_entity(pid).unwrap();
        assert!((s3.cp - 0.0).abs() < 1e-4 && (s3.hp - 1.0).abs() < 1e-4);

        // 4. Negative controls: live monster/NPC, despawned monster, and self DoTs bypass CP directly to HP.
        let _ = state.hot_world.set_vitals(pid, 500.0, 1000.0, 200.0, 200.0, 100.0, 200.0);
        apply_player_periodic_events(
            &wd,
            &store_m,
            &mut state,
            now + 2500,
            vec![(
                1,
                pid,
                PendingPeriodicTick {
                    kind: PeriodicKind::Dot,
                    amount: 40.0,
                    source_id: mob_id,
                    source_playable: false,
                    effect_id: 1168,
                    fatal_dot: false,
                },
            )],
            &mut out,
        );
        let s_mob = state.hot_world.get_entity(pid).unwrap();
        assert!((s_mob.cp - 100.0).abs() < 1e-4 && (s_mob.hp - 460.0).abs() < 1e-4);

        // Despawn the monster mid-DoT: CP must still NOT absorb remaining ticks.
        state.npc_world.npcs.remove(&mob_id);
        apply_player_periodic_events(
            &wd,
            &store_m,
            &mut state,
            now + 2600,
            vec![(
                1,
                pid,
                PendingPeriodicTick {
                    kind: PeriodicKind::Dot,
                    amount: 20.0,
                    source_id: mob_id,
                    source_playable: false,
                    effect_id: 1168,
                    fatal_dot: false,
                },
            )],
            &mut out,
        );
        let s_mob_gone = state.hot_world.get_entity(pid).unwrap();
        assert!(
            (s_mob_gone.cp - 100.0).abs() < 1e-4 && (s_mob_gone.hp - 440.0).abs() < 1e-4,
            "despawned monster DoT must still bypass CP, got cp={} hp={}",
            s_mob_gone.cp,
            s_mob_gone.hp
        );

        apply_player_periodic_events(
            &wd,
            &store_m,
            &mut state,
            now + 2750,
            vec![(
                1,
                pid,
                PendingPeriodicTick {
                    kind: PeriodicKind::Dot,
                    amount: 35.0,
                    source_id: pid,
                    source_playable: false,
                    effect_id: 1168,
                    fatal_dot: false,
                },
            )],
            &mut out,
        );
        let s_self = state.hot_world.get_entity(pid).unwrap();
        assert!((s_self.cp - 100.0).abs() < 1e-4 && (s_self.hp - 405.0).abs() < 1e-4);

        // 5. Positive control: fatal DoT bypasses CP and kills directly (HP -> 0).
        let _ = state.hot_world.set_vitals(pid, 20.0, 1000.0, 200.0, 200.0, 100.0, 200.0);
        apply_player_periodic_events(
            &wd,
            &store_m,
            &mut state,
            now + 3000,
            vec![(
                1,
                pid,
                PendingPeriodicTick {
                    kind: PeriodicKind::Dot,
                    amount: 50.0,
                    source_id: pid,
                    source_playable: false,
                    effect_id: 4082,
                    fatal_dot: true,
                },
            )],
            &mut out,
        );
        let s4 = state.hot_world.get_entity(pid).unwrap();
        assert!((s4.hp - 0.0).abs() < 1e-4 && (s4.flags & FLAG_ALIVE) == 0);
    }

    #[test]
    fn dot_source_playable_handles_summons_despawn_own_summon_and_json_restore() {
        struct CleanupDb(std::path::PathBuf);
        impl Drop for CleanupDb {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
                let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
                let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
            }
        }
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let db = std::env::temp_dir().join(format!(
            "l2_eff_src_play_{}_{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _cleanup = CleanupDb(db.clone());
        let (mut raw_store, _) = WorldStore::open(&db).expect("open db");
        raw_store.set_world_data(Arc::clone(&wd));
        raw_store.ensure_account("headless_src_play", "test").unwrap();
        let ch = raw_store
            .create_character(NewCharacterSpec {
                username: "headless_src_play".to_string(),
                name: "HeadlessSrcA".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 500.0,
                max_hp: 1000.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 200.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let (_, view) = super::super::packets::build_user_info_and_view(&ch, &wd, 0);
        let store_m = Arc::new(Mutex::new(raw_store));
        let mut hot_world = l2_hot_world_core::HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let pid = ch.id as u32;
        let other_pid = pid.wrapping_add(1);
        let _ = hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
            entity_id: pid,
            flags: FLAG_ALIVE,
            hp: 500.0,
            max_hp: 1000.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 100.0,
            max_cp: 200.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let mut npc_world = super::super::npc_world::NpcWorld::new(1);
        let enemy_summon_id = npc_world.allocate_id();
        let own_summon_id = npc_world.allocate_id();
        let mob_id = npc_world.allocate_id();
        let mob_tmpl = Arc::clone(
            wd.npc_templates
                .values()
                .find(|t| t.is_attackable() && t.kind != "Summon" && t.kind != "Pet")
                .expect("monster template"),
        );
        npc_world.npcs.insert(
            mob_id,
            super::super::npc_world::NpcInstance {
                id: mob_id,
                template: mob_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let mk_summon = |owner_char_id: i64| {
            super::super::summon::SummonState::new_servitor(
                owner_char_id,
                1128,
                super::super::summon::SummonControlMode::Follow,
                true,
                60_000,
                60_000,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            )
        };
        npc_world.summons.insert(enemy_summon_id, mk_summon(i64::from(other_pid)));
        npc_world.summons.insert(own_summon_id, mk_summon(i64::from(pid)));
        let wall_clock = WallClock::new();
        let now = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: std::collections::HashMap::new(),
            char_to_conn: std::collections::HashMap::new(),
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world,
            ground_items: GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now),
            wall_clock,
            tick_count: 0,
            last_committed_pos: std::collections::HashMap::new(),
            last_checkpoint_ms: now,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: std::collections::HashSet::new(),
            aoi_desired_npcs: std::collections::HashSet::new(),
            aoi_desired_ground_items: std::collections::HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.actor = Some(view);
        state.sessions.insert(1, sess);
        state.char_to_conn.insert(i64::from(pid), 1);

        let poison_def = wd.skill_def(1168).expect("1168 poison");
        let poison_lv = poison_def.resolve_level_def(1).expect("1168 lv1");
        let poison_sem = resolve_rule(
            1168,
            poison_lv.level,
            &poison_def.name,
            poison_lv.power,
            f64::from(poison_def.buff),
            poison_def.spell,
            f64::from(poison_def.distance),
        );
        let mut out = Vec::new();

        // 1. Positive control: another player's summon in npc_world.summons captures source_playable = true.
        assert!(is_playable_effect_source(&state, enemy_summon_id, pid));
        assert!(!is_playable_effect_source(&state, own_summon_id, pid));
        assert!(!is_playable_effect_source(&state, mob_id, pid));
        assert!(!is_playable_effect_source(&state, 0, pid));
        assert!(!is_playable_effect_source(&state, pid, pid));

        assert!(apply_landed_semantic_effect_to_target(
            &wd,
            &store_m,
            &mut state,
            enemy_summon_id,
            pid,
            1168,
            1,
            &poison_def.name,
            f64::from(poison_def.buff),
            &poison_sem,
            false,
            now,
            false,
            &mut out,
        ));
        let eff = state.sessions.get(&1).unwrap().effects[0].clone();
        assert!(eff.source_playable, "enemy summon DoT must capture source_playable=true");

        // JSON persistence preserves sourcePlayable=true; legacy JSON without the field defaults to false.
        let json = serialize_effects_json(std::slice::from_ref(&eff), now);
        assert!(json.contains("\"sourcePlayable\":true"), "expected sourcePlayable in {json}");
        let mut seq = 10u64;
        let restored = restore_effects_from_json(&json, now, &mut seq);
        assert_eq!(restored.len(), 1);
        assert!(restored[0].source_playable);
        let legacy_json = json.replace(",\"sourcePlayable\":true", "");
        let legacy_restored = restore_effects_from_json(&legacy_json, now, &mut seq);
        assert_eq!(legacy_restored.len(), 1);
        assert!(!legacy_restored[0].source_playable);

        // 2. Despawn the enemy summon mid-DoT (ID is in NPC object ID range):
        // subsequent ticks must STILL drain CP before HP because source_playable was captured.
        state.npc_world.summons.remove(&enemy_summon_id);
        let s_before = state.hot_world.get_entity(pid).unwrap();
        let next_tick_at = eff.dot.as_ref().expect("poison dot").next_at_ms;
        let events = collect_player_periodic_events(&mut state, next_tick_at);
        assert_eq!(events.len(), 1);
        assert!(events[0].2.source_playable);
        apply_player_periodic_events(&wd, &store_m, &mut state, next_tick_at, events, &mut out);
        let s_after = state.hot_world.get_entity(pid).unwrap();
        assert!(
            s_after.cp < s_before.cp && (s_after.hp - s_before.hp).abs() < 1e-4,
            "despawned enemy summon DoT must drain CP first: before=({},{}) after=({},{})",
            s_before.cp,
            s_before.hp,
            s_after.cp,
            s_after.hp
        );

        // 3. Negative control: own-summon DoT (owner_char_id == pid) bypasses CP directly to HP.
        state.sessions.get_mut(&1).unwrap().effects.clear();
        let _ = state.hot_world.set_vitals(pid, 500.0, 1000.0, 200.0, 200.0, 100.0, 200.0);
        assert!(apply_landed_semantic_effect_to_target(
            &wd,
            &store_m,
            &mut state,
            own_summon_id,
            pid,
            1168,
            1,
            &poison_def.name,
            f64::from(poison_def.buff),
            &poison_sem,
            false,
            now + 10_000,
            false,
            &mut out,
        ));
        let own_eff = state.sessions.get(&1).unwrap().effects[0].clone();
        assert!(!own_eff.source_playable, "own-summon DoT must capture source_playable=false");
        let own_tick_at = own_eff.dot.as_ref().expect("own poison dot").next_at_ms;
        let own_events = collect_player_periodic_events(&mut state, own_tick_at);
        assert_eq!(own_events.len(), 1);
        assert!(!own_events[0].2.source_playable);
        apply_player_periodic_events(&wd, &store_m, &mut state, own_tick_at, own_events, &mut out);
        let s_own = state.hot_world.get_entity(pid).unwrap();
        assert!(
            (s_own.cp - 100.0).abs() < 1e-4 && s_own.hp < 500.0,
            "own-summon DoT must bypass CP: cp={} hp={}",
            s_own.cp,
            s_own.hp
        );

        // 4. Negative control: monster DoT (even after despawn) captures source_playable=false and bypasses CP.
        state.sessions.get_mut(&1).unwrap().effects.clear();
        let _ = state.hot_world.set_vitals(pid, 500.0, 1000.0, 200.0, 200.0, 100.0, 200.0);
        assert!(apply_landed_semantic_effect_to_target(
            &wd,
            &store_m,
            &mut state,
            mob_id,
            pid,
            1168,
            1,
            &poison_def.name,
            f64::from(poison_def.buff),
            &poison_sem,
            false,
            now + 20_000,
            false,
            &mut out,
        ));
        let mob_eff = state.sessions.get(&1).unwrap().effects[0].clone();
        assert!(!mob_eff.source_playable, "monster DoT must capture source_playable=false");
        state.npc_world.npcs.remove(&mob_id);
        let mob_tick_at = mob_eff.dot.as_ref().expect("mob poison dot").next_at_ms;
        let mob_events = collect_player_periodic_events(&mut state, mob_tick_at);
        assert_eq!(mob_events.len(), 1);
        assert!(!mob_events[0].2.source_playable);
        apply_player_periodic_events(&wd, &store_m, &mut state, mob_tick_at, mob_events, &mut out);
        let s_mob = state.hot_world.get_entity(pid).unwrap();
        assert!(
            (s_mob.cp - 100.0).abs() < 1e-4 && s_mob.hp < 500.0,
            "despawned monster DoT must bypass CP: cp={} hp={}",
            s_mob.cp,
            s_mob.hp
        );
    }
}
