#![forbid(unsafe_code)]
//! Pure-safe, zero-external-dependency Chronicle 4 hot-world combat formulas.
//!
//! Mirrors `src/GameServer/Formulas.js`, `src/GameServer/Combat/HitRules.js`,
//! `src/GameServer/Actor/AttackRange.js`, `src/GameServer/Actor/Attack.js`,
//! `src/GameServer/Actor/Generics/CalculateStats.js`, and `src/GameServer/Automation.js`.
//! Reuses `l2-c4-rules-core` (`base_stat_mod`, stat clamps) and `l2-combat-verified`
//! (`clamp_hit_chance_permille`, `melee_reflection_split`) without duplication.

use l2_c4_rules_core::{
    base_stat_mod, clamp_cast_spd, clamp_patk_spd, clamp_run_spd, magic_resist_outcome,
    MAGIC_OUTCOME_HALF, MAGIC_OUTCOME_RESISTED, MAX_CRIT_RATE, MAX_MAGIC_CRIT_PERMILLE,
    MAX_RUN_SPD, STAT_DEX, STAT_MEN, STAT_STR, STAT_WIT,
};
use l2_combat_verified::clamp_hit_chance_permille;

pub mod effects;
pub mod shots;
pub mod damage_modifiers;
pub use effects::{
    abnormal_mask_for_key, apply_abnormal_rate_limit, apply_area_damage_mod, apply_base_stat_mod,
    can_apply_effect, AbnormalResistMods, ATTACK_ATTR_DARK, ATTACK_ATTR_EARTH, ATTACK_ATTR_FIRE,
    ATTACK_ATTR_HOLY, ATTACK_ATTR_NONE, ATTACK_ATTR_WATER, ATTACK_ATTR_WIND,
    MAX_ABNORMAL_RATE_LIMITED_PCT,
    can_attack, can_cast, can_change_hp, can_change_mp, can_fear_flee, can_move,
    can_preserve_abnormal, control_suspend_transition, ControlSuspendOutcome,
    CUBIC_HEAL_SKILL_ID, CubicActionSpec, MAX_CUBIC_SLOTS, can_take_damage,
    can_use_basic_action, check_effect_displacement, cubic_action_spec, cubic_slots,
    cubic_slots_capped, cubic_target_hp_eligible, fear_flee_destination, included_in_buff_count,
    incoming_blocked_by_debuff_cap, incoming_blocked_by_debuff_cap_with_limits,
    life_cubic_heal_chance_pct, life_cubic_pair_heal_chance_pct,
    skill_mastery_chance_pct, skill_mastery_duration_ms,
    HP_REGEN_UP_SKILL_IDS, STACK_FAMILY_ORDER_STATS,
    is_effect_active,
    limit_packet_effects, npc_effect_adjusted, ordered_effect_indices, resolve_effect_stack_order,
    select_slot_evictions, select_slot_evictions_with_limits, should_persist_effect_all,
    skill_reflect_allowed,
    residence_regen_rate,
    EffectImpairments, EffectKind, EffectSlotLimits,
    EffectStackMeta, EffectStatModifiers, ABNORMAL_MASK_BLEED, ABNORMAL_MASK_PARALYZE,
    ABNORMAL_MASK_PETRIFICATION, ABNORMAL_MASK_POISON, ABNORMAL_MASK_ROOT, ABNORMAL_MASK_SILENCE,
    ABNORMAL_MASK_SLEEP, ABNORMAL_MASK_STUN, BUFF_LIMIT, DEBUFF_RESERVED_SLOTS, PARTY_PACKET_LIMIT,
    PERSISTED_EFFECT_FIELDS, SELF_PACKET_LIMIT,
};
pub use damage_modifiers::{
    element_vuln_stat, is_playable_entity_id, is_undead_trait, pvp_multiplier, race_stat,
    target_modifier, target_modifier_from_parts, weapon_vuln_stat, DamageModifierStats,
    DamageTrait, PvpDamageKind, TargetModifierHit, ATTACKER_BONUS_STAT_KEYS,
    DAMAGE_VULN_STAT_KEYS, ELEMENTAL_DAMAGE_TRAITS, PHYSICAL_RACE_STATS, PLAYABLE_ENTITY_ID_MIN,
    PVP_DAMAGE_STAT_KEYS, TRAIT_RESIST_STAT_KEYS,
};

pub const BOW_ATTACK_RANGE: f64 = 500.0;
pub const MELEE_ATTACK_RANGE: f64 = 40.0;
pub const POLEARM_ATTACK_RANGE: f64 = 66.0;
/// Canonical C4 NPC interaction distance (`Npc.INTERACTION_DISTANCE = 150`),
/// required to talk across town shop/warehouse/blacksmith counters.
pub const TALK_RANGE: f64 = 150.0;

pub const SHIELD_DEFENSE_FAILED: u8 = 0;
pub const SHIELD_DEFENSE_SUCCEED: u8 = 1;
pub const SHIELD_DEFENSE_PERFECT_BLOCK: u8 = 2;
pub const DEFAULT_SHIELD_RATE: f64 = 20.0;
pub const DEFAULT_SHIELD_DEFENCE_ANGLE: f64 = 120.0;
pub const DEFAULT_PERFECT_SHIELD_BLOCK_RATE: f64 = 5.0;

pub const HITFLAG_USESS: u8 = 0x10;
pub const HITFLAG_CRIT: u8 = 0x20;
pub const HITFLAG_SHLD: u8 = 0x40;
pub const HITFLAG_MISS: u8 = 0x80;

/// Blow land-condition bits carried in `SkillSemantic.requires.condition`
/// (`HitRules.COND_BEHIND` / `COND_CRIT`).
pub const BLOW_COND_BEHIND: u32 = 0x0008;
pub const BLOW_COND_CRIT: u32 = 0x0010;

/// Stormbringer weapon (`C4WeaponSA.criticalAnger`): an equipped 4681 adds
/// this flat critical-damage bonus on a normal melee critical while HP > 12.
pub const CRITICAL_ANGER_WEAPON_SELF_ID: u32 = 4681;
pub const CRITICAL_ANGER_ADD: f64 = 248.0;
pub const CRITICAL_ANGER_MIN_HP: f64 = 12.0;
/// Weapon selfId for Branch of The Mother Tree - Magic Damage (`sa.weapon_procs`).
pub const SA_5606_WEAPON_ID: u32 = 5606;
/// Active magic proc chance (%) for weapon 5606 (`skills.rs`, `sa.weapon_procs`).
pub const SA_5606_PROC_CHANCE_PCT: f64 = 30.0;
/// Active magic proc power for weapon 5606 (`skills.rs`, `sa.weapon_procs`).
pub const SA_5606_POWER: f64 = 8.0;
/// Canonical C4 duration (ms) for Magic Paralyze SA procs 3075/3079.
pub const SA_MAGIC_PARALYZE_DURATION_MS: f64 = 120_000.0;
/// Canonical C4 base land rate (`activate_rate`) for Magic Paralyze SA procs 3075/3079.
pub const SA_MAGIC_PARALYZE_BASE_LAND_RATE: f64 = 20.0;
/// Canonical C4 level-difference bonus rate (`lv_bonus_rate`) for Magic Paralyze SA procs 3075/3079.
pub const SA_MAGIC_PARALYZE_LV_BONUS_RATE: f64 = 1.0;

/// Weapon category parsed from C4 item template `kind` strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WeaponKind {
    #[default]
    Unarmed,
    Sword,
    BigSword,
    Blunt,
    BigBlunt,
    Knife,
    Bow,
    Pole,
    Dual,
    DualFist,
    Fist,
    Etc,
    Other,
}

impl WeaponKind {
    /// Parses a C4 item `template.kind` value (e.g. `"Weapon.Sword"`).
    pub fn from_kind_str(kind: &str) -> Self {
        match kind {
            "" => Self::Unarmed,
            "Weapon.Sword" => Self::Sword,
            "Weapon.BigSword" => Self::BigSword,
            "Weapon.Blunt" => Self::Blunt,
            "Weapon.BigBlunt" => Self::BigBlunt,
            "Weapon.Knife" => Self::Knife,
            "Weapon.Bow" => Self::Bow,
            "Weapon.Pole" => Self::Pole,
            "Weapon.Dual" => Self::Dual,
            "Weapon.DualFist" => Self::DualFist,
            "Weapon.Fist" => Self::Fist,
            "Weapon.Etc" => Self::Etc,
            _ if kind.starts_with("Weapon.") => Self::Other,
            _ => Self::Unarmed,
        }
    }

    #[inline]
    pub fn is_armed(self) -> bool {
        !matches!(self, Self::Unarmed)
    }

    #[inline]
    pub fn is_bow(self) -> bool {
        matches!(self, Self::Bow)
    }

    #[inline]
    pub fn is_polearm(self) -> bool {
        matches!(self, Self::Pole)
    }

    #[inline]
    pub fn is_dual_hit(self) -> bool {
        matches!(self, Self::Dual | Self::DualFist)
    }
}

/// Normal attack range for a weapon kind (`AttackRange.kindRange`).
#[inline]
pub fn weapon_kind_range(kind: WeaponKind, bow_range_add: f64) -> f64 {
    match kind {
        WeaponKind::Bow => BOW_ATTACK_RANGE + finite_or_zero(bow_range_add),
        WeaponKind::Pole => POLEARM_ATTACK_RANGE,
        WeaponKind::Unarmed => 0.0,
        _ => MELEE_ATTACK_RANGE,
    }
}

/// Resolves normal attack range from weapon `attack_range`, `kind`, and bow range bonus
/// (`AttackRange.fetchNormalAttackRange`).
#[inline]
pub fn normal_attack_range(explicit_weapon_range: f64, kind: WeaponKind, bow_range_add: f64) -> f64 {
    let base = if explicit_weapon_range.is_finite() && explicit_weapon_range > 0.0 {
        explicit_weapon_range
    } else {
        weapon_kind_range(kind, 0.0)
    };
    if kind == WeaponKind::Bow {
        (base + finite_or_zero(bow_range_add)).max(0.0)
    } else {
        base
    }
}

/// 2D Euclidean distance between `(x1, y1)` and `(x2, y2)` (`AttackRange.distance2d`).
#[inline]
pub fn distance_2d(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    (dx * dx + dy * dy).sqrt()
}

/// Effective collision-aware attack range (`AttackRange.effectiveRange`).
#[inline]
pub fn effective_range(src_radius: f64, dst_radius: f64, attack_range: f64) -> f64 {
    finite_or_zero(attack_range).max(0.0)
        + finite_or_zero(src_radius).max(0.0)
        + finite_or_zero(dst_radius).max(0.0)
}

/// Returns `true` when 2D distance is within `effective_range` (`AttackRange.isWithinRange`).
#[inline]
pub fn is_within_range(
    x1: f64,
    y1: f64,
    r1: f64,
    x2: f64,
    y2: f64,
    r2: f64,
    attack_range: f64,
) -> bool {
    distance_2d(x1, y1, x2, y2) <= effective_range(r1, r2, attack_range)
}

/// Approach stop radius inset inside legal hit range (`Automation.js:401-402`).
#[inline]
pub fn movement_stop_radius(action_range: f64) -> f64 {
    let r = finite_or_zero(action_range).max(0.0);
    (r - (r / 4.0).clamp(1.0, 10.0)).max(0.0)
}

/// Computes approach destination coordinates stopping `stop_radius` short of `(dst_x, dst_y, dst_z)`
/// (`Automation.actionStopCoords`).
pub fn action_stop_coords(
    src_x: f64,
    src_y: f64,
    src_z: f64,
    dst_x: f64,
    dst_y: f64,
    dst_z: f64,
    stop_radius: f64,
    horizontal: bool,
) -> (i32, i32, i32) {
    let eff_dst_z = if horizontal { src_z } else { dst_z };
    let stop_r = finite_or_zero(stop_radius).max(0.0);
    if stop_r <= 0.0 {
        return (
            js_round_i32(dst_x),
            js_round_i32(dst_y),
            js_round_i32(eff_dst_z),
        );
    }
    let dx = dst_x - src_x;
    let dy = dst_y - src_y;
    let dz = eff_dst_z - src_z;
    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
    if dist <= stop_r || dist == 0.0 {
        return (js_round_i32(src_x), js_round_i32(src_y), js_round_i32(src_z));
    }
    let ratio = (dist - stop_r) / dist;
    (
        js_round_i32(src_x + dx * ratio),
        js_round_i32(src_y + dy * ratio),
        js_round_i32(src_z + dz * ratio),
    )
}

/// Returns `true` when `attacker` lies within `degrees` cone in front of `target`
/// (`Attack.isFacing`), delegating angular cone membership to [`attack_angle_facing`].
pub fn is_facing(
    target_x: f64,
    target_y: f64,
    target_head: i32,
    attacker_x: f64,
    attacker_y: f64,
    degrees: f64,
) -> bool {
    if degrees >= 360.0 {
        return true;
    }
    let dx = attacker_x - target_x;
    let dy = attacker_y - target_y;
    if dx == 0.0 && dy == 0.0 {
        return true;
    }
    let heading = f64::from(target_head);
    let facing_deg = (heading / 65535.0) * 360.0;
    let target_deg = dy.atan2(dx).to_degrees();
    attack_angle_facing(degrees, facing_deg - target_deg)
}

/// Canonical C4 blow land-chance cap (`80%`) for general (non-Backstab) blows.
pub const BLOW_MAX_LAND_CHANCE_PCT: f64 = 80.0;
/// Canonical C4 Backstab rear land-chance cap (`100%`).
pub const BLOW_BACKSTAB_REAR_CAP_PCT: f64 = 100.0;
/// Canonical C4 Backstab front/side land-chance cap (`3%`).
pub const BLOW_BACKSTAB_FRONT_SIDE_CAP_PCT: f64 = 3.0;
/// Canonical C4 shield block rate multiplier against dagger blow skills (`3x`).
pub const BLOW_SHIELD_RATE_MULT: f64 = 3.0;

/// Returns `true` when `attacker` is behind `target` (`90°` rear sector: `±45°` around `180°`).
#[inline]
pub fn is_behind_target(
    attacker_x: f64,
    attacker_y: f64,
    target_x: f64,
    target_y: f64,
    target_head: i32,
) -> bool {
    !is_facing(target_x, target_y, target_head, attacker_x, attacker_y, 270.0)
}

/// Positional and day/night context for hit chance (`Attack.positionContext`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PositionContext {
    pub behind: bool,
    pub front: bool,
    pub night: bool,
}

/// Computes `PositionContext` from attacker and target positions/heading
/// using C4 90-degree sectors (front `±45°`, behind `±45°` around `180°`, two `90°` sides).
#[inline]
pub fn position_context(
    attacker_x: f64,
    attacker_y: f64,
    target_x: f64,
    target_y: f64,
    target_head: i32,
    night: bool,
) -> PositionContext {
    let behind = is_behind_target(attacker_x, attacker_y, target_x, target_y, target_head);
    let front = is_facing(target_x, target_y, target_head, attacker_x, attacker_y, 90.0);
    PositionContext {
        behind,
        front,
        night,
    }
}

/// Canonical JS-compatible `Math.round` for finite IEEE-754 doubles.
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4503599627370496.0 {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

#[inline]
fn js_round_i32(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    js_round(x).clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

#[inline]
fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

#[inline]
pub fn calc_level_mod(level: f64) -> f64 {
    (level + 89.0) / 100.0
}

#[inline]
pub fn calc_p_atk(level: f64, str_stat: i32, weapon_p_atk: f64) -> f64 {
    calc_level_mod(level) * base_stat_mod(STAT_STR, str_stat) * weapon_p_atk
}

#[inline]
pub fn calc_p_def(level: f64, armor_p_def: f64) -> f64 {
    calc_level_mod(level) * (armor_p_def + 4.0)
}

#[inline]
pub fn calc_m_def(level: f64, men_stat: i32, armor_m_def: f64) -> f64 {
    calc_level_mod(level) * base_stat_mod(STAT_MEN, men_stat) * armor_m_def
}

#[inline]
pub fn calc_accur(level: f64, dex_stat: i32, weapon_accur: f64) -> f64 {
    f64::from(dex_stat.max(0)).sqrt() * 6.0 + level + weapon_accur
}

#[inline]
pub fn calc_evasion(level: f64, dex_stat: i32, armor_evasion: f64) -> f64 {
    f64::from(dex_stat.max(0)).sqrt() * 6.0 + level + armor_evasion
}

/// Unmodified DEX-scaled weapon critical rate in per mille, clamped to `[0, MAX_CRIT_RATE]`.
/// Non-finite inputs return `0.0`.
#[inline]
pub fn calc_critical(dex_stat: i32, weapon_crit: f64) -> f64 {
    let raw = base_stat_mod(STAT_DEX, dex_stat) * weapon_crit;
    if !raw.is_finite() {
        0.0
    } else {
        raw.clamp(0.0, f64::from(MAX_CRIT_RATE))
    }
}

/// Physical critical rate with multiplicative and additive stat modifiers,
/// clamped to `[0, MAX_CRIT_RATE]` (`CalculateStats` collective critical rate).
/// Modifiers are applied before clamping so debuffs act on the uncapped base product.
/// Non-finite inputs return `0.0`.
#[inline]
pub fn calc_critical_with_mods(dex_stat: i32, weapon_crit: f64, mul: f64, add: f64) -> f64 {
    let raw = base_stat_mod(STAT_DEX, dex_stat) * weapon_crit * mul + add;
    if !raw.is_finite() {
        0.0
    } else {
        raw.clamp(0.0, f64::from(MAX_CRIT_RATE))
    }
}

#[inline]
pub fn calc_atk_spd(dex_stat: i32, weapon_atk_spd: f64) -> f64 {
    base_stat_mod(STAT_DEX, dex_stat) * weapon_atk_spd
}

#[inline]
pub fn calc_atk_spd_multiplier(base_atk_spd: f64, collective_atk_spd: f64) -> f64 {
    if !base_atk_spd.is_finite() || base_atk_spd <= 0.0 {
        return 1.1;
    }
    (1.1 * collective_atk_spd) / base_atk_spd
}

#[inline]
pub fn calc_cast_spd(wit_stat: i32) -> f64 {
    333.0 * base_stat_mod(STAT_WIT, wit_stat)
}

#[inline]
pub fn calc_speed(dex_stat: i32, base_speed: f64) -> f64 {
    base_stat_mod(STAT_DEX, dex_stat) * base_speed
}

/// NPC collective accuracy (`Npc.fetchCollectiveAccur`).
#[inline]
pub fn npc_collective_accur(level: f64, dex_stat: i32, base_accur: f64) -> f64 {
    calc_accur(level, dex_stat, base_accur)
}

/// NPC collective evasion (`Npc.fetchCollectiveEvasion`).
#[inline]
pub fn npc_collective_evasion(level: f64, dex_stat: i32, base_evasion: f64) -> f64 {
    calc_evasion(level, dex_stat, base_evasion)
}

/// Base + equipped gear inputs needed to compute a player's C4 combat stats.
#[derive(Debug, Clone, Copy)]
pub struct PlayerGearInputs {
    pub level: i32,
    pub is_spellcaster: bool,
    pub base_str: i32,
    pub base_dex: i32,
    pub base_con: i32,
    pub base_int: i32,
    pub base_wit: i32,
    pub base_men: i32,
    pub tmpl_p_atk: f64,
    pub tmpl_m_atk: f64,
    pub tmpl_p_def: f64,
    pub tmpl_m_def: f64,
    pub tmpl_crit: f64,
    pub tmpl_atk_spd: f64,
    pub tmpl_walk_spd: i32,
    pub tmpl_run_spd: i32,
    pub tmpl_swim_spd: i32,
    pub weapon_equipped: bool,
    pub weapon_kind: WeaponKind,
    pub weapon_p_atk: f64,
    pub weapon_p_atk_rnd: f64,
    pub weapon_m_atk: f64,
    pub weapon_atk_spd: f64,
    pub weapon_crit: f64,
    pub weapon_accur: f64,
    pub weapon_attack_range: f64,
    pub weapon_reuse_delay: f64,
    pub head_p_def: Option<f64>,
    pub chest_p_def: Option<f64>,
    pub pants_p_def: Option<f64>,
    pub full_armor_p_def: Option<f64>,
    pub hands_p_def: Option<f64>,
    pub feet_p_def: Option<f64>,
    pub underwear_p_def: Option<f64>,
    pub cloak_p_def: Option<f64>,
    pub shield_p_def: f64,
    pub shield_rate: f64,
    pub neck_m_def: Option<f64>,
    pub ear_r_m_def: Option<f64>,
    pub ear_l_m_def: Option<f64>,
    pub ring_r_m_def: Option<f64>,
    pub ring_l_m_def: Option<f64>,
    pub armor_evasion: f64,
}

/// Computed player C4 combat stats matching `CalculateStats.js` and `Backpack.js`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerCombatStats {
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub accur: f64,
    pub evasion: f64,
    pub crit_rate: f64,
    pub atk_spd: i32,
    pub cast_spd: i32,
    pub walk_speed: i32,
    pub run_speed: i32,
    /// Pre-round collective walk/run speed used by `CharacterMovementInfo`
    /// for the UserInfo movement multiplier. Equal to the JS
    /// `movementSpeed(actor, templateSpeed)` value: the raw product stays a
    /// float unless a run-speed multiplier rounds it.
    pub walk_speed_raw: f64,
    pub run_speed_raw: f64,
    pub swim_speed: i32,
    pub atk_spd_mult: f64,
    pub weapon_kind: WeaponKind,
    pub attack_range: f64,
    pub reuse_delay: f64,
    pub shield_p_def: f64,
    pub shield_rate: f64,
    /// Effective STR (`EffectStats.baseStat(actor, 'STR', 1)`), read by the
    /// physical-skill critical rate while a skill has `BaseCritRate > 0`.
    pub str: i32,
    /// `EffectStats.multiplier(actor, 'pCritDamageMul')` / `add(actor,
    /// 'pCritDamageAdd')` over the full stat snapshot (active effects,
    /// passives, armor sets, equipment skills and weapon SAs).
    pub crit_damage_mul: f64,
    pub crit_damage_add: f64,
    /// `EffectStats.multiplier(actor, 'mCritRateMul')` / `add(actor,
    /// 'mCritRateAdd')`; read by `Attack.prepareSkillDamage` magic critical rate.
    pub m_crit_rate_mul: f64,
    pub m_crit_rate_add: f64,
    /// Flat bonus added to incoming `manaRecharge` amounts (`gainMp`, e.g.
    /// passive 285 Higher Mana Gain).
    pub gain_mp: f64,
    /// Full-snapshot target/PvP modifier terms consumed by the hit paths:
    /// attacker undead/race bonuses, target weapon/element vulnerabilities and
    /// the attacker's PvP multipliers (`EffectStats.multiplier` equivalents).
    pub damage_modifiers: DamageModifierStats,
    /// Effective melee life-steal percent (`absorbDam * absorbDamMul`).
    pub absorb_dam: f64,
    /// Effective melee damage-reflection percent (`reflectDam`).
    pub reflect_dam: f64,
    /// Gear/passive-only magical skill-reflection percent (`reflectSkillMagic`, e.g. Infinity weapons),
    /// kept strictly separate from active timed effects so expiry takes effect immediately.
    pub gear_reflect_skill_magic: f64,
    /// Gear/passive-only physical skill-reflection percent (`reflectSkillPhysic`, e.g. Infinity weapons),
    /// kept strictly separate from active timed effects so expiry takes effect immediately.
    pub gear_reflect_skill_physic: f64,
    /// Effective MEN (`EffectStats.baseStat(actor, 'MEN', 1)`), read by
    /// cast-break resistance (`hit.cast_break`).
    pub men: i32,
    /// Additive cast-break chance modifier (`cancelAdd`) over the full stat
    /// snapshot (`hit.cast_break`).
    pub cancel_add: f64,
    /// Additive polearm/cone multi-target cap bonus (`atkCountMaxAdd`).
    pub atk_count_max_add: f64,
    pub dex: i32,
    pub wit: i32,
    /// Underwater breath duration modifiers (`breathAdd` / `breathMul`).
    pub breath_add: f64,
    pub breath_mul: f64,
    /// Fall-damage modifiers (`fallAdd` / `fallMul`).
    pub fall_add: f64,
    pub fall_mul: f64,
    /// Percent of incoming HP damage transferred to active servitor (`transDam`, clamped 0..=100).
    pub trans_dam_pct: f64,
    /// Effective shield defense cone angle in degrees (defaults to `DEFAULT_SHIELD_DEFENCE_ANGLE`).
    pub shield_def_angle: f64,
    /// Focus Attack (317): polearm swings strike only the main target when true.
    pub hit_main_target: bool,
    /// Additive Skill Mastery chance factor (`skillMastery`).
    pub skill_mastery: f64,
    /// Multiplicative Skill Mastery chance factor (`skillMasteryMul`).
    pub skill_mastery_mul: f64,
    /// Multiplicative buff land-rate vulnerability (`buffVuln`).
    pub buff_vuln_mul: f64,
    /// Multiplicative debuff land-rate vulnerability (`debuffVuln`).
    pub debuff_vuln_mul: f64,
    /// Multiplicative buff cancel/dispel vulnerability (`cancelVuln`).
    pub cancel_vuln_mul: f64,
    /// Multiplicative debuff cancel/dispel vulnerability (`cancelDebuffVuln`).
    pub cancel_debuff_vuln_mul: f64,
    /// Bow attack-reuse multiplier (`atkReuseMul`, Quick Recovery SA).
    pub atk_reuse_mul: f64,
}

/// Computes collective player combat stats mirroring `CalculateStats.js` + `Backpack.js`
/// with zero active effect modifiers.
pub fn compute_player_combat_stats(input: &PlayerGearInputs) -> PlayerCombatStats {
    compute_player_combat_stats_with_effects(input, &EffectStatModifiers::default())
}

/// Computes collective player combat stats mirroring `CalculateStats.js` + `Backpack.js`
/// with active [`EffectStatModifiers`] applied.
pub fn compute_player_combat_stats_with_effects(
    input: &PlayerGearInputs,
    mods: &EffectStatModifiers,
) -> PlayerCombatStats {
    let lv = f64::from(input.level.max(1));
    let eff_str = apply_base_stat_mod(input.base_str, mods.str_add, mods.str_mul);
    let eff_dex = apply_base_stat_mod(input.base_dex, mods.dex_add, mods.dex_mul);
    let eff_int = apply_base_stat_mod(input.base_int, mods.int_add, mods.int_mul);
    let eff_wit = apply_base_stat_mod(input.base_wit, mods.wit_add, mods.wit_mul);
    let eff_men = apply_base_stat_mod(input.base_men, mods.men_add, mods.men_mul);

    let wpn_patk = if input.weapon_equipped {
        input.weapon_p_atk
    } else {
        input.tmpl_p_atk
    };
    let wpn_matk = if input.weapon_equipped {
        input.weapon_m_atk
    } else {
        input.tmpl_m_atk
    };
    let wpn_atk_spd = if input.weapon_equipped && input.weapon_atk_spd > 0.0 {
        input.weapon_atk_spd
    } else {
        input.tmpl_atk_spd
    };
    let wpn_crit = if input.weapon_equipped && input.weapon_crit > 0.0 {
        input.weapon_crit
    } else {
        input.tmpl_crit
    };
    let wpn_accur = if input.weapon_equipped {
        input.weapon_accur
    } else {
        0.0
    };

    let torso_p_def = if let Some(full) = input.full_armor_p_def {
        full
    } else {
        let def_chest = if input.is_spellcaster { 15.0 } else { 31.0 };
        let def_pants = if input.is_spellcaster { 8.0 } else { 18.0 };
        input.chest_p_def.unwrap_or(def_chest) + input.pants_p_def.unwrap_or(def_pants)
    };
    let armor_p_def = input.underwear_p_def.unwrap_or(0.0)
        + input.head_p_def.unwrap_or(12.0)
        + torso_p_def
        + input.hands_p_def.unwrap_or(8.0)
        + input.feet_p_def.unwrap_or(7.0)
        + input.cloak_p_def.unwrap_or(0.0);

    let armor_m_def = input.neck_m_def.unwrap_or(13.0)
        + input.ear_r_m_def.unwrap_or(9.0)
        + input.ear_l_m_def.unwrap_or(9.0)
        + input.ring_r_m_def.unwrap_or(5.0)
        + input.ring_l_m_def.unwrap_or(5.0);

    let p_atk = js_round(js_round(calc_p_atk(lv, eff_str, wpn_patk)) * mods.p_atk_mul)
        + mods.p_atk_add;
    let int_mod = base_stat_mod(l2_c4_rules_core::STAT_INT, eff_int);
    let lv_mod = calc_level_mod(lv);
    // CalculateStats rounds once after applying mAtkMul (no inner rounding).
    let m_atk = js_round(lv_mod * lv_mod * int_mod * int_mod * wpn_matk * mods.m_atk_mul)
        + mods.m_atk_add;
    let p_def = js_round(js_round(calc_p_def(lv, armor_p_def)) * mods.p_def_mul) + mods.p_def_add;
    // CalculateStats rounds once after applying mDefMul.
    let m_def = js_round(calc_m_def(lv, eff_men, armor_m_def) * mods.m_def_mul) + mods.m_def_add;
    let accur = calc_accur(lv, eff_dex, wpn_accur) + mods.p_accuracy_combat_add;
    let evasion = js_round(
        (calc_evasion(lv, eff_dex, input.armor_evasion) + mods.p_evasion_rate_add)
            * mods.p_evasion_mul,
    );
    // CalculateStats keeps the collective critical rate unrounded; the wire
    // encoder truncates fractional values (JS writeD/writeInt32LE).
    let crit_rate =
        calc_critical_with_mods(eff_dex, wpn_crit, mods.p_crit_rate_mul, mods.p_crit_rate_add);
    // CalculateStats rounds the base attack speed, then rounds the multiplier.
    let atk_spd_raw = js_round_i32(
        js_round(calc_atk_spd(eff_dex, wpn_atk_spd)) * mods.p_atk_spd_mul,
    );
    let atk_spd = clamp_patk_spd(atk_spd_raw);
    let cast_spd_raw = js_round_i32(calc_cast_spd(eff_wit) * mods.cast_spd_mul);
    let cast_spd = clamp_cast_spd(cast_spd_raw);
    let mut walk_raw =
        calc_speed(eff_dex, f64::from(input.tmpl_walk_spd.max(1))) + mods.run_spd_add;
    if mods.run_spd_mul != 1.0 {
        walk_raw = js_round(walk_raw * mods.run_spd_mul);
    }
    // Reference JS movementSpeed clamps the collective speed (0..250) before
    // CharacterMovementInfo derives the UserInfo movement multiplier and swim speed.
    let walk_raw = walk_raw.clamp(0.0, f64::from(MAX_RUN_SPD));
    let walk_speed = clamp_run_spd(js_round_i32(walk_raw));
    let mut run_raw = calc_speed(eff_dex, f64::from(input.tmpl_run_spd.max(1))) + mods.run_spd_add;
    if mods.run_spd_mul != 1.0 {
        run_raw = js_round(run_raw * mods.run_spd_mul);
    }
    let run_raw = run_raw.clamp(0.0, f64::from(MAX_RUN_SPD));
    let run_speed = clamp_run_spd(js_round_i32(run_raw));
    let swim_speed = input.tmpl_swim_spd.max(1);
    let atk_spd_mult = calc_atk_spd_multiplier(input.tmpl_atk_spd, f64::from(atk_spd));
    let attack_range = normal_attack_range(
        if input.weapon_equipped {
            input.weapon_attack_range
        } else {
            0.0
        },
        input.weapon_kind,
        mods.p_atk_range_add,
    );

    PlayerCombatStats {
        p_atk,
        p_atk_rnd: if input.weapon_equipped {
            input.weapon_p_atk_rnd
        } else {
            0.0
        },
        m_atk,
        p_def,
        m_def,
        accur,
        evasion,
        crit_rate,
        atk_spd,
        cast_spd,
        walk_speed,
        run_speed,
        walk_speed_raw: walk_raw,
        run_speed_raw: run_raw,
        swim_speed,
        atk_spd_mult,
        weapon_kind: input.weapon_kind,
        attack_range,
        reuse_delay: if input.weapon_equipped && input.weapon_reuse_delay > 0.0 {
            input.weapon_reuse_delay
        } else {
            1500.0
        },
        shield_p_def: if input.shield_p_def > 0.0 {
            (input.shield_p_def * mods.s_def_mul + mods.s_def_add).max(0.0)
        } else {
            0.0
        },
        shield_rate: if input.shield_rate > 0.0 {
            (input.shield_rate * mods.r_shld_mul).max(0.0)
        } else {
            0.0
        },
        str: eff_str,
        crit_damage_mul: mods.p_crit_damage_mul,
        crit_damage_add: mods.p_crit_damage_add,
        m_crit_rate_mul: mods.m_crit_rate_mul,
        m_crit_rate_add: mods.m_crit_rate_add,
        gain_mp: mods.gain_mp,
        damage_modifiers: DamageModifierStats::from_modifiers(mods),
        absorb_dam: mods.effective_absorb_dam(),
        reflect_dam: mods.reflect_dam.max(0.0),
        gear_reflect_skill_magic: 0.0,
        gear_reflect_skill_physic: 0.0,
        men: eff_men,
        cancel_add: mods.cancel_add,
        atk_count_max_add: mods.atk_count_max_add,
        dex: eff_dex,
        wit: eff_wit,
        breath_add: mods.breath_add,
        breath_mul: mods.breath_mul,
        fall_add: mods.fall_add,
        fall_mul: mods.fall_mul,
        trans_dam_pct: mods.trans_dam.clamp(0.0, 100.0),
        shield_def_angle: if mods.shield_def_angle > 0.0 {
            mods.shield_def_angle.clamp(0.0, 360.0)
        } else {
            DEFAULT_SHIELD_DEFENCE_ANGLE
        },
        hit_main_target: mods.hit_main_target,
        skill_mastery: mods.skill_mastery.max(0.0),
        skill_mastery_mul: mods.skill_mastery_mul.max(0.0),
        buff_vuln_mul: if mods.buff_vuln_mul.is_finite() { mods.buff_vuln_mul.max(0.0) } else { 1.0 },
        debuff_vuln_mul: if mods.debuff_vuln_mul.is_finite() { mods.debuff_vuln_mul.max(0.0) } else { 1.0 },
        cancel_vuln_mul: if mods.cancel_vuln_mul.is_finite() { mods.cancel_vuln_mul.max(0.0) } else { 1.0 },
        cancel_debuff_vuln_mul: if mods.cancel_debuff_vuln_mul.is_finite() { mods.cancel_debuff_vuln_mul.max(0.0) } else { 1.0 },
        atk_reuse_mul: if mods.atk_reuse_mul.is_finite() && mods.atk_reuse_mul > 0.0 {
            mods.atk_reuse_mul
        } else {
            1.0
        },
    }
}

/// Swing draw and full cycle durations in milliseconds (`Formulas.attackTimes`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackTimes {
    pub draw_ms: f64,
    pub cycle_ms: f64,
}

/// Normal melee swing time in ms (`Formulas.calcMeleeAtkTime`).
#[inline]
pub fn calc_melee_atk_time(atk_spd: f64) -> f64 {
    let rate = finite_or_zero(atk_spd);
    if rate < 2.0 {
        2700.0
    } else {
        470000.0 / rate
    }
}

/// Bow draw, reuse, and total cycle times in ms (`Formulas.calcBowAttackTimes`).
#[inline]
pub fn calc_bow_attack_times(atk_spd: f64, reuse_delay: f64, reuse_mul: f64) -> (f64, f64, f64) {
    let rate = finite_or_zero(atk_spd);
    if rate < 2.0 {
        return (2700.0, 2700.0, 5400.0);
    }
    let draw_ms = (1500.0 * 345.0) / rate;
    let base_reuse = finite_or_zero(reuse_delay).max(0.0);
    let modifier = if reuse_mul.is_finite() {
        reuse_mul.max(0.0)
    } else {
        1.0
    };
    let reuse_ms = (base_reuse * modifier * 345.0) / rate;
    (draw_ms, reuse_ms, draw_ms + reuse_ms)
}

/// Returns `(draw_ms, cycle_ms)` for a normal melee or bow attack (`Formulas.attackTimes`).
#[inline]
pub fn attack_times(atk_spd: f64, bow: bool, reuse_delay: f64, reuse_mul: f64) -> AttackTimes {
    if bow {
        let (draw_ms, _, cycle_ms) = calc_bow_attack_times(atk_spd, reuse_delay, reuse_mul);
        AttackTimes { draw_ms, cycle_ms }
    } else {
        let cycle_ms = calc_melee_atk_time(atk_spd);
        AttackTimes {
            draw_ms: cycle_ms * 0.644,
            cycle_ms,
        }
    }
}

/// Chronicle 4 physical hit probability in `[0.30, 0.98]`
/// (https://l2hub.info/c4/guides/combat-mechanics).
///
/// Uses the cube-root accuracy/evasion curve, positional multipliers
/// (front `1.0`, side `1.2`, behind `1.3`), and elevation bonus on
/// `dz = target_z - actor_z` (`z_diff` across callers is `actor_z - target_z`).
/// Normal attacks have no global night hit penalty (night penalties come only
/// from specific skills).
pub fn hit_chance(accuracy: f64, evasion: f64, context: PositionContext, z_diff: f64) -> f64 {
    let acc = finite_or_zero(accuracy);
    let eva = finite_or_zero(evasion);
    let d = ((eva - 23.595812471552115 - acc) * -26811.9).max(0.0);
    // Platform cbrt implementations can disagree by one ULP, which
    // flips inclusive hit rolls at the exact C4 boundary. Refine once
    // with the residual of the cube, including the square's rounding error.
    let root = d.cbrt();
    let base = if d > 0.0 && d.is_finite() {
        let square = root * root;
        let residual = (-square).mul_add(root, d) - root.mul_add(root, -square) * root;
        root + residual / (3.0 * square) + 5.0
    } else {
        root + 5.0
    };
    let loc_bonus = if context.behind {
        1.3
    } else if context.front {
        1.0
    } else {
        1.2
    };
    let dz = if z_diff.is_finite() { -z_diff } else { 0.0 };
    let height_bonus = if dz <= -1100.0 {
        0.0
    } else if dz <= -300.0 {
        (dz * 0.125 + 37.5) / 100.0 + 1.0
    } else if dz <= 100.0 {
        1.0
    } else if dz <= 500.0 {
        (dz * -0.25 + 25.0) / 100.0 + 1.0
    } else {
        0.0
    };
    if height_bonus == 0.0 {
        return f64::from(clamp_hit_chance_permille(0) as u32) / 1000.0;
    }
    let raw_permille = height_bonus * loc_bonus * base * 10.0;
    if raw_permille <= 0.0 || raw_permille.is_nan() {
        return f64::from(clamp_hit_chance_permille(0) as u32) / 1000.0;
    }
    let whole = raw_permille.floor();
    let frac = raw_permille - whole;
    if frac == 0.0 && whole <= (u64::MAX as f64) {
        (clamp_hit_chance_permille(whole as u64) as f64) / 1000.0
    } else {
        raw_permille.clamp(300.0, 980.0) / 1000.0
    }
}

/// Rolls critical hit (`Formulas.rollCritical`), where `roll` is in `[0, 1)`.
#[inline]
pub fn roll_critical(critical: f64, roll: f64) -> bool {
    finite_or_zero(critical) > finite_or_zero(roll) * 1000.0
}

/// Physical skill critical rate in per mille (`HitRules.physicalSkillCritRate`):
/// `baseCritRate * 10 * STR_mod(max(1, round(str)))` when `baseCritRate > 0`,
/// else 0. Reads the effective STR (`EffectStats.baseStat(actor, 'STR', 1)`).
#[inline]
pub fn physical_skill_crit_rate(base_crit_rate: f64, str_stat: f64) -> f64 {
    let base = if base_crit_rate.is_nan() {
        0.0
    } else {
        base_crit_rate
    };
    if !(base > 0.0) {
        return 0.0;
    }
    let rounded = if str_stat.is_finite() {
        js_round(str_stat)
    } else if str_stat > 0.0 {
        99.0
    } else {
        1.0
    };
    let index = rounded.clamp(1.0, 99.0) as i32;
    base * 10.0 * base_stat_mod(STAT_STR, index)
}

/// Physical skill critical roll (`HitRules.physicalSkill`: only rolls when the
/// rate is positive, then `rate > rng * 1000`).
#[inline]
pub fn roll_physical_skill_crit(base_crit_rate: f64, str_stat: f64, roll: f64) -> bool {
    let rate = physical_skill_crit_rate(base_crit_rate, str_stat);
    rate > finite_or_zero(roll) * 1000.0
}

/// Critical Anger (Stormbringer 4681) flat critical-damage bonus: +248 while
/// the actor's HP is above 12 (`C4WeaponSA.criticalAnger`).
#[inline]
pub fn critical_anger_add(weapon_self_id: u32, hp: f64) -> f64 {
    if weapon_self_id == CRITICAL_ANGER_WEAPON_SELF_ID && hp > CRITICAL_ANGER_MIN_HP {
        CRITICAL_ANGER_ADD
    } else {
        0.0
    }
}

/// Full Critical Anger proc outcome `(add, hp_cost, hp_after)` for Stormbringer `4681`.
/// Non-finite HP returns `(0.0, 0.0, 0.0)`.
#[inline]
pub fn critical_anger_proc(weapon_self_id: u32, hp: f64) -> (f64, f64, f64) {
    if !hp.is_finite() {
        return (0.0, 0.0, 0.0);
    }
    let add = critical_anger_add(weapon_self_id, hp);
    if add > 0.0 {
        (add, CRITICAL_ANGER_MIN_HP, hp - CRITICAL_ANGER_MIN_HP)
    } else {
        (0.0, 0.0, hp)
    }
}

/// Whether a weapon SA proc roll triggers (`roll * 100 < chance`, independent of resist).
#[inline]
pub fn sa_proc_triggered(chance_pct: f64, roll: f64) -> Option<bool> {
    if !chance_pct.is_finite() || !roll.is_finite() {
        return None;
    }
    Some(roll * 100.0 < chance_pct)
}

/// Reference max HP used by the C4 Critical Drain SA oracle vectors.
pub const SA_CRITICAL_DRAIN_REF_MAX_HP: f64 = 1000.0;

/// Critical Drain SA heal capped by missing HP (assuming 1000 max HP), HP damage, and drain cap.
#[inline]
pub fn sa_critical_drain_heal(hp: f64, max_hp: f64, hp_damage: f64, crit_drain: f64) -> Option<f64> {
    if !hp.is_finite() || !max_hp.is_finite() || !hp_damage.is_finite() || !crit_drain.is_finite() {
        return None;
    }
    let missing = (max_hp - hp).max(0.0);
    Some(missing.min(hp_damage.min(crit_drain)).max(0.0))
}

/// HP Drain 3% SA heal (`floor(3 / 100 * hp_damage)`).
#[inline]
pub fn sa_hp_drain_3pct(hp_damage: f64) -> Option<f64> {
    if !hp_damage.is_finite() {
        return None;
    }
    Some((3.0 / 100.0 * hp_damage.max(0.0)).floor())
}

/// C4 Critical Drain SA per-crit HP recovery cap (`C4WeaponSA.CRITICAL_DRAIN`).
#[inline]
pub fn sa_critical_drain_cap(weapon_self_id: u32) -> Option<f64> {
    match weapon_self_id {
        4694 | 6308 => Some(9.0),
        4789 => Some(6.0),
        4795 => Some(10.0),
        4804 => Some(14.0),
        4807 => Some(16.0),
        5604 => Some(19.0),
        5646 => Some(11.0),
        _ => None,
    }
}

/// Shield block percentage (`Formulas.shieldBlockRate`).
#[inline]
pub fn shield_block_rate(shield_rate: f64, dex: i32, facing: bool, bow: bool) -> f64 {
    let sr = finite_or_zero(shield_rate);
    if sr <= 0.0 || !facing {
        return 0.0;
    }
    let rate = sr * base_stat_mod(STAT_DEX, dex.clamp(0, 99));
    if bow {
        rate * 1.3
    } else {
        rate
    }
}

/// Rolls shield defense outcome using canonical C4 block-first order
/// (`C4Spec.Combat.rollShield`: normal block succeeds first, then conditional
/// perfect block at `2% * dex_factor`).
#[inline]
pub fn roll_shield_use(
    shield_rate: f64,
    dex: i32,
    facing: bool,
    bow: bool,
    roll_perfect: f64,
    roll_block: f64,
) -> u8 {
    let dex_factor = base_stat_mod(STAT_DEX, dex.clamp(0, 99));
    c4_roll_shield(shield_rate, dex_factor, facing, bow, roll_block, roll_perfect)
}

/// Raw melee damage formula (`Formulas.calcMeleeDamage`), before rounding.
#[allow(clippy::too_many_arguments)]
pub fn calc_melee_damage(
    p_atk: f64,
    p_atk_rnd: f64,
    p_def: f64,
    critical: bool,
    soulshot: bool,
    skill_power: f64,
    crit_damage_mul: f64,
    crit_damage_add: f64,
    spread_roll: f64,
) -> f64 {
    let rnd = finite_or_zero(p_atk_rnd).max(0.0);
    let r = finite_or_zero(spread_roll).clamp(0.0, 0.999999999999);
    let variation = (r * (2.0 * rnd + 1.0)).floor() - rnd;
    let p_atk_rnd_mul = 1.0 + variation / 100.0;
    let safe_pdef = if p_def.is_finite() && p_def >= 1.0 {
        p_def
    } else {
        1.0
    };
    let mut damage =
        (finite_or_zero(p_atk) * shots::melee_p_atk_multiplier(soulshot))
            + finite_or_zero(skill_power);
    if critical {
        let mul = if crit_damage_mul.is_finite() && crit_damage_mul > 0.0 {
            crit_damage_mul
        } else {
            1.0
        };
        damage = 2.0 * mul * (70.0 * damage / safe_pdef)
            + (finite_or_zero(crit_damage_add) * 70.0) / safe_pdef;
    } else {
        damage = 70.0 * damage / safe_pdef;
    }
    damage * p_atk_rnd_mul
}

/// Raw blow damage formula (`Formulas.calcBlowDamage`, latest pre-cutover JS),
/// before rounding. Mirrors `l2_cold_world_core::hit_rules::calc_blow_damage`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn calc_blow_damage(
    p_atk: f64,
    p_atk_rnd: f64,
    p_def: f64,
    power: f64,
    soulshot: bool,
    crit_damage_mul: f64,
    crit_damage_add: f64,
    rng_roll: f64,
) -> f64 {
    let mul = if crit_damage_mul.is_finite() && crit_damage_mul > 0.0 {
        crit_damage_mul
    } else {
        1.0
    };
    let mut damage =
        (finite_or_zero(p_atk) * shots::melee_p_atk_multiplier(soulshot)) + finite_or_zero(power);
    damage = (mul * damage) + (finite_or_zero(crit_damage_add) * 6.5);
    let rnd_span = finite_or_zero(p_atk_rnd).max(0.0);
    let r = finite_or_zero(rng_roll).clamp(0.0, 1.0);
    (70.0 * damage / p_def.max(1.0)) + (rnd_span * r)
}

/// Attacker stats for resolving a single normal melee hit (`HitRules.melee`).
#[derive(Debug, Clone, Copy)]
pub struct MeleeAttacker {
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub accur: f64,
    pub crit_rate: f64,
    pub crit_damage_mul: f64,
    pub crit_damage_add: f64,
    /// Critical Anger bonus (`WeaponSA.criticalAnger`), added only on a
    /// critical hit that is not a perfect block (`HitRules.melee`).
    pub critical_anger: f64,
    pub bow: bool,
    pub soulshot: bool,
    pub soulshot_grade_flag: u8,
}

/// Defender stats for resolving a single normal melee hit (`HitRules.melee`).
#[derive(Debug, Clone, Copy)]
pub struct MeleeDefender {
    pub p_def: f64,
    pub evasion: f64,
    pub shield_p_def: f64,
    pub shield_rate: f64,
    pub dex: i32,
    pub max_hp: f64,
    pub reflect_pct: f64,
}

/// Resolved melee swing outcome ready for `Attack (0x05)` packet and delayed `apply_damage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeleeHitOutcome {
    pub landed: bool,
    pub damage: i32,
    pub reflected: i32,
    pub critical: bool,
    pub shield: u8,
    pub flags: u8,
}

/// Deterministic fast SplitMix64 PRNG for zero-dependency combat rolls.
#[derive(Debug, Clone, Copy)]
pub struct CombatRng {
    state: u64,
}

impl CombatRng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a uniform `f64` in `[0.0, 1.0)`.
    pub fn next_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

/// Resolves a normal melee hit (hit roll, shield roll, crit roll, damage, reflect split, wire flags)
/// mirroring `Formulas.calcHitChance` + `HitRules.melee` + `Attack.prepareMeleeHit`.
pub fn resolve_melee_hit(
    attacker: &MeleeAttacker,
    defender: &MeleeDefender,
    context: PositionContext,
    z_diff: f64,
    facing: bool,
    modifier: f64,
    rng: &mut CombatRng,
) -> MeleeHitOutcome {
    let chance = hit_chance(attacker.accur, defender.evasion, context, z_diff);
    let landed = chance >= rng.next_f64();
    if !landed {
        return MeleeHitOutcome {
            landed: false,
            damage: 0,
            reflected: 0,
            critical: false,
            shield: SHIELD_DEFENSE_FAILED,
            flags: HITFLAG_MISS,
        };
    }

    let r_block = rng.next_f64();
    let r_perfect = rng.next_f64();
    let shield = roll_shield_use(
        defender.shield_rate,
        defender.dex,
        facing,
        attacker.bow,
        r_perfect,
        r_block,
    );
    let critical = roll_critical(attacker.crit_rate, rng.next_f64());
    let spread_roll = rng.next_f64();

    let raw_damage = if shield == SHIELD_DEFENSE_PERFECT_BLOCK {
        1
    } else {
        let anger = if critical {
            finite_or_zero(attacker.critical_anger)
        } else {
            0.0
        };
        let eff_p_def = defender.p_def
            + if shield == SHIELD_DEFENSE_SUCCEED {
                defender.shield_p_def
            } else {
                0.0
            };
        let raw = calc_melee_damage(
            attacker.p_atk,
            attacker.p_atk_rnd,
            eff_p_def,
            critical,
            attacker.soulshot,
            0.0,
            attacker.crit_damage_mul,
            attacker.crit_damage_add + anger,
            spread_roll,
        ) * finite_or_zero(modifier).max(0.0);
        js_round_i32(raw).max(0)
    };

    let (damage, reflected) =
        c4_additive_melee_reflection(raw_damage, defender.reflect_pct, attacker.bow);

    let mut flags = if attacker.soulshot {
        HITFLAG_USESS | attacker.soulshot_grade_flag
    } else {
        0
    };
    if critical {
        flags |= HITFLAG_CRIT;
    }
    if shield > SHIELD_DEFENSE_FAILED {
        flags |= HITFLAG_SHLD;
    }

    MeleeHitOutcome {
        landed: true,
        damage,
        reflected,
        critical,
        shield,
        flags,
    }
}

/// Chronicle 4 additive melee Damage Shield reflection (bow attacks never reflect).
/// Returns `(target_damage, reflected_damage)` where `target_damage == raw_damage`.
#[inline]
pub fn c4_additive_melee_reflection(raw_damage: i32, reflect_pct: f64, is_bow: bool) -> (i32, i32) {
    if is_bow || raw_damage <= 0 || !reflect_pct.is_finite() || reflect_pct <= 0.0 {
        return (raw_damage, 0);
    }
    let pct = reflect_pct.clamp(0.0, 100.0);
    let reflected = ((f64::from(raw_damage) * (pct / 100.0)).floor()).clamp(0.0, f64::from(i32::MAX)) as i32;
    (raw_damage, reflected)
}

/// Distance-attenuated magic attack multiplier (`1.0 - min(1.0, dist / (range + 0.1)) * 0.7`):
/// full damage at point blank, scaling linearly down to a 0.3 floor at `cast_range`.
#[inline]
pub fn magic_distance_damage_factor(distance: f64, cast_range: f64) -> f64 {
    if !cast_range.is_finite() || cast_range <= 0.0 || !distance.is_finite() || distance <= 0.0 {
        return 1.0;
    }
    let ratio = (distance / (cast_range + 0.1)).clamp(0.0, 1.0);
    1.0 - ratio * 0.7
}

/// Raw skill cast time scaling (`Formulas.calcRemoteAtkTime`).
///
/// Preserves JS evaluation order `(time / cast_spd) * 333.0` so wire truncation
/// matches C4 JS (`3999.9999999999995 -> 3999` for 4000 ms at 333 cast speed).
#[inline]
pub fn calc_remote_atk_time(time_ms: f64, cast_spd: f64) -> f64 {
    let speed = if cast_spd.is_finite() && cast_spd > 0.0 {
        cast_spd
    } else {
        333.0
    };
    (finite_or_zero(time_ms) / speed) * 333.0
}

/// Skill hit time in ms (`Formulas.calcSkillHitTime`).
#[inline]
pub fn calc_skill_hit_time(
    base_hit_time: f64,
    speed: f64,
    magic: bool,
    spiritshot: bool,
    static_hit_time: bool,
) -> f64 {
    let base = finite_or_zero(base_hit_time).max(0.0);
    if static_hit_time {
        return base;
    }
    let mut hit_time = calc_remote_atk_time(base, speed);
    if magic && spiritshot {
        hit_time = (hit_time * shots::cast_time_spiritshot_multiplier(true)).floor();
    }
    if base >= 500.0 {
        hit_time.max(500.0)
    } else {
        hit_time
    }
}

/// Skill reuse delay in ms (`Actor.markSkillReuse`).
#[inline]
pub fn calc_skill_reuse_ms(
    base_reuse_ms: f64,
    speed: f64,
    static_reuse: bool,
    reuse_mul: f64,
    reuse_div: f64,
) -> u64 {
    let mut reuse = finite_or_zero(base_reuse_ms).max(0.0);
    if !static_reuse {
        let mul = if reuse_mul.is_finite() && reuse_mul >= 0.0 {
            reuse_mul
        } else {
            1.0
        };
        let div = if reuse_div.is_finite() && reuse_div > 0.0 {
            reuse_div
        } else {
            1.0
        };
        let s = if speed.is_finite() && speed > 0.0 {
            speed
        } else {
            333.0
        };
        reuse *= mul;
        reuse /= div;
        reuse *= 333.0 / s;
    }
    js_round(reuse).max(0.0) as u64
}

/// Skill MP consumption (`Attack.skillMpCost`).
#[inline]
pub fn calc_skill_mp_cost(base_mp: f64, mp_consume_mul: f64, mp_consume_rate_mul: f64) -> f64 {
    let cost = finite_or_zero(base_mp).max(0.0);
    let mul1 = if mp_consume_mul.is_finite() && mp_consume_mul >= 0.0 {
        mp_consume_mul
    } else {
        1.0
    };
    let mul2 = if mp_consume_rate_mul.is_finite() && mp_consume_rate_mul >= 0.0 {
        mp_consume_rate_mul
    } else {
        1.0
    };
    (cost * mul1 * mul2 + 1e-9).floor().max(0.0)
}

/// Magic critical rate in per mille (`0.5% * WIT_mod * mul + add`, capped at 300).
/// `add` is in per mille (multiply percentage bonuses by `10.0` before passing).
#[inline]
pub fn magic_critical_rate(multiplier: f64, add: f64, wit: i32, weapon: bool) -> f64 {
    let wit_bonus = if weapon {
        base_stat_mod(STAT_WIT, wit)
    } else {
        1.0
    };
    let mul = if multiplier.is_finite() {
        multiplier
    } else {
        1.0
    };
    ((5.0 * wit_bonus * mul) + finite_or_zero(add)).clamp(0.0, MAX_MAGIC_CRIT_PERMILLE as f64)
}

/// Canonical C4 shield block probabilities `(perfect, succeed)` using the
/// conditional block-first model (`C4Spec.Combat.shieldChances`):
/// `b = min(rate / 100, 1)`, `cond_perfect = 0.02 * dex_factor`.
#[inline]
pub fn c4_shield_chances(shield_rate: f64, dex_factor: f64, facing: bool, bow: bool) -> (f64, f64) {
    let sr = finite_or_zero(shield_rate);
    if sr <= 0.0 || !facing {
        return (0.0, 0.0);
    }
    let df = if dex_factor.is_finite() { dex_factor } else { 1.0 };
    let rate = sr * df * if bow { 1.3 } else { 1.0 };
    if rate <= 0.0 {
        return (0.0, 0.0);
    }
    let b = (rate / 100.0).min(1.0);
    let cond_perfect = 0.02 * df;
    (b * cond_perfect, b * (1.0 - cond_perfect))
}

/// Canonical C4 block-first shield roll (`C4Spec.Combat.rollShield`).
#[inline]
pub fn c4_roll_shield(
    shield_rate: f64,
    dex_factor: f64,
    facing: bool,
    bow: bool,
    roll_block: f64,
    roll_perfect: f64,
) -> u8 {
    let sr = finite_or_zero(shield_rate);
    if sr <= 0.0 || !facing {
        return SHIELD_DEFENSE_FAILED;
    }
    let df = if dex_factor.is_finite() { dex_factor } else { 1.0 };
    let rate = sr * df * if bow { 1.3 } else { 1.0 };
    if rate <= 0.0 {
        return SHIELD_DEFENSE_FAILED;
    }
    if rate > finite_or_zero(roll_block) * 100.0 {
        if finite_or_zero(roll_perfect) * 100.0 <= 2.0 * df {
            SHIELD_DEFENSE_PERFECT_BLOCK
        } else {
            SHIELD_DEFENSE_SUCCEED
        }
    } else {
        SHIELD_DEFENSE_FAILED
    }
}

/// Canonical C4 shield block probabilities `(perfect, succeed)` against dagger
/// blow skills (`BLOW_SHIELD_RATE_MULT = 3.0` when facing; `0.0` from behind).
#[inline]
pub fn c4_blow_shield_chances(
    shield_rate: f64,
    dex_factor: f64,
    facing: bool,
    bow: bool,
) -> (f64, f64) {
    c4_shield_chances(
        finite_or_zero(shield_rate) * BLOW_SHIELD_RATE_MULT,
        dex_factor,
        facing,
        bow,
    )
}

/// Canonical C4 block-first shield roll against dagger blow skills (`3x` shield rate).
#[inline]
pub fn c4_blow_roll_shield(
    shield_rate: f64,
    dex_factor: f64,
    facing: bool,
    bow: bool,
    roll_block: f64,
    roll_perfect: f64,
) -> u8 {
    c4_roll_shield(
        finite_or_zero(shield_rate) * BLOW_SHIELD_RATE_MULT,
        dex_factor,
        facing,
        bow,
        roll_block,
        roll_perfect,
    )
}

/// Canonical C4 blow land chance in percent with optional Backstab rear-requirement mode:
/// caps at `BLOW_BACKSTAB_FRONT_SIDE_CAP_PCT` (`3%`) when `require_behind && !behind`,
/// at `BLOW_BACKSTAB_REAR_CAP_PCT` (`100%`) when `require_behind && behind`,
/// and at `BLOW_MAX_LAND_CHANCE_PCT` (`80%`) otherwise.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn c4_blow_land_chance_with_mode(
    dex_factor: f64,
    blow_rate_factor: f64,
    blow_chance_param: f64,
    caster_blow_mult: f64,
    z_diff: f64,
    behind: bool,
    front: bool,
    require_behind: bool,
) -> f64 {
    let loc_bonus = if behind {
        1.3
    } else if front {
        1.0
    } else {
        1.1
    };
    let z = finite_or_zero(z_diff).clamp(-25.0, 25.0);
    let height_bonus = 1.0 + (z * 0.8 + 10.0) / 100.0;
    let df = if dex_factor.is_finite() { dex_factor } else { 1.0 };
    let brf = if blow_rate_factor.is_finite() { blow_rate_factor } else { 1.0 };
    let bcp = finite_or_zero(blow_chance_param);
    let cbm = if caster_blow_mult.is_finite() { caster_blow_mult } else { 1.0 };
    let cap = if require_behind {
        if behind {
            BLOW_BACKSTAB_REAR_CAP_PCT
        } else {
            BLOW_BACKSTAB_FRONT_SIDE_CAP_PCT
        }
    } else {
        BLOW_MAX_LAND_CHANCE_PCT
    };
    finite_or_zero(loc_bonus * height_bonus * df * brf * ((bcp + 100.0) / 100.0) * cbm)
        .clamp(0.0, cap)
}

/// Canonical C4 blow land chance in percent (`C4Spec.Combat.blowLandChance`).
#[inline]
pub fn c4_blow_land_chance(
    dex_factor: f64,
    blow_rate_factor: f64,
    blow_chance_param: f64,
    caster_blow_mult: f64,
    z_diff: f64,
    behind: bool,
    front: bool,
) -> f64 {
    c4_blow_land_chance_with_mode(
        dex_factor,
        blow_rate_factor,
        blow_chance_param,
        caster_blow_mult,
        z_diff,
        behind,
        front,
        false,
    )
}

/// Canonical C4 blow land roll (`C4Spec.Combat.blowLands`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn c4_blow_lands(
    dex_factor: f64,
    blow_rate_factor: f64,
    blow_chance_param: f64,
    caster_blow_mult: f64,
    z_diff: f64,
    behind: bool,
    front: bool,
    roll: f64,
) -> bool {
    let chance = c4_blow_land_chance(
        dex_factor,
        blow_rate_factor,
        blow_chance_param,
        caster_blow_mult,
        z_diff,
        behind,
        front,
    );
    roll.is_finite() && chance > 0.0 && roll * 100.0 < chance
}

/// Canonical C4 blow raw damage (`C4Spec.Combat.blowRawDamage`), before rounding.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn c4_blow_raw_damage(
    p_atk: f64,
    power: f64,
    burst: f64,
    spread: f64,
    crit_damage: f64,
    positional_crit_mul: f64,
    positional_crit_add: f64,
    crit_add: f64,
    target_mod: f64,
    attribute_mod: f64,
    pvp_mod: f64,
    shield_p_def: f64,
    p_def: f64,
    target_is_player: bool,
    critical: bool,
) -> f64 {
    let denom = finite_or_zero(shield_p_def) + finite_or_zero(p_def);
    if !denom.is_finite() || denom == 0.0 {
        return 0.0;
    }
    let burst = if burst.is_finite() { burst } else { 1.0 };
    let spread = if spread.is_finite() { spread } else { 1.0 };
    let crit_damage = if crit_damage.is_finite() { crit_damage } else { 1.0 };
    let positional_crit_mul = if positional_crit_mul.is_finite() {
        positional_crit_mul
    } else {
        1.0
    };
    let target_mod = if target_mod.is_finite() { target_mod } else { 1.0 };
    let attribute_mod = if attribute_mod.is_finite() {
        attribute_mod
    } else {
        1.0
    };
    let pvp_mod = if pvp_mod.is_finite() { pvp_mod } else { 1.0 };
    let base = finite_or_zero(p_atk) * burst + finite_or_zero(power);
    let raw = (((base * spread * crit_damage * positional_crit_mul
        + (finite_or_zero(positional_crit_add) + finite_or_zero(crit_add)) * 6.0)
        * 70.0)
        / denom)
        * target_mod
        * attribute_mod;
    let with_pvp = if target_is_player { raw * pvp_mod } else { raw };
    if critical {
        2.0 * with_pvp
    } else {
        with_pvp
    }
}

/// Canonical C4 blow critical chance in percent (`C4Spec.Combat.blowCritChancePct`):
/// `(dex_factor * crit_param) / 100.0`.
#[inline]
pub fn c4_blow_crit_chance_pct(dex_factor: f64, crit_param: f64) -> f64 {
    (finite_or_zero(dex_factor) * finite_or_zero(crit_param)) / 100.0
}

/// Canonical C4 blow critical roll (`C4Spec.Combat.blowCritRolls`):
/// `roll * 100.0 < blow_crit_chance_pct`.
#[inline]
pub fn c4_blow_crit_rolls(dex_factor: f64, crit_param: f64, roll: f64) -> bool {
    if !roll.is_finite() {
        return false;
    }
    roll * 100.0 < c4_blow_crit_chance_pct(dex_factor, crit_param)
}

/// Canonical C4 cast-break chance in percent:
/// `ratio = trunc(max(0, damage * cancel_mul + cancel_add)) / target_max_hp`;
/// when `target_level + max(0, men) * 0.125 - attacker_level < ratio * 100.0`,
/// returns `clamp(floor(ratio * 200.0), 0.0, 98.0)`, else `5.0`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn cast_break_chance_pct(
    damage: f64,
    target_max_hp: f64,
    target_level: i32,
    attacker_level: i32,
    men: i32,
    cancel_mul: f64,
    cancel_add: f64,
) -> f64 {
    if !damage.is_finite() || !target_max_hp.is_finite() || damage <= 0.0 || target_max_hp <= 0.0 {
        return 0.0;
    }
    let mul = if cancel_mul.is_finite() {
        cancel_mul
    } else {
        1.0
    };
    let cancel = finite_or_zero(cancel_add);
    let eff_dmg = (damage * mul + cancel).trunc().max(0.0);
    let ratio = eff_dmg / target_max_hp;
    let threshold =
        f64::from(target_level) + f64::from(men.max(0)) * 0.125 - f64::from(attacker_level);
    if threshold < ratio * 100.0 {
        (ratio * 200.0).floor().clamp(0.0, 98.0)
    } else {
        5.0
    }
}

/// Returns `true` when a cast-break roll (`roll * 100 < chancePct`) interrupts casting.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn cast_break_rolls(
    damage: f64,
    target_max_hp: f64,
    target_level: i32,
    attacker_level: i32,
    men: i32,
    cancel_mul: f64,
    cancel_add: f64,
    roll: f64,
) -> bool {
    let pct = cast_break_chance_pct(
        damage,
        target_max_hp,
        target_level,
        attacker_level,
        men,
        cancel_mul,
        cancel_add,
    );
    if !roll.is_finite() || roll < 0.0 || pct <= 0.0 {
        return false;
    }
    roll * 100.0 < pct
}

/// Default polearm/melee attack cone angle in degrees (`sa.attack_angle`).
pub const DEFAULT_ATTACK_ANGLE_DEG: f64 = 120.0;
/// Base maximum targets for polearm/cone attacks (`sa.attack_angle`).
pub const BASE_POLEARM_MAX_TARGETS: i64 = 4;

/// Returns `true` when `target_offset_deg` falls inside `attack_angle_deg` cone (`sa.attack_angle`).
/// Computed in degrees via `rem_euclid(360.0)` to avoid trig rounding errors at exact boundaries.
#[inline]
pub fn attack_angle_facing(attack_angle_deg: f64, target_offset_deg: f64) -> bool {
    if !attack_angle_deg.is_finite() || !target_offset_deg.is_finite() || attack_angle_deg < 0.0 {
        return false;
    }
    let m = target_offset_deg.rem_euclid(360.0);
    m.min(360.0 - m) <= attack_angle_deg / 2.0
}

/// C4 CP heal (`skill.cp_and_balance`): `min(max_cp, current_cp + round(power))`.
#[inline]
pub fn combat_point_heal(power: f64, current_cp: f64, max_cp: f64) -> f64 {
    let cur = finite_or_zero(current_cp).max(0.0);
    let max = finite_or_zero(max_cp).max(0.0);
    let add = js_round(finite_or_zero(power));
    (cur + add).clamp(0.0, max)
}

/// C4 CP percentage damage (`skill.cp_and_balance`): `max(0, current_cp - min(current_cp, round(max_cp * pct / 100)))`.
#[inline]
pub fn combat_point_damage(current_cp: f64, max_cp: f64, pct: f64) -> f64 {
    let cur = finite_or_zero(current_cp).max(0.0);
    let max = finite_or_zero(max_cp).max(0.0);
    let eff_pct = finite_or_zero(pct).max(0.0);
    let loss = js_round((max * eff_pct) / 100.0).max(0.0);
    (cur - cur.min(loss)).max(0.0)
}

/// C4 Balance Life (`skill.cp_and_balance`): sets living members (`max_hp > 0`) to `floor(max_hp * avg)`.
/// Input slice: `(id, hp, max_hp, alive)`. Returns `(average, vec![(id, new_hp)])`.
pub fn balance_life(members: &[(i64, f64, f64, bool)]) -> (f64, Vec<(i64, f64)>) {
    let mut sum = 0.0;
    let mut count = 0usize;
    for &(_, hp, max_hp, alive) in members {
        if alive && max_hp.is_finite() && max_hp > 0.0 {
            let eff_hp = finite_or_zero(hp).max(0.0);
            sum += eff_hp / max_hp;
            count += 1;
        }
    }
    if count == 0 {
        return (
            0.0,
            members
                .iter()
                .map(|&(id, hp, _, _)| (id, finite_or_zero(hp)))
                .collect(),
        );
    }
    let avg = sum / count as f64;
    let out = members
        .iter()
        .map(|&(id, hp, max_hp, alive)| {
            if alive && max_hp.is_finite() && max_hp > 0.0 {
                (id, (max_hp * avg).floor())
            } else {
                (id, finite_or_zero(hp))
            }
        })
        .collect();
    (avg, out)
}

/// C4 Mana Recharge (`skill.mana_restore`): applies level-diff penalty when `target_level - caster_level > 5`.
#[inline]
pub fn mana_recharge_amount(power: f64, gain_mp: f64, caster_level: i32, target_level: i32) -> f64 {
    let mut amount = finite_or_zero(power) + finite_or_zero(gain_mp);
    let diff = i64::from(target_level.max(1)) - i64::from(caster_level.max(1));
    if diff > 5 && amount > 0.0 {
        amount -= (diff as f64) * (amount / 20.0);
    }
    amount.max(0.0)
}

/// C4 Mana Heal Percent (`skill.mana_restore`): `round(max_mp * pct / 100)`.
#[inline]
pub fn mana_heal_percent(max_mp: f64, pct: f64) -> f64 {
    js_round((finite_or_zero(max_mp) * finite_or_zero(pct)) / 100.0)
}

/// C4 Mana Heal (`skill.mana_restore`): `min(max_mp, current_mp + round(power))`.
#[inline]
pub fn mana_heal_amount(power: f64, current_mp: f64, max_mp: f64) -> f64 {
    let cur = finite_or_zero(current_mp).max(0.0);
    let max = finite_or_zero(max_mp).max(0.0);
    (cur + js_round(finite_or_zero(power))).clamp(0.0, max)
}

/// Canonical C4 magic critical chance in percent (`C4Spec.Combat.magicCritRate`):
/// `caster_wit_factor * 0.5 * mul + add`, no armed gate and no clamp.
#[inline]
pub fn c4_magic_crit_rate_pct(caster_wit_factor: f64, mul: f64, add: f64) -> f64 {
    let wf = if caster_wit_factor.is_finite() {
        caster_wit_factor
    } else {
        1.0
    };
    let m = if mul.is_finite() { mul } else { 1.0 };
    wf * 0.5 * m + finite_or_zero(add)
}

/// Canonical C4 magic resist stage chance (`C4Spec.Combat.magicResistChance`).
#[inline]
pub fn c4_magic_resist_chance(
    target_level: f64,
    skill_magic_level: f64,
    target_wit_factor: f64,
    caster_wit_factor: f64,
    offset: f64,
    lower: f64,
    upper: f64,
    state: i32,
) -> f64 {
    let adjust = if state == 0 || state == 1 { 0.0 } else { 160.0 };
    let tw = if target_wit_factor.is_finite() { target_wit_factor } else { 1.0 };
    let cw = if caster_wit_factor.is_finite() && caster_wit_factor != 0.0 {
        caster_wit_factor
    } else {
        1.0
    };
    let raw = (((finite_or_zero(target_level) - finite_or_zero(skill_magic_level)) * 7.0
        + offset
        + adjust)
        * tw
        * tw)
        / (cw * cw);
    raw.clamp(lower, upper)
}

/// Canonical C4 two-stage magic outcome (`C4Spec.Combat.magicOutcome`):
/// `0` = full, `1` = half, `2` = resisted.
#[inline]
pub fn c4_magic_outcome(
    target_level: f64,
    skill_magic_level: f64,
    target_wit_factor: f64,
    caster_wit_factor: f64,
    state: i32,
    roll1: f64,
    roll2: f64,
) -> u8 {
    let r1 = c4_magic_resist_chance(
        target_level,
        skill_magic_level,
        target_wit_factor,
        caster_wit_factor,
        -130.0,
        0.0,
        95.0,
        state,
    );
    if r1 > finite_or_zero(roll1) * 100.0 {
        return 2; // resisted
    }
    let r2 = c4_magic_resist_chance(
        target_level,
        skill_magic_level,
        target_wit_factor,
        caster_wit_factor,
        -100.0,
        1.0,
        95.0,
        state,
    );
    if r2 > finite_or_zero(roll2) * 100.0 {
        1 // half
    } else {
        0 // full
    }
}

/// Canonical C4 outcome-scaled magic damage (`C4Spec.Combat.magicOutcomeDamage`),
/// truncating toward zero with no minimum-1 guard.
#[inline]
pub fn c4_magic_outcome_damage(base: f64, outcome: u8, magic_critical: bool) -> i64 {
    let scaled = match outcome {
        0 => finite_or_zero(base),
        1 => finite_or_zero(base) / 2.0,
        _ => 1.0,
    };
    let raw = if magic_critical { 4.0 * scaled } else { scaled };
    if !raw.is_finite() {
        0
    } else {
        raw.trunc().clamp(i64::MIN as f64, i64::MAX as f64) as i64
    }
}

/// Canonical C4 raw melee damage with continuous spread `(2r - 1) * rnd / 100`
/// and non-negative skill power (`damage.physical_formula`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn c4_calc_melee_damage(
    p_atk: f64,
    p_atk_rnd: f64,
    p_def: f64,
    critical: bool,
    soulshot: bool,
    skill_power: f64,
    crit_damage_mul: f64,
    crit_damage_add: f64,
    spread_roll: f64,
) -> f64 {
    let rnd = finite_or_zero(p_atk_rnd).max(0.0);
    let r = finite_or_zero(spread_roll).clamp(0.0, 1.0);
    let p_atk_rnd_mul = 1.0 + (2.0 * r - 1.0) * (rnd / 100.0);
    let safe_pdef = if p_def.is_finite() && p_def >= 1.0 {
        p_def
    } else {
        1.0
    };
    let mut damage = (finite_or_zero(p_atk) * shots::melee_p_atk_multiplier(soulshot))
        + finite_or_zero(skill_power).max(0.0);
    if critical {
        let mul = if crit_damage_mul.is_finite() && crit_damage_mul > 0.0 {
            crit_damage_mul
        } else {
            1.0
        };
        damage = 2.0 * mul * (70.0 * damage / safe_pdef)
            + (finite_or_zero(crit_damage_add) * 70.0) / safe_pdef;
    } else {
        damage = 70.0 * damage / safe_pdef;
    }
    damage * p_atk_rnd_mul
}

/// Raw magic skill damage before rounding (`Formulas.calcMagicDamage`).
#[inline]
pub fn calc_magic_damage(
    m_atk: f64,
    power: f64,
    m_def: f64,
    spiritshot: bool,
    blessed_spiritshot: bool,
    magic_critical: bool,
) -> f64 {
    let mut boosted = finite_or_zero(m_atk).max(0.0);
    boosted *= shots::magic_m_atk_multiplier(spiritshot, blessed_spiritshot);
    let safe_mdef = if m_def.is_finite() && m_def > 0.0 {
        m_def
    } else {
        1.0
    };
    let mut damage = (91.0 * boosted.sqrt() * finite_or_zero(power).max(0.0)) / safe_mdef;
    if magic_critical {
        damage *= 4.0;
    }
    damage
}

/// Death Link effective skill power (`Formulas.calcDeathLinkPower`).
#[inline]
pub fn calc_death_link_power(power: f64, current_hp: f64, max_hp: f64) -> f64 {
    let hp_ratio = if max_hp.is_finite() && max_hp > 0.0 {
        finite_or_zero(current_hp) / max_hp
    } else {
        1.0
    };
    finite_or_zero(power) * (1.7165 - hp_ratio).powi(2) * 0.577
}

/// Fatal Strike / skill power scaling (`Formulas.calcFatalPower`).
#[inline]
pub fn calc_fatal_power(power: f64, current_hp: f64, max_hp: f64) -> f64 {
    let hp_ratio = if max_hp.is_finite() && max_hp > 0.0 {
        (finite_or_zero(current_hp) / max_hp).clamp(0.0, 1.0)
    } else {
        1.0
    };
    finite_or_zero(power) * 3.5 * (1.0 - hp_ratio)
}

/// C4 `i_physical_attack_hp_link` damage multiplier (Fatal Counter):
/// scales final hit damage by `max(0, (100 - (hp_pct - 40) * 2) / 100)`.
/// Yields `0.0` at >= 90% HP, `1.0` at 40% HP, `1.6` at 10% HP, and `1.8` at 0% HP.
#[inline]
pub fn physical_attack_hp_link_multiplier(current_hp: f64, max_hp: f64) -> f64 {
    if !max_hp.is_finite() || max_hp <= 0.0 || !current_hp.is_finite() {
        return 0.0;
    }
    let hp_pct = (current_hp / max_hp).clamp(0.0, 1.0) * 100.0;
    ((100.0 - (hp_pct - 40.0) * 2.0) / 100.0).max(0.0)
}

/// Attacker inputs for resolving a single offensive magic skill hit.
#[derive(Debug, Clone, Copy)]
pub struct MagicSkillAttacker {
    pub level: i32,
    pub m_atk: f64,
    pub m_crit_rate: f64,
    pub spiritshot: bool,
    pub blessed_spiritshot: bool,
}

/// Defender inputs for resolving a single offensive magic skill hit.
#[derive(Debug, Clone, Copy)]
pub struct MagicSkillDefender {
    pub level: i32,
    pub m_def: f64,
}

/// Resolved magic skill hit outcome (`C4SkillEffects.execute` + `HitRules.magicSkill`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MagicHitOutcome {
    pub damage: i32,
    pub critical: bool,
    pub resisted: bool,
    pub half_resisted: bool,
}

/// Resolves an offensive magic skill hit (magic-level resist roll + magic crit + damage).
pub fn resolve_magic_skill_hit(
    attacker: &MagicSkillAttacker,
    defender: &MagicSkillDefender,
    power: f64,
    magic_level: f64,
    level_depend: f64,
    rolls_magic_level: bool,
    modifier: f64,
    rng: &mut CombatRng,
) -> MagicHitOutcome {
    let mut half_resisted = false;
    if rolls_magic_level {
        let r1 = rng.next_f64();
        let r2 = rng.next_f64();
        let outcome = magic_resist_outcome(
            f64::from(attacker.level.max(1)),
            f64::from(defender.level.max(1)),
            magic_level,
            level_depend,
            r1,
            r2,
        );
        if outcome == MAGIC_OUTCOME_RESISTED {
            return MagicHitOutcome {
                damage: 0,
                critical: false,
                resisted: true,
                half_resisted: false,
            };
        }
        if outcome == MAGIC_OUTCOME_HALF {
            half_resisted = true;
        }
    }

    let critical = roll_critical(attacker.m_crit_rate, rng.next_f64());
    let eff_mod = if modifier.is_finite() && modifier >= 0.0 {
        modifier
    } else {
        1.0
    };
    let raw = calc_magic_damage(
        attacker.m_atk,
        power,
        defender.m_def,
        attacker.spiritshot,
        attacker.blessed_spiritshot,
        critical,
    ) * eff_mod;
    let mut damage = js_round_i32(raw).max(0);
    if half_resisted && damage > 0 {
        damage = js_round_i32(f64::from(damage) * 0.5).max(1);
    }

    MagicHitOutcome {
        damage,
        critical,
        resisted: false,
        half_resisted,
    }
}

/// Pure C4 damage rounding/minimum edge-case resolver (`damage.rounding_and_minimum`).
/// Returns `(native_damage, c4_magic_failure_damage, trunc)`.
#[inline]
pub fn resolve_damage_edge_rounding(raw: f64, kind: &str) -> (f64, Option<f64>, Option<f64>) {
    let safe_raw = if raw.is_finite() { raw } else { 0.0 };
    match kind {
        "perfectBlock" => (1.0, None, None),
        "magicHalf" => ((safe_raw * 0.5).trunc().max(0.0), None, None),
        "magicResist" => (0.0, Some(1.0), None),
        "truncTowardZero" => {
            let t = safe_raw.trunc();
            let norm = if t == 0.0 { 0.0 } else { t };
            (norm.max(0.0), None, Some(norm))
        }
        _ => {
            let r = js_round(safe_raw);
            (r.max(0.0), None, None)
        }
    }
}

/// Canonical C4 unrounded magic skill raw damage (`91 * sqrt(mAtk) * power / mDef`).
#[inline]
pub fn c4_magic_raw_damage(m_atk: f64, power: f64, m_def: f64) -> f64 {
    if m_atk.is_finite() && power.is_finite() && m_def.is_finite() && m_def > 0.0 {
        91.0 * m_atk.max(0.0).sqrt() * power.max(0.0) / m_def
    } else {
        0.0
    }
}

/// Pure C4 SA magic-proc extra damage (`sa.weapon_procs`, e.g. weapon 5606).
#[inline]
pub fn sa_proc_extra_damage(m_atk: f64, power: f64, m_def: f64) -> f64 {
    c4_magic_raw_damage(m_atk, power, m_def)
}

/// Pure C4 combined magic crit rate, critical flag, and raw/final magic damage
/// (`crit.magic`): delegates to `c4_magic_crit_rate_pct` (no clamp) and
/// `c4_magic_raw_damage` with 4x multiplier on critical hit.
#[inline]
pub fn magic_crit_and_damage(
    wit_factor: f64,
    mul: f64,
    add: f64,
    m_atk: f64,
    power: f64,
    m_def: f64,
    crit_roll: f64,
) -> (f64, bool, f64) {
    let rate = c4_magic_crit_rate_pct(wit_factor, mul, add);
    let crit = crit_roll.is_finite() && crit_roll * 100.0 < rate;
    let base = js_round(c4_magic_raw_damage(m_atk, power, m_def));
    let dmg = if crit { base * 4.0 } else { base };
    (rate, crit, dmg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_chance_respects_bounds_and_context_modifiers() {
        let neutral = PositionContext {
            behind: false,
            front: true,
            night: false,
        };
        let side = PositionContext {
            behind: false,
            front: false,
            night: false,
        };
        let behind = PositionContext {
            behind: true,
            front: false,
            night: false,
        };
        // The exact roll from the C4 hot hit tie vector must land.
        assert_eq!(hit_chance(50.0, 50.0, neutral, 0.0), 0.9084615384615385);
        let base_80_100 = 0.5085375171909481;
        assert!((hit_chance(80.0, 100.0, neutral, 0.0) - base_80_100).abs() < 1e-12);
        assert!((hit_chance(80.0, 100.0, side, 0.0) - base_80_100 * 1.2).abs() < 1e-12);
        assert!((hit_chance(80.0, 100.0, behind, 0.0) - base_80_100 * 1.3).abs() < 1e-12);
        assert!((hit_chance(20.0, 20.0, neutral, 0.0) - 0.9084615384615383).abs() < 1e-12);
        assert!((hit_chance(200.0, 10.0, neutral, 0.0) - 0.98).abs() < 1e-12);
        assert!((hit_chance(1.0, 200.0, neutral, 0.0) - 0.30).abs() < 1e-12);

        // Height bonus uses dz = target_z - actor_z = -z_diff.
        assert!((hit_chance(20.0, 20.0, neutral, -100.0) - 0.9084615384615383).abs() < 1e-12);
        assert!((hit_chance(20.0, 20.0, neutral, 300.0) - 0.9084615384615383).abs() < 1e-12);
        assert!((hit_chance(20.0, 20.0, neutral, -300.0) - 0.45423076923076915).abs() < 1e-12);
        assert!((hit_chance(20.0, 20.0, neutral, 700.0) - 0.45423076923076915).abs() < 1e-12);
        assert!((hit_chance(20.0, 20.0, neutral, -501.0) - 0.30).abs() < 1e-12);
        assert!((hit_chance(20.0, 20.0, neutral, 1100.0) - 0.30).abs() < 1e-12);
        assert_eq!(hit_chance(1e308, 0.0, neutral, -501.0), 0.30);

        // C4 has no global night hit penalty in normal attacks.
        let night = PositionContext {
            behind: false,
            front: true,
            night: true,
        };
        assert!((hit_chance(80.0, 100.0, night, 0.0) - base_80_100).abs() < 1e-12);
    }

    #[test]
    fn melee_damage_crit_soulshot_and_spread_match_js_formulas() {
        // Non-crit, no soulshot, mean spread (variation = 0)
        let dmg = calc_melee_damage(8.0, 10.0, 39.0, false, false, 0.0, 1.0, 0.0, 0.5);
        assert!((dmg - (70.0 * 8.0 / 39.0)).abs() < 1e-12);

        // Positive control: crit doubles damage and soulshot doubles pAtk
        let crit_ss = calc_melee_damage(8.0, 10.0, 39.0, true, true, 0.0, 1.0, 0.0, 0.5);
        assert!((crit_ss - (2.0 * 70.0 * 16.0 / 39.0)).abs() < 1e-12);

        // C4 clamps pDef divisor floor to 1.0 in both calc_melee_damage and c4_calc_melee_damage.
        for pdef in [0.5, 0.0, -5.0, f64::NAN] {
            let raw = calc_melee_damage(50.0, 0.0, pdef, false, true, 0.0, 1.0, 0.0, 0.5);
            let c4 = c4_calc_melee_damage(50.0, 0.0, pdef, false, true, 0.0, 1.0, 0.0, 0.5);
            assert!((raw - 7000.0).abs() < 1e-9, "pdef={pdef} raw={raw}");
            assert!((c4 - 7000.0).abs() < 1e-9, "pdef={pdef} c4={c4}");
        }
    }

    #[test]
    fn attack_times_match_js_melee_and_bow_timings() {
        let melee = attack_times(413.0, false, 1500.0, 1.0);
        assert!((melee.cycle_ms - (470000.0 / 413.0)).abs() < 1e-9);
        assert!((melee.draw_ms - melee.cycle_ms * 0.644).abs() < 1e-9);

        let slow = attack_times(1.0, false, 1500.0, 1.0);
        assert_eq!(slow.cycle_ms, 2700.0);

        let bow = attack_times(345.0, true, 1500.0, 1.0);
        assert!((bow.draw_ms - 1500.0).abs() < 1e-9);
        assert!((bow.cycle_ms - 3000.0).abs() < 1e-9);
    }

    #[test]
    fn human_fighter_vs_gremlin_stats_and_resolve_hit_work() {
        let stats = compute_player_combat_stats(&PlayerGearInputs {
            level: 1,
            is_spellcaster: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 11,
            base_men: 25,
            tmpl_p_atk: 4.0,
            tmpl_m_atk: 6.0,
            tmpl_p_def: 80.0,
            tmpl_m_def: 41.0,
            tmpl_crit: 40.0,
            tmpl_atk_spd: 300.0,
            tmpl_walk_spd: 80,
            tmpl_run_spd: 115,
            tmpl_swim_spd: 50,
            weapon_equipped: true,
            weapon_kind: WeaponKind::Sword,
            weapon_p_atk: 6.0,
            weapon_p_atk_rnd: 10.0,
            weapon_m_atk: 5.0,
            weapon_atk_spd: 379.0,
            weapon_crit: 80.0,
            weapon_accur: 0.0,
            weapon_attack_range: 0.0,
            weapon_reuse_delay: 1500.0,
            head_p_def: None,
            chest_p_def: Some(33.0),
            pants_p_def: Some(20.0),
            full_armor_p_def: None,
            hands_p_def: None,
            feet_p_def: None,
            underwear_p_def: None,
            cloak_p_def: None,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            neck_m_def: None,
            ear_r_m_def: None,
            ear_l_m_def: None,
            ring_r_m_def: None,
            ring_l_m_def: None,
            armor_evasion: 0.0,
        });

        // STR 40 -> 1.19, Lv1 -> 0.90, Sword 6 -> round(6.426) = 6
        assert_eq!(stats.p_atk, 6.0);
        // DEX 30 -> 1.10, 115 * 1.10 = 126.5 -> 127
        assert_eq!(stats.run_speed, 127);
        assert_eq!(stats.attack_range, MELEE_ATTACK_RANGE);
        assert!(stats.atk_spd > 400);

        let attacker = MeleeAttacker {
            p_atk: stats.p_atk,
            p_atk_rnd: stats.p_atk_rnd,
            accur: stats.accur,
            crit_rate: stats.crit_rate,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            critical_anger: 0.0,
            bow: false,
            soulshot: false,
            soulshot_grade_flag: 0,
        };
        let gremlin = MeleeDefender {
            p_def: 39.0,
            evasion: npc_collective_evasion(1.0, 30, 0.0),
            shield_p_def: 0.0,
            shield_rate: 0.0,
            dex: 30,
            max_hp: 62.0,
            reflect_pct: 0.0,
        };

        let mut rng = CombatRng::new(42);
        let mut landed_hits = 0;
        let mut misses = 0;
        for _ in 0..50 {
            let res = resolve_melee_hit(
                &attacker,
                &gremlin,
                PositionContext {
                    behind: false,
                    front: true,
                    night: false,
                },
                0.0,
                true,
                1.0,
                &mut rng,
            );
            if res.landed {
                landed_hits += 1;
                assert!(res.damage > 0);
                assert_eq!(res.flags & HITFLAG_MISS, 0);
            } else {
                misses += 1;
                assert_eq!(res.damage, 0);
                assert_eq!(res.flags, HITFLAG_MISS);
            }
        }
        assert!(landed_hits > 25);
        assert!(misses > 0);
    }

    #[test]
    fn facing_behind_and_approach_coords_behave_accurately() {
        // Target at (0,0) facing +X (head = 0): 90-degree front/behind/side sectors.
        assert!(is_facing(0.0, 0.0, 0, 100.0, 0.0, 120.0));
        assert!(!is_behind_target(100.0, 0.0, 0.0, 0.0, 0));
        assert!(is_behind_target(-100.0, 0.0, 0.0, 0.0, 0));

        let r40 = 40.0_f64.to_radians();
        let r50 = 50.0_f64.to_radians();
        let p_back_40 = position_context(-100.0 * r40.cos(), 100.0 * r40.sin(), 0.0, 0.0, 0, false);
        assert!(p_back_40.behind && !p_back_40.front);
        let p_back_50 = position_context(-100.0 * r50.cos(), 100.0 * r50.sin(), 0.0, 0.0, 0, false);
        assert!(!p_back_50.behind && !p_back_50.front);
        let p_front_40 = position_context(100.0 * r40.cos(), 100.0 * r40.sin(), 0.0, 0.0, 0, false);
        assert!(p_front_40.front && !p_front_40.behind);
        let p_front_50 = position_context(100.0 * r50.cos(), 100.0 * r50.sin(), 0.0, 0.0, 0, false);
        assert!(!p_front_50.front && !p_front_50.behind);

        let stop = action_stop_coords(0.0, 0.0, -3104.0, 100.0, 0.0, -2948.0, 49.0, true);
        assert_eq!(stop, (51, 0, -3104));
        assert_eq!(movement_stop_radius(59.0), 49.0);
    }

    #[test]
    fn shield_block_and_reflection_split_positive_and_negative_controls() {
        let mut rng = CombatRng::new(99);
        let attacker = MeleeAttacker {
            p_atk: 100.0,
            p_atk_rnd: 0.0,
            accur: 200.0,
            crit_rate: 0.0,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            critical_anger: 0.0,
            bow: false,
            soulshot: false,
            soulshot_grade_flag: 0,
        };
        let shielded = MeleeDefender {
            p_def: 100.0,
            evasion: 0.0,
            shield_p_def: 50.0,
            shield_rate: 80.0,
            dex: 30,
            max_hp: 500.0,
            reflect_pct: 20.0,
        };
        // Facing = true -> shield can block and reflection applies
        let mut blocked = 0;
        let mut reflected_seen = false;
        for _ in 0..30 {
            let res = resolve_melee_hit(
                &attacker,
                &shielded,
                PositionContext::default(),
                0.0,
                true,
                1.0,
                &mut rng,
            );
            if res.shield > SHIELD_DEFENSE_FAILED {
                blocked += 1;
                assert_ne!(res.flags & HITFLAG_SHLD, 0);
            }
            if res.reflected > 0 {
                reflected_seen = true;
            }
        }
        assert!(blocked > 0);
        assert!(reflected_seen);

        // Negative control: facing = false -> shield never blocks
        for _ in 0..20 {
            let res = resolve_melee_hit(
                &attacker,
                &shielded,
                PositionContext::default(),
                0.0,
                false,
                1.0,
                &mut rng,
            );
            assert_eq!(res.shield, SHIELD_DEFENSE_FAILED);
            assert_eq!(res.flags & HITFLAG_SHLD, 0);
        }
    }

    #[test]
    fn magic_cast_time_reuse_mp_cost_and_damage_match_js() {
        // Human Mystic (WIT=20 -> castSpd=333) casting Wind Strike Lv1 (hitTime=4000, reuse=6000, power=12, mp=9)
        let cast_spd = calc_cast_spd(20);
        assert_eq!(cast_spd, 333.0);
        let hit_time = calc_skill_hit_time(4000.0, cast_spd, true, false, false);
        assert_eq!(hit_time.trunc() as i32, 3999);
        assert_eq!(calc_skill_reuse_ms(6000.0, cast_spd, false, 1.0, 1.0), 6000);
        assert_eq!(calc_skill_mp_cost(9.0, 1.0, 1.0), 9.0);

        // Positive control: Spiritshot reduces magic cast time to 70% floored; static keeps exact time
        let ss_hit = calc_skill_hit_time(4000.0, 333.0, true, true, false);
        assert_eq!(ss_hit, 2799.0);
        let fast_clamp = calc_skill_hit_time(500.0, 1000.0, true, false, false);
        assert_eq!(fast_clamp, 500.0);
        assert_eq!(calc_skill_hit_time(1200.0, 1000.0, true, true, true), 1200.0);

        // Magic damage positive & negative controls
        let base_dmg = calc_magic_damage(16.0, 12.0, 32.0, false, false, false);
        // 91 * sqrt(16) * 12 / 32 = 91 * 4 * 12 / 32 = 136.5
        assert!((base_dmg - 136.5).abs() < 1e-12);
        let bss_crit = calc_magic_damage(16.0, 12.0, 32.0, true, true, true);
        // 91 * sqrt(64) * 12 / 32 * 4 = 91 * 8 * 12 / 32 * 4 = 1092.0
        assert!((bss_crit - 1092.0).abs() < 1e-12);

        // Magic crit rate: armed WIT 20 -> 5 * 1.0 = 5.0; unarmed -> 5.0; high WIT/mul -> capped <= 300
        assert!((magic_critical_rate(1.0, 0.0, 20, true) - 5.0).abs() < 1e-12);
        assert_eq!(magic_critical_rate(100.0, 0.0, 30, true), 300.0);
    }

    #[test]
    fn resolve_magic_skill_hit_handles_resist_and_damage_controls() {
        let mut rng = CombatRng::new(123);
        let caster = MagicSkillAttacker {
            level: 1,
            m_atk: 16.0,
            m_crit_rate: 8.0,
            spiritshot: false,
            blessed_spiritshot: false,
        };
        let equal_mob = MagicSkillDefender {
            level: 1,
            m_def: 32.0,
        };
        // Equal level target lands cleanly
        let hit = resolve_magic_skill_hit(&caster, &equal_mob, 12.0, 0.0, 0.0, true, 1.0, &mut rng);
        assert!(!hit.resisted);
        assert!(hit.damage >= 136);

        // Negative control: very high-level mob resists at least once across rolls
        let boss = MagicSkillDefender {
            level: 50,
            m_def: 32.0,
        };
        let mut resisted_count = 0;
        for _ in 0..30 {
            let res = resolve_magic_skill_hit(&caster, &boss, 12.0, 1.0, 0.0, true, 1.0, &mut rng);
            if res.resisted {
                assert_eq!(res.damage, 0);
                assert!(!res.critical);
                resisted_count += 1;
            }
        }
        assert!(resisted_count > 10);
    }

    #[test]
    fn movement_multiplier_uses_clamped_collective_speed() {
        let input = PlayerGearInputs {
            level: 60,
            is_spellcaster: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 11,
            base_men: 25,
            tmpl_p_atk: 4.0,
            tmpl_m_atk: 6.0,
            tmpl_p_def: 80.0,
            tmpl_m_def: 41.0,
            tmpl_crit: 40.0,
            tmpl_atk_spd: 300.0,
            tmpl_walk_spd: 80,
            tmpl_run_spd: 115,
            tmpl_swim_spd: 50,
            weapon_equipped: false,
            weapon_kind: WeaponKind::Unarmed,
            weapon_p_atk: 0.0,
            weapon_p_atk_rnd: 0.0,
            weapon_m_atk: 0.0,
            weapon_atk_spd: 0.0,
            weapon_crit: 0.0,
            weapon_accur: 0.0,
            weapon_attack_range: 0.0,
            weapon_reuse_delay: 0.0,
            head_p_def: None,
            chest_p_def: None,
            pants_p_def: None,
            full_armor_p_def: None,
            hands_p_def: None,
            feet_p_def: None,
            underwear_p_def: None,
            cloak_p_def: None,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            neck_m_def: None,
            ear_r_m_def: None,
            ear_l_m_def: None,
            ring_r_m_def: None,
            ring_l_m_def: None,
            armor_evasion: 0.0,
        };
        // Wind Walk + Dash + Song of Wind style additive speed: DEX 30 -> 1.10,
        // 115 * 1.10 = 126.5 + 200 = 326.5; reference JS movementSpeed clamps to 250.
        let mut mods = EffectStatModifiers::default();
        mods.apply_stat("runSpdAdd", 200.0);
        let fast = compute_player_combat_stats_with_effects(&input, &mods);
        assert_eq!(fast.run_speed, 250);
        assert!((fast.run_speed_raw - 250.0).abs() < 1e-9);
        assert_eq!(fast.walk_speed, 250);
        assert!((fast.walk_speed_raw - 250.0).abs() < 1e-9);
        // Negative control: without the buff the raw value stays unrounded 126.5 / 88.0.
        let plain = compute_player_combat_stats(&input);
        assert_eq!(plain.run_speed, 127);
        assert!((plain.run_speed_raw - 126.5).abs() < 1e-9);
        assert!((plain.walk_speed_raw - 88.0).abs() < 1e-9);
    }

    #[test]
    fn player_combat_stats_expose_target_pvp_damage_modifier_snapshot() {
        let input = PlayerGearInputs {
            level: 60,
            is_spellcaster: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 11,
            base_men: 25,
            tmpl_p_atk: 4.0,
            tmpl_m_atk: 6.0,
            tmpl_p_def: 80.0,
            tmpl_m_def: 41.0,
            tmpl_crit: 40.0,
            tmpl_atk_spd: 300.0,
            tmpl_walk_spd: 80,
            tmpl_run_spd: 115,
            tmpl_swim_spd: 50,
            weapon_equipped: false,
            weapon_kind: WeaponKind::Unarmed,
            weapon_p_atk: 0.0,
            weapon_p_atk_rnd: 0.0,
            weapon_m_atk: 0.0,
            weapon_atk_spd: 0.0,
            weapon_crit: 0.0,
            weapon_accur: 0.0,
            weapon_attack_range: 0.0,
            weapon_reuse_delay: 0.0,
            head_p_def: None,
            chest_p_def: None,
            pants_p_def: None,
            full_armor_p_def: None,
            hands_p_def: None,
            feet_p_def: None,
            underwear_p_def: None,
            cloak_p_def: None,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            neck_m_def: None,
            ear_r_m_def: None,
            ear_l_m_def: None,
            ring_r_m_def: None,
            ring_l_m_def: None,
            armor_evasion: 0.0,
        };
        let plain = compute_player_combat_stats(&input);
        assert_eq!(plain.damage_modifiers, DamageModifierStats::default());

        let mut mods = EffectStatModifiers::default();
        mods.apply_stat("pAtkUndeadMul", 1.3);
        mods.apply_stat("pAtk-animals", 1.5);
        mods.apply_stat("daggerWpnVuln", 0.7);
        mods.apply_stat("pvpPhysDmg", 1.05);
        mods.apply_stat("pvpPhysSkillsDmg", 1.05);
        mods.apply_stat("pvpMagicalDmg", 1.05);
        mods.apply_stat("stunResist", 40.0);
        let stats = compute_player_combat_stats_with_effects(&input, &mods);
        assert!((stats.damage_modifiers.p_atk_undead_mul - 1.3).abs() < 1e-12);
        assert_eq!(stats.damage_modifiers.attacker_bonus_mul("pAtk-animals"), 1.5);
        assert_eq!(stats.damage_modifiers.target_vuln_mul("daggerWpnVuln"), 0.7);
        assert!((stats.damage_modifiers.pvp_damage_mul(PvpDamageKind::Melee) - 1.05).abs() < 1e-12);
        assert!((stats.damage_modifiers.pvp_damage_mul(PvpDamageKind::PhysicalSkill) - 1.05).abs() < 1e-12);
        assert!((stats.damage_modifiers.pvp_damage_mul(PvpDamageKind::Magic) - 1.05).abs() < 1e-12);
        // The resist key stays in the full stat accumulator; it is not part of
        // the target/PvP damage snapshot consumed here.
        assert_eq!(mods.stun_resist, 40.0);
    }
}

#[cfg(test)]
mod blow_tests {
    use super::*;

    fn close(actual: f64, expected: f64, message: &str) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "{message}: got {actual}, expected {expected}"
        );
    }

    #[test]
    fn blow_land_chance_matches_c4_formula() {
        // C4 positional ordering (behind 1.3 > side 1.1 > front 1.0) on flat ground (height_bonus 1.1).
        let behind = c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 1.0, 0.0, true, false, false);
        let side = c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 1.0, 0.0, false, false, false);
        let front = c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 1.0, 0.0, false, true, false);
        close(behind, 71.5, "behind DEX30");
        close(side, 60.5, "side DEX30");
        close(front, 55.0, "front DEX30");
        close(
            c4_blow_land_chance_with_mode(1.10, 50.0 / 1.1, 0.0, 0.0, 0.0, true, false, false),
            0.0,
            "casterBlowMult 0",
        );
        // C4 backstab mode caps front/side at 3% and rear at 100%, while non-backstab stays capped at 80%.
        close(
            c4_blow_land_chance_with_mode(1.25, 1.5, 40.0, 1.5, 0.0, false, true, true),
            3.0,
            "c4 backstab front capped 3%",
        );
        close(
            c4_blow_land_chance_with_mode(1.25, 1.5, 40.0, 1.5, 0.0, false, false, true),
            3.0,
            "c4 backstab side capped 3%",
        );
        close(
            c4_blow_land_chance_with_mode(1.25, 1.0, 7300.0, 1.5, 25.0, true, false, true),
            100.0,
            "c4 backstab behind capped 100%",
        );
        assert!(
            c4_blow_land_chance_with_mode(
                base_stat_mod(STAT_DEX, 45),
                85.0 / 1.1,
                0.0,
                1.3,
                0.0,
                true,
                false,
                true,
            ) > 80.0,
            "backstab behind exceeds 80% before 100% cap"
        );
        close(
            c4_blow_land_chance_with_mode(1.25, 1.0, 7300.0, 1.5, 25.0, true, false, false),
            80.0,
            "c4 general behind capped 80%",
        );
        assert!(
            c4_blow_land_chance_with_mode(1.25, 1.5, 40.0, 1.5, 0.0, false, true, false) > 3.0,
            "non-backstab blow keeps standard cap"
        );
        // Overflow product * 0.0 must never yield NaN.
        let inf_zero = c4_blow_land_chance_with_mode(1e200, 1e200, 0.0, 0.0, 0.0, true, false, false);
        assert!(inf_zero.is_finite() && inf_zero == 0.0, "Infinity * 0.0 guarded to 0.0, got {inf_zero}");
        // 3x shield block on blow skills (facing) and 0% from behind.
        let (p1, s1) = c4_shield_chances(20.0, 1.01, true, false);
        let (pb, sb) = c4_blow_shield_chances(20.0, 1.01, true, false);
        close(pb + sb, (p1 + s1) * 3.0, "blow shield 3x block rate");
        assert_eq!(c4_blow_roll_shield(20.0, 1.01, true, false, 0.50, 0.50), SHIELD_DEFENSE_SUCCEED);
        assert_eq!(c4_roll_shield(20.0, 1.01, true, false, 0.50, 0.50), SHIELD_DEFENSE_FAILED);
        assert_eq!(c4_blow_roll_shield(20.0, 1.01, false, false, 0.01, 0.50), SHIELD_DEFENSE_FAILED);
    }

    #[test]
    fn blow_lands_uses_strict_less_than_and_rejects_nan_rolls() {
        assert!(c4_blow_lands(1.01, 1.0, 7300.0, 1.0, 0.0, true, false, 0.7999));
        assert!(!c4_blow_lands(1.01, 1.0, 7300.0, 1.0, 0.0, true, false, 0.80));
        assert!(!c4_blow_lands(1.01, 1.0, 7300.0, 1.0, 0.0, true, false, f64::NAN));
        assert!(!c4_blow_lands(1.01, 1.0, 7300.0, 0.0, 0.0, true, false, 0.0));
    }

    #[test]
    fn blow_damage_matches_js_formula() {
        // (70 * ((pAtk * shot) + power) / pDef) + (pAtkRnd * roll)
        close(
            calc_blow_damage(100.0, 0.0, 50.0, 0.0, false, 1.0, 0.0, 0.0),
            140.0,
            "base",
        );
        close(
            calc_blow_damage(100.0, 20.0, 50.0, 0.0, false, 1.0, 0.0, 0.5),
            150.0,
            "weapon spread",
        );
        close(
            calc_blow_damage(100.0, 0.0, 50.0, 0.0, true, 1.0, 0.0, 0.0),
            280.0,
            "soulshot doubles pAtk",
        );
        close(
            calc_blow_damage(100.0, 0.0, 50.0, 0.0, false, 1.5, 0.0, 0.0),
            210.0,
            "critical damage multiplier",
        );
        // Critical Power / Vicious Stance add 6.5x the flat bonus before scaling:
        // 70 * (100 + 35 * 6.5) / 50 = 458.5.
        close(
            calc_blow_damage(100.0, 0.0, 50.0, 0.0, false, 1.0, 35.0, 0.0),
            458.5,
            "critical damage add",
        );
        // Mortal Blow lv6 (power 137), Dagger 10 (pAtk 5, pAtkRnd 5), Gremlin pDef 39.
        // 70 * (5 + 137) / 39 = 254.87179...
        let expected = 70.0 * (5.0 + 137.0) / 39.0;
        close(
            calc_blow_damage(5.0, 5.0, 39.0, 137.0, false, 1.0, 0.0, 0.0),
            expected,
            "Mortal Blow lv6 dagger",
        );
        // A zero/negative pDef is clamped to 1, as in Formulas.calcBlowDamage.
        close(
            calc_blow_damage(10.0, 0.0, 0.0, 0.0, false, 1.0, 0.0, 0.0),
            700.0,
            "pDef clamp",
        );
    }

    #[test]
    fn physical_skill_crit_rate_matches_js_formula() {
        // BaseCritRate 15 (Sonic Rage 345/Force Rage 346/Earthquake 347/Spoil Crush 348/Shock Blast 361/Armor Crush 362):
        // 15 * 10 * STR_mod(max(1, round(str))).
        close(physical_skill_crit_rate(15.0, 20.0), 88.5, "STR 20 -41%");
        close(physical_skill_crit_rate(15.0, 40.0), 180.0, "STR 40 +20%");
        close(physical_skill_crit_rate(15.0, 60.0), 364.5, "STR 60 +143%");
        close(physical_skill_crit_rate(15.0, 30.0), 126.0, "STR 30 -16%");
        close(physical_skill_crit_rate(15.0, 99.0), 1450.5, "STR 99 +867%");
        close(physical_skill_crit_rate(15.0, 1.0), 45.0, "STR 1 -70%");
        close(physical_skill_crit_rate(15.0, 20.6), 91.5, "STR rounds before table");
        close(physical_skill_crit_rate(15.0, -5.0), 45.0, "STR floors at 1");
        close(physical_skill_crit_rate(15.0, 0.0), 45.0, "STR 0 falls back to 1");
        close(physical_skill_crit_rate(0.0, 40.0), 0.0, "no base rate -> 0");
        close(physical_skill_crit_rate(-5.0, 40.0), 0.0, "negative base -> 0");
        assert_eq!(sa_proc_triggered(20.0, 0.19), Some(true));
        assert_eq!(sa_proc_triggered(20.0, 0.2), Some(false));
        assert_eq!(sa_proc_triggered(f64::NAN, 0.1), None);
        assert_eq!(sa_critical_drain_heal(500.0, 1000.0, 100.0, 19.0), Some(19.0));
        assert_eq!(sa_critical_drain_heal(500.0, 1000.0, 10.0, 19.0), Some(10.0));
        assert_eq!(sa_critical_drain_heal(990.0, 1000.0, 100.0, 19.0), Some(10.0));
        assert_eq!(sa_hp_drain_3pct(100.0), Some(3.0));
        assert_eq!(sa_hp_drain_3pct(0.0), Some(0.0));
        assert_eq!(critical_anger_proc(4681, 13.0), (248.0, 12.0, 1.0));
        assert_eq!(critical_anger_proc(4681, 12.0), (0.0, 0.0, 12.0));
        // Roll boundary: strict `rate > rng * 1000` (`Formulas.rollCritical`).
        assert!(roll_physical_skill_crit(15.0, 40.0, 0.1799));
        assert!(!roll_physical_skill_crit(15.0, 40.0, 0.18));
        assert!(!roll_physical_skill_crit(0.0, 40.0, 0.0));
        // Negative control: base 15 with a stronger STR raises the rate.
        assert!(physical_skill_crit_rate(15.0, 60.0) > physical_skill_crit_rate(15.0, 20.0));
    }

    #[test]
    fn magic_critical_rate_applies_multiplier_add_wit_and_cap() {
        // No weapon: WIT ignored, base 5.0 permille (0.5%) * multiplier + add, clamped 0..300.
        close(magic_critical_rate(1.0, 0.0, 20, false), 5.0, "unarmed base");
        close(magic_critical_rate(4.0, 0.0, 20, false), 20.0, "Wild Magic x4");
        close(magic_critical_rate(1.0, 10.0, 20, false), 15.0, "mCritRateAdd permille");
        close(magic_critical_rate(0.7, 0.0, 20, true), 3.5, "Curse of Abyss x0.7");
        // Armed: 5.0 * WIT_mod * multiplier + add (WIT 10 -> 0.61 -> 0.305% = 3.05 permille).
        close(magic_critical_rate(1.0, 0.0, 10, true), 3.05, "WIT 10 armed");
        close(magic_critical_rate(1.0, 0.0, 30, true), 8.15, "WIT 30 armed");
        close(magic_critical_rate(4.0, 0.0, 30, true), 32.6, "WIT 30 Wild Magic");
        close(magic_critical_rate(4.0, 10.0, 30, true), 42.6, "WIT 30 Wild Magic + add");
        close(magic_critical_rate(1.0, 0.0, 40, true), 13.25, "WIT 40 armed");
        close(magic_critical_rate(2.0, 0.0, 99, true), 300.0, "WIT 99 x2 cap 300");
        close(magic_critical_rate(100.0, 0.0, 30, true), 300.0, "multiplier cap 300");
        close(magic_critical_rate(1.0, -100.0, 20, true), 0.0, "add clamp 0");
    }

    #[test]
    fn critical_anger_matches_weapon_and_hp_gate() {
        close(critical_anger_add(CRITICAL_ANGER_WEAPON_SELF_ID, 13.0), 248.0, "4681 hp 13");
        close(critical_anger_add(CRITICAL_ANGER_WEAPON_SELF_ID, 12.0), 0.0, "4681 hp 12");
        close(critical_anger_add(CRITICAL_ANGER_WEAPON_SELF_ID, 12.001), 248.0, "4681 hp above 12");
        close(critical_anger_add(4682, 500.0), 0.0, "other SA weapon");
        close(critical_anger_add(2369, 500.0), 0.0, "plain sword");
        close(critical_anger_add(CRITICAL_ANGER_WEAPON_SELF_ID, f64::NAN), 0.0, "NaN hp");
    }

    #[test]
    fn resolve_melee_hit_uses_crit_modifiers_and_critical_anger() {
        let defender = MeleeDefender {
            p_def: 50.0,
            evasion: 0.0,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            dex: 30,
            max_hp: 500.0,
            reflect_pct: 0.0,
        };
        let base_attacker = MeleeAttacker {
            p_atk: 100.0,
            p_atk_rnd: 0.0,
            accur: 200.0,
            crit_rate: 500.0,
            crit_damage_mul: 1.5,
            crit_damage_add: 100.0,
            critical_anger: 0.0,
            bow: false,
            soulshot: false,
            soulshot_grade_flag: 0,
        };
        let mut with_anger = base_attacker;
        with_anger.critical_anger = critical_anger_add(CRITICAL_ANGER_WEAPON_SELF_ID, 100.0);
        // Find a deterministic seed whose first draw lands and whose crit roll succeeds.
        let mut checked = 0;
        for seed in 1..5000u64 {
            let mut rng = CombatRng::new(seed);
            let out = resolve_melee_hit(
                &with_anger,
                &defender,
                PositionContext {
                    behind: false,
                    front: true,
                    night: false,
                },
                0.0,
                true,
                1.0,
                &mut rng,
            );
            if !(out.landed && out.critical) {
                continue;
            }
            let mut r = CombatRng::new(seed);
            let _hit = r.next_f64();
            let _perfect = r.next_f64();
            let _block = r.next_f64();
            let crit = roll_critical(with_anger.crit_rate, r.next_f64());
            let spread = r.next_f64();
            assert!(crit);
            let expected = js_round(calc_melee_damage(
                with_anger.p_atk,
                with_anger.p_atk_rnd,
                defender.p_def,
                true,
                false,
                0.0,
                with_anger.crit_damage_mul,
                with_anger.crit_damage_add + with_anger.critical_anger,
                spread,
            ))
            .max(0.0) as i32;
            let expected_no_anger = js_round(calc_melee_damage(
                base_attacker.p_atk,
                base_attacker.p_atk_rnd,
                defender.p_def,
                true,
                false,
                0.0,
                base_attacker.crit_damage_mul,
                base_attacker.crit_damage_add,
                spread,
            ))
            .max(0.0) as i32;
            assert_eq!(out.damage, expected, "seed {seed} crit damage with all mods");
            assert!(out.flags & HITFLAG_CRIT != 0);
            assert!(expected > expected_no_anger, "Critical Anger must raise a crit");
            checked += 1;
            break;
        }
        assert_eq!(checked, 1, "expected a deterministic crit seed");
    }

    #[test]
    fn resolve_melee_hit_shield_succeed_applies_anger_and_perfect_block_suppresses_it() {
        let attacker = MeleeAttacker {
            p_atk: 100.0,
            p_atk_rnd: 0.0,
            accur: 200.0,
            crit_rate: 500.0,
            crit_damage_mul: 1.0,
            crit_damage_add: 0.0,
            critical_anger: critical_anger_add(CRITICAL_ANGER_WEAPON_SELF_ID, 100.0),
            bow: false,
            soulshot: false,
            soulshot_grade_flag: 0,
        };
        let defender = MeleeDefender {
            p_def: 50.0,
            evasion: 0.0,
            shield_p_def: 20.0,
            shield_rate: 80.0,
            dex: 30,
            max_hp: 500.0,
            reflect_pct: 0.0,
        };
        let context = PositionContext {
            behind: false,
            front: true,
            night: false,
        };
        let mut found_succeed = false;
        let mut found_perfect = false;
        for seed in 1..20_000u64 {
            let mut rng = CombatRng::new(seed);
            let out = resolve_melee_hit(&attacker, &defender, context, 0.0, true, 1.0, &mut rng);
            if !(out.landed && out.critical) {
                continue;
            }
            if out.shield == SHIELD_DEFENSE_SUCCEED && !found_succeed {
                let mut r = CombatRng::new(seed);
                let _hit = r.next_f64();
                let _block = r.next_f64();
                let _perfect = r.next_f64();
                let _crit = r.next_f64();
                let spread = r.next_f64();
                let guarded_p_def = defender.p_def + defender.shield_p_def;
                let expected = js_round(calc_melee_damage(
                    attacker.p_atk,
                    attacker.p_atk_rnd,
                    guarded_p_def,
                    true,
                    false,
                    0.0,
                    attacker.crit_damage_mul,
                    attacker.crit_damage_add + attacker.critical_anger,
                    spread,
                ))
                .max(0.0) as i32;
                assert_eq!(
                    out.damage, expected,
                    "shield-succeed crit must include Critical Anger 248 (guarded pDef)"
                );
                let no_anger = js_round(calc_melee_damage(
                    attacker.p_atk,
                    attacker.p_atk_rnd,
                    guarded_p_def,
                    true,
                    false,
                    0.0,
                    attacker.crit_damage_mul,
                    attacker.crit_damage_add,
                    spread,
                ))
                .max(0.0) as i32;
                assert!(out.damage > no_anger, "anger must raise a shield-succeed crit");
                assert_ne!(out.flags & HITFLAG_SHLD, 0);
                found_succeed = true;
            }
            if out.shield == SHIELD_DEFENSE_PERFECT_BLOCK && !found_perfect {
                assert_eq!(
                    out.damage, 1,
                    "perfect block returns 1 even with Critical Anger equipped"
                );
                assert_ne!(out.flags & HITFLAG_SHLD, 0);
                let mut no_anger_attacker = attacker;
                no_anger_attacker.critical_anger = 0.0;
                let mut rng2 = CombatRng::new(seed);
                let out2 = resolve_melee_hit(
                    &no_anger_attacker,
                    &defender,
                    context,
                    0.0,
                    true,
                    1.0,
                    &mut rng2,
                );
                assert_eq!(out2.shield, SHIELD_DEFENSE_PERFECT_BLOCK);
                assert_eq!(out2.damage, 1, "anger is suppressed on perfect block");
                found_perfect = true;
            }
            if found_succeed && found_perfect {
                break;
            }
        }
        assert!(found_succeed, "expected a shield-succeed crit seed");
        assert!(found_perfect, "expected a perfect-block crit seed");
    }

    #[test]
    fn roll_shield_use_enforces_block_first_order_and_bow_range_adds_long_shot() {
        // Block miss must fail even when roll_perfect = 0.0 (or 0.99).
        assert_eq!(roll_shield_use(20.0, 30, true, false, 0.0, 0.50), SHIELD_DEFENSE_FAILED);
        assert_eq!(roll_shield_use(20.0, 30, true, false, 0.99, 0.99), SHIELD_DEFENSE_FAILED);
        // Block hit + low roll_perfect yields perfect block (2% * dex_mod(30) = 2.2%).
        assert_eq!(
            roll_shield_use(20.0, 30, true, false, 0.01, 0.05),
            SHIELD_DEFENSE_PERFECT_BLOCK
        );
        // Block hit + higher roll_perfect yields ordinary succeed.
        assert_eq!(
            roll_shield_use(20.0, 30, true, false, 0.10, 0.05),
            SHIELD_DEFENSE_SUCCEED
        );
        // Long Shot (pAtkRangeAdd) extends explicit bow range (500 + 400 = 900) without affecting melee.
        assert_eq!(normal_attack_range(500.0, WeaponKind::Bow, 400.0), 900.0);
        assert_eq!(normal_attack_range(40.0, WeaponKind::Sword, 400.0), 40.0);
    }

    #[test]
    fn position_context_passes_night_to_hit_chance() {
        // Target at (100,0) facing +X; attacker at (200,0) is in front.
        let day = position_context(200.0, 0.0, 100.0, 0.0, 0, false);
        let night = position_context(200.0, 0.0, 100.0, 0.0, 0, true);
        assert!(!day.night);
        assert!(night.night);
        close(hit_chance(20.0, 20.0, day, 0.0), 0.9084615384615383, "day neutral hit");
        close(hit_chance(20.0, 20.0, night, 0.0), 0.9084615384615383, "no global night hit penalty");
        close(c4_blow_crit_chance_pct(1.01, 45.0), 0.4545, "blow crit pct");
        assert!(c4_blow_crit_rolls(1.01, 45.0, 0.004));
        assert!(!c4_blow_crit_rolls(1.01, 45.0, 0.005));
        assert!(!c4_blow_crit_rolls(1.01, 45.0, f64::NAN));

        close(cast_break_chance_pct(1.0, 100.0, 20, 20, 24, 1.0, 0.0), 5.0, "cast break below threshold");
        close(cast_break_chance_pct(100.0, 500.0, 40, 40, 20, 1.0, 0.0), 40.0, "cast break 20% hp");
        close(cast_break_chance_pct(100.0, 500.0, 40, 40, 20, 1.0, -20.0), 32.0, "cast break cancel_add -20");
        close(cast_break_chance_pct(100.0, 500.0, 40, 40, 20, 0.5, 0.0), 20.0, "cast break cancel_mul 0.5");
        close(cast_break_chance_pct(500.0, 500.0, 40, 40, 20, 1.0, 0.0), 98.0, "cast break cap 98");
        close(cast_break_chance_pct(1.0, 100.0, 20, 30, 24, 1.0, 0.0), 2.0, "cast break over threshold low ratio");
        close(cast_break_chance_pct(100.0, 0.0, 40, 40, 20, 1.0, 0.0), 0.0, "cast break zero max_hp");
        close(cast_break_chance_pct(0.0, 1000.0, 40, 40, 20, 1.0, 0.0), 0.0, "cast break zero dmg");
        close(cast_break_chance_pct(-15.0, 1000.0, 40, 40, 20, 1.0, 0.0), 0.0, "cast break negative dmg");
        close(cast_break_chance_pct(10.0, 500.0, 40, 50, 0, 1.0, -50.0), 0.0, "cast break negative effective dmg clamped");
        close(cast_break_chance_pct(f64::NAN, 500.0, 40, 40, 20, 1.0, 0.0), 0.0, "cast break nan dmg");
        assert!(cast_break_rolls(100.0, 500.0, 40, 40, 20, 1.0, 0.0, 0.3999));
        assert!(cast_break_rolls(100.0, 500.0, 40, 40, 20, 1.0, 0.0, 0.0));
        assert!(!cast_break_rolls(100.0, 500.0, 40, 40, 20, 1.0, 0.0, 0.40));
        assert!(!cast_break_rolls(100.0, 500.0, 40, 40, 20, 1.0, 0.0, -0.1));
        assert!(!cast_break_rolls(100.0, 0.0, 40, 40, 20, 1.0, 0.0, -0.1));
        assert!(!cast_break_rolls(100.0, 0.0, 40, 40, 20, 1.0, 0.0, 0.0));
        assert!(!cast_break_rolls(100.0, 500.0, 40, 40, 20, 1.0, 0.0, f64::NAN));

        assert!(attack_angle_facing(180.0, 0.0));
        assert!(!attack_angle_facing(180.0, 100.0));
        assert!(attack_angle_facing(120.0, 0.0));
        assert!(!attack_angle_facing(120.0, 180.0));
        assert!(attack_angle_facing(45.0, 22.5));
        assert!(attack_angle_facing(120.0, 420.0));
        assert!(attack_angle_facing(180.0, -270.0));
        assert!(attack_angle_facing(0.0, 360.0));
        assert!(!attack_angle_facing(-10.0, 0.0));

        assert_eq!(combat_point_heal(50.0, 20.0, 100.0), 70.0);
        assert_eq!(combat_point_heal(150.0, 90.0, 100.0), 100.0);
        assert_eq!(combat_point_damage(100.0, 1000.0, 10.0), 0.0);
        assert_eq!(combat_point_damage(100.0, 1000.0, 0.0), 100.0);
        let (avg, bal) = balance_life(&[(1, 100.0, 200.0, true), (2, 10.0, 100.0, true)]);
        close(avg, 0.3, "balance avg");
        assert_eq!(bal, vec![(1, 60.0), (2, 30.0)]);
        let (avg_dead, bal_dead) = balance_life(&[
            (1, 200.0, 200.0, true),
            (2, 0.0, 100.0, false),
            (3, 50.0, 0.0, true),
        ]);
        close(avg_dead, 1.0, "balance dead excluded");
        assert_eq!(bal_dead, vec![(1, 200.0), (2, 0.0), (3, 50.0)]);
        assert_eq!(balance_life(&[(1, 1.0, 3.0, true), (2, 0.0, 3.0, true)]).1, vec![(1, 0.0), (2, 0.0)]);
        assert_eq!(balance_life(&[]).0, 0.0);

        assert_eq!(mana_recharge_amount(100.0, 0.0, 40, 45), 100.0);
        assert_eq!(mana_recharge_amount(100.0, 0.0, 40, 46), 70.0);
        assert_eq!(mana_recharge_amount(100.0, 20.0, 40, 50), 60.0);
        assert_eq!(mana_recharge_amount(-50.0, 0.0, 40, 50), 0.0);
        assert_eq!(mana_recharge_amount(100.0, 0.0, 40, 60), 0.0);
        assert_eq!(mana_heal_percent(100.0, 2.5), 3.0);
        assert_eq!(mana_heal_amount(100.0, 450.0, 500.0), 500.0);
    }

    #[test]
    fn calc_critical_and_with_mods_apply_floor_and_cap() {
        let base = calc_critical(30, 80.0);
        close(calc_critical_with_mods(30, 80.0, 1.0, 0.0), base, "identity");
        close(calc_critical(80, 400.0), f64::from(MAX_CRIT_RATE), "calc_critical hard cap 500");
        close(calc_critical(30, -10.0), 0.0, "calc_critical negative floor");
        close(calc_critical(30, f64::NAN), 0.0, "calc_critical NaN");
        close(
            calc_critical_with_mods(80, 400.0, 0.5, 0.0),
            base_stat_mod(STAT_DEX, 80) * 400.0 * 0.5,
            "debuff applies before cap",
        );
        close(calc_critical_with_mods(30, 80.0, 1.5, 50.0), 182.0, "focus mul+add");
        close(calc_critical_with_mods(20, 80.0, 1.0, -500.0), 0.0, "floor at 0");
        close(
            calc_critical_with_mods(99, 500.0, 2.0, 100.0),
            f64::from(MAX_CRIT_RATE),
            "cap at MAX_CRIT_RATE",
        );
        close(calc_critical_with_mods(30, f64::NAN, 1.0, 0.0), 0.0, "NaN returns 0");
        close(calc_critical_with_mods(30, 80.0, f64::INFINITY, 0.0), 0.0, "Inf returns 0");
    }

    #[test]
    fn c4_additive_melee_reflection_guards_and_math() {
        assert_eq!(c4_additive_melee_reflection(100, 20.0, true), (100, 0));
        assert_eq!(c4_additive_melee_reflection(0, 20.0, false), (0, 0));
        assert_eq!(c4_additive_melee_reflection(-15, 20.0, false), (-15, 0));
        assert_eq!(c4_additive_melee_reflection(100, 0.0, false), (100, 0));
        assert_eq!(c4_additive_melee_reflection(100, -10.0, false), (100, 0));
        assert_eq!(c4_additive_melee_reflection(100, f64::NAN, false), (100, 0));
        assert_eq!(c4_additive_melee_reflection(100, f64::INFINITY, false), (100, 0));
        assert_eq!(c4_additive_melee_reflection(105, 20.0, false), (105, 21));
        assert_eq!(c4_additive_melee_reflection(99, 10.0, false), (99, 9));
        assert_eq!(c4_additive_melee_reflection(100, 150.0, false), (100, 100));
    }

    #[test]
    fn magic_distance_damage_factor_scales_from_1_to_0_3_floor() {
        close(magic_distance_damage_factor(0.0, 700.0), 1.0, "point blank");
        close(magic_distance_damage_factor(-50.0, 700.0), 1.0, "negative dist");
        close(magic_distance_damage_factor(350.05, 700.0), 0.65, "half range");
        close(magic_distance_damage_factor(700.1, 700.0), 0.3, "full range");
        close(magic_distance_damage_factor(2000.0, 700.0), 0.3, "beyond range floor");
        close(magic_distance_damage_factor(100.0, 0.0), 1.0, "zero range fallback");
        close(magic_distance_damage_factor(f64::NAN, 700.0), 1.0, "nan dist fallback");
    }

    #[test]
    fn area_damage_mods_do_not_mix_into_fall_add_or_fall_mul() {
        let input = PlayerGearInputs {
            level: 1,
            is_spellcaster: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 11,
            base_men: 25,
            tmpl_p_atk: 4.0,
            tmpl_m_atk: 6.0,
            tmpl_p_def: 80.0,
            tmpl_m_def: 41.0,
            tmpl_crit: 40.0,
            tmpl_atk_spd: 300.0,
            tmpl_walk_spd: 80,
            tmpl_run_spd: 115,
            tmpl_swim_spd: 50,
            weapon_equipped: false,
            weapon_kind: WeaponKind::Unarmed,
            weapon_p_atk: 0.0,
            weapon_p_atk_rnd: 0.0,
            weapon_m_atk: 0.0,
            weapon_atk_spd: 300.0,
            weapon_crit: 0.0,
            weapon_accur: 0.0,
            weapon_attack_range: 0.0,
            weapon_reuse_delay: 0.0,
            head_p_def: None,
            chest_p_def: None,
            pants_p_def: None,
            full_armor_p_def: None,
            hands_p_def: None,
            feet_p_def: None,
            underwear_p_def: None,
            cloak_p_def: None,
            shield_p_def: 0.0,
            shield_rate: 0.0,
            neck_m_def: None,
            ear_r_m_def: None,
            ear_l_m_def: None,
            ring_r_m_def: None,
            ring_l_m_def: None,
            armor_evasion: 0.0,
        };
        let mut mods = EffectStatModifiers::default();
        mods.apply_stat("fallAdd", -60.0);
        mods.apply_stat("fallMul", 0.5);
        mods.apply_stat("areaDamageDiff", -30.0);
        mods.apply_stat("areaDamageMul", 0.6);
        let stats = compute_player_combat_stats_with_effects(&input, &mods);
        close(stats.fall_add, -60.0, "fall_add stays separate from areaDamageDiff");
        close(stats.fall_mul, 0.5, "fall_mul stays separate from areaDamageMul");
        close(apply_area_damage_mod(100.0, mods.area_damage_mul, mods.area_damage_diff), 30.0, "mul before diff");
    }

    #[test]
    fn physical_attack_hp_link_multiplier_matches_c4_curve() {
        let close = |actual: f64, expected: f64, label: &str| {
            assert!((actual - expected).abs() < 1e-12, "{label}: got {actual}, want {expected}");
        };
        close(physical_attack_hp_link_multiplier(1000.0, 1000.0), 0.0, "100% HP");
        close(physical_attack_hp_link_multiplier(900.0, 1000.0), 0.0, "90% HP");
        close(physical_attack_hp_link_multiplier(400.0, 1000.0), 1.0, "40% HP");
        close(physical_attack_hp_link_multiplier(100.0, 1000.0), 1.6, "10% HP");
        close(physical_attack_hp_link_multiplier(0.0, 1000.0), 1.8, "0% HP");
        close(physical_attack_hp_link_multiplier(500.0, 0.0), 0.0, "zero max HP");
        close(physical_attack_hp_link_multiplier(f64::NAN, 1000.0), 0.0, "NaN HP");
    }
}
