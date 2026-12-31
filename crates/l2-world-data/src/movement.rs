//! C4 `ValidatePosition` movement gates, fall damage and underground snap rules.
//!
//! Pure-safe port of the pre-cutover `Network/Request/ValidatePosition.js`
//! guards at commit `b7df731ac2c00d773611f4e354ed4615398aa414`:
//!
//! * immobile reports (`!EffectRestrictions.canMove`, dead, seated or in a
//!   private store; the player weight-penalty Lv4 `immobile` effect is a
//!   `canMove` input in JS) never update the position and only emit a
//!   `StopMove` when the report moved more than 16 XY / 64 Z units;
//! * a report that is still inside the 10 s fall cooldown is ignored;
//! * fall damage uses `height = previousZ - nextZ`, applies only when
//!   `height > 333` and the actor's region has geodata, computes
//!   `floor(max(0, height * maxHp / 1000 + fallAdd) * fallMul)`, clamps HP at 1
//!   (`max(1, hp - min(damage, hp - 1))`), sends SystemMessage 296 when damage
//!   is positive (even at 1 HP) and starts the 10 s cooldown;
//! * underground snap raises a target below the geodata floor back to the
//!   floor when the floor is more than 100 below the target and at most 100
//!   below the previous Z, after the flying/water/boat/vehicle/geodata/water-zone
//!   guard.
//!
//! Native hot-server integration: the immobile + cooldown gates are wired in
//! `movement.rs`; fall damage and underground snap need a hot-path geodata and
//! water-zone model (the hot server currently has neither, so `has_geodata` is
//! false and JS also skips the fall). The exact rational fall model is proved in
//! `C4Spec.Movement`; f64 rounding and the runtime stat plumbing stay
//! oracle-tested (`oracle-vectors/movement-validate-fall.json`).
//!
//! Non-finite fall inputs are sanitized rather than propagated as JavaScript
//! IEEE infinities: non-finite `maxHp`/`currentHp` map to `0` (matching
//! `Number(x) || 0` for `NaN`, and deliberately clamping `±Infinity`), and a
//! non-finite `fallAdd`/`fallMul` yields zero damage and no SystemMessage
//! (matching JS `NaN` propagation; JS `+Infinity` would produce a non-integer
//! `Infinity` damage/SystemMessage that this integer contract cannot
//! represent). A qualifying drop still starts the 10 s cooldown. Unit tests pin
//! the `NaN` vs `±Infinity` mapping.

/// `ValidatePosition.FALL_HEIGHT`: minimum Z drop that counts as a fall.
pub const FALL_HEIGHT: i32 = 333;
/// `ValidatePosition.FALL_THROUGH_TOLERANCE`: geodata floor snap tolerance.
pub const FALL_THROUGH_TOLERANCE: i32 = 100;
/// `ValidatePosition.FALLING_VALIDATION_DELAY_MS`: fall cooldown after a drop.
pub const FALLING_VALIDATION_DELAY_MS: u64 = 10_000;
/// `ValidatePosition.IMMOBILE_XY_TOLERANCE`: immobile report XY tolerance.
pub const IMMOBILE_XY_TOLERANCE: f64 = 16.0;
/// `ValidatePosition.IMMOBILE_Z_TOLERANCE`: immobile report Z tolerance.
pub const IMMOBILE_Z_TOLERANCE: f64 = 64.0;
/// Native `ValidatePosition` / `StopMove` squared 3-D acceptance tolerance (`512^2`).
pub const STOP_MOVE_TOLERANCE_SQ: f64 = 512.0 * 512.0;
/// Pre-cutover JS `StopMove` handler never overwrote server coordinates from the client packet.
pub const JS_STOP_MOVE_UPDATES_POSITION: bool = false;

/// Computes the 16-bit Lineage 2 heading (`0..=65535`) for displacement `(dx, dy)`.
/// Keeps `fallback` unchanged when inputs are non-finite or both components are zero.
#[inline]
pub fn compute_l2_heading(dx: f64, dy: f64, fallback: i32) -> i32 {
    if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
        return fallback;
    }
    let radians = dy.atan2(dx);
    let raw = (radians * 32768.0 / std::f64::consts::PI).round() as i32;
    raw & 0xFFFF
}

/// Squared 3-D Euclidean distance between two integer world coordinates.
#[inline]
pub fn dist_sq_3d(from: Coords, to: Coords) -> f64 {
    let dx = f64::from(to.0) - f64::from(from.0);
    let dy = f64::from(to.1) - f64::from(from.1);
    let dz = f64::from(to.2) - f64::from(from.2);
    dx * dx + dy * dy + dz * dz
}

/// Returns `(accepted_within_512, dist_sq)` for a `StopMove` / `ValidatePosition` report.
#[inline]
pub fn stop_move_tolerance_check(from: Coords, reported: Coords) -> (bool, f64) {
    let dist_sq = dist_sq_3d(from, reported);
    (dist_sq <= STOP_MOVE_TOLERANCE_SQ, dist_sq)
}

/// World coordinates `(x, y, z)`.
pub type Coords = (i32, i32, i32);

/// Inputs to the `ValidatePosition` admission gate.
///
/// `effects_can_move` is `EffectRestrictions.canMove` without the fake-death
/// branch: false for disabled/rooted/immobile effects. `weight_penalty_immobile`
/// is the player weight-penalty Lv4 `immobile` effect (JS adds `immobile: true`
/// for non-bot actors) or an equivalent native weight-penalty guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatePositionGates {
    pub teleport_pending: bool,
    pub dead: bool,
    pub fake_dead: bool,
    pub effects_can_move: bool,
    pub seated: bool,
    pub private_store: bool,
    pub weight_penalty_immobile: bool,
    pub falling_until_ms: u64,
    pub flying: bool,
}

impl Default for ValidatePositionGates {
    fn default() -> Self {
        Self {
            teleport_pending: false,
            dead: false,
            fake_dead: false,
            effects_can_move: true,
            seated: false,
            private_store: false,
            weight_penalty_immobile: false,
            falling_until_ms: 0,
            flying: false,
        }
    }
}

/// Outcome of the `ValidatePosition` admission gate (`consume` pre-checks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidatePositionDecision {
    /// A teleport transition is pending: ignore the report silently.
    IgnoreTeleportPending,
    /// Immobile actor: ignore the report; send `StopMove` only beyond tolerance.
    Immobile { send_stop: bool },
    /// Inside the fall cooldown: ignore normal reports (snap still runs in JS).
    FallingCooldown,
    /// The report may continue to the native tolerance/position-update step.
    Accept,
}

impl ValidatePositionDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::IgnoreTeleportPending => "ignore_teleport_pending",
            Self::Immobile { .. } => "immobile",
            Self::FallingCooldown => "falling_cooldown",
            Self::Accept => "accept",
        }
    }
}

/// `EffectRestrictions.canMove` complement plus dead/seated/private-store and
/// the player weight-penalty Lv4 `immobile` effect.
pub fn is_immobile(gates: &ValidatePositionGates) -> bool {
    gates.dead
        || gates.fake_dead
        || !gates.effects_can_move
        || gates.seated
        || gates.private_store
        || gates.weight_penalty_immobile
}

/// Whether an ignored immobile report must be answered with `StopMove`:
/// `Math.hypot(dx, dy) > 16 || |dz| > 64`.
pub fn immobile_stop_needed(from: Coords, to: Coords) -> bool {
    let dx = f64::from(to.0) - f64::from(from.0);
    let dy = f64::from(to.1) - f64::from(from.1);
    let dz = f64::from(to.2) - f64::from(from.2);
    dx.hypot(dy) > IMMOBILE_XY_TOLERANCE || dz.abs() > IMMOBILE_Z_TOLERANCE
}

/// `ValidatePosition.consume` admission gate in JS order: teleport pending,
/// immobile, fall cooldown. Barriers, transitions and underground snap are not
/// part of this pure gate (see the module docs and gap report).
pub fn validate_position_decision(
    gates: &ValidatePositionGates,
    from: Coords,
    to: Coords,
    now_ms: u64,
) -> ValidatePositionDecision {
    if gates.teleport_pending {
        return ValidatePositionDecision::IgnoreTeleportPending;
    }
    if is_immobile(gates) {
        return ValidatePositionDecision::Immobile {
            send_stop: immobile_stop_needed(from, to),
        };
    }
    if gates.falling_until_ms > now_ms && !gates.flying {
        return ValidatePositionDecision::FallingCooldown;
    }
    ValidatePositionDecision::Accept
}

/// Inputs to `isFalling` / the C4 fall-damage rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FallInput {
    pub previous_z: i32,
    pub next_z: i32,
    pub max_hp: f64,
    pub current_hp: f64,
    pub fall_add: f64,
    pub fall_mul: f64,
    pub has_geodata: bool,
    pub dead: bool,
    pub flying: bool,
    pub falling_until_ms: u64,
    pub now_ms: u64,
}

/// Outcome of `isFalling`: `Inactive` (dead/flying/short drop/no geodata),
/// `Cooldown` (already inside the fall cooldown; JS returns true), or `Fall`
/// with the computed damage/HP/SystemMessage 296/cooldown deadline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FallOutcome {
    Inactive,
    Cooldown,
    Fall {
        damage: i64,
        hp_after: f64,
        system_message_296: bool,
        cooldown_until_ms: u64,
    },
}

impl FallOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::Cooldown => "cooldown",
            Self::Fall { .. } => "fall",
        }
    }
}

fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// C4 fall damage (`ValidatePosition.isFalling`).
///
/// `height = previousZ - nextZ`; no fall when `height <= 333`, the actor is
/// dead/flying, the region has no geodata, or the fall cooldown is active.
/// `baseDamage = height * maxHp / 1000`;
/// `damage = floor(max(0, baseDamage + fallAdd) * fallMul)`; HP becomes
/// `max(1, currentHp - min(damage, currentHp - 1))` when damage is positive and
/// current HP is above 1; SystemMessage 296 carries `damage` whenever damage is
/// positive (also at 1 HP); the 10 s cooldown starts on any qualifying drop
/// (even when the computed damage is zero).
///
/// Non-finite inputs are sanitized: non-finite `maxHp`/`currentHp` -> `0`
/// (`Number(x) || 0` parity for `NaN`; `±Infinity` is clamped) and non-finite
/// `fallAdd`/`fallMul` -> no positive damage/no SystemMessage (`NaN` parity;
/// JS `+Infinity` would be a non-integer `Infinity` result). The cooldown is
/// still set.
pub fn evaluate_fall(input: &FallInput) -> FallOutcome {
    evaluate_fall_with_area_damage(input, 1.0, 0.0)
}

/// Evaluates C4 fall damage with separate `p_area_damage` modifiers (`mul`, `diff`)
/// applied after `fall_add`/`fall_mul`: `floor(max(0, base_with_fall * mul + diff))`.
pub fn evaluate_fall_with_area_damage(
    input: &FallInput,
    area_damage_mul: f64,
    area_damage_diff: f64,
) -> FallOutcome {
    if input.dead || input.flying {
        return FallOutcome::Inactive;
    }
    if input.falling_until_ms > input.now_ms {
        return FallOutcome::Cooldown;
    }
    let height = f64::from(input.previous_z) - f64::from(input.next_z);
    if height <= f64::from(FALL_HEIGHT) || !input.has_geodata {
        return FallOutcome::Inactive;
    }
    let max_hp = finite_or_zero(input.max_hp);
    let current_hp = finite_or_zero(input.current_hp);
    let base_damage = height * max_hp / 1000.0;
    // Non-finite fallAdd/fallMul values mirror JS `NaN` propagation: no
    // positive damage and no SystemMessage, while the 10 s cooldown still
    // starts on the qualifying drop.
    let scaled = if input.fall_add.is_finite() && input.fall_mul.is_finite() {
        let with_fall = (base_damage + input.fall_add).max(0.0) * input.fall_mul;
        let mul = if area_damage_mul.is_finite() { area_damage_mul } else { 1.0 };
        let diff = if area_damage_diff.is_finite() { area_damage_diff } else { 0.0 };
        (with_fall * mul + diff).max(0.0)
    } else {
        f64::NAN
    };
    let damage = if scaled.is_finite() && scaled > 0.0 {
        scaled.floor().min(i64::MAX as f64) as i64
    } else {
        0
    };
    let hp_after = if damage > 0 && current_hp > 1.0 {
        (current_hp - (damage as f64).min(current_hp - 1.0)).max(1.0)
    } else {
        current_hp
    };
    FallOutcome::Fall {
        damage,
        hp_after,
        system_message_296: damage > 0,
        cooldown_until_ms: input.now_ms.saturating_add(FALLING_VALIDATION_DELAY_MS),
    }
}

/// `ValidatePosition.canCheckUnderground`: flying/water/boat/vehicle/geodata/
/// water-zone guard before the underground snap.
pub fn can_check_underground(
    flying: bool,
    state_water: bool,
    has_boat: bool,
    vehicle_id: i32,
    has_geodata: bool,
    in_water_zone: bool,
) -> bool {
    !flying && !state_water && !has_boat && vehicle_id <= 0 && has_geodata && !in_water_zone
}

/// Outcome of `ValidatePosition.snapUnderground`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndergroundSnapOutcome {
    /// `canCheckUnderground` was false; continue the normal report flow.
    NotApplicable,
    /// The target is not more than 100 below the floor, or the floor is more
    /// than 100 above the previous Z (roof/overhang); continue normally.
    NoSnap,
    /// A snap was computed but `movementAdmitted` refused it: abort automation,
    /// send `StopMove` and handle the report (no position update).
    Blocked { corrected_z: i32 },
    /// Snap the actor to `corrected_z`, optionally apply fall damage with the
    /// corrected Z, update the position and send `ValidateLocation`.
    Snapped { corrected_z: i32 },
}

impl UndergroundSnapOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotApplicable => "not_applicable",
            Self::NoSnap => "no_snap",
            Self::Blocked { .. } => "blocked",
            Self::Snapped { .. } => "snapped",
        }
    }

    pub fn corrected_z(self) -> Option<i32> {
        match self {
            Self::Blocked { corrected_z } | Self::Snapped { corrected_z } => Some(corrected_z),
            Self::NotApplicable | Self::NoSnap => None,
        }
    }
}

/// `ValidatePosition.snapUnderground` decision: a target below the geodata
/// floor is snapped to the floor when `floorZ - targetZ > 100` and
/// `floorZ - previousZ <= 100` (never up onto roofs/overhangs).
pub fn underground_snap(
    can_check: bool,
    previous_z: i32,
    target_z: i32,
    floor_z: i32,
    movement_admitted: bool,
) -> UndergroundSnapOutcome {
    if !can_check {
        return UndergroundSnapOutcome::NotApplicable;
    }
    if target_z >= previous_z {
        return UndergroundSnapOutcome::NoSnap;
    }
    let below_target = i64::from(floor_z) - i64::from(target_z);
    if below_target <= i64::from(FALL_THROUGH_TOLERANCE) {
        return UndergroundSnapOutcome::NoSnap;
    }
    let above_previous = i64::from(floor_z) - i64::from(previous_z);
    if above_previous > i64::from(FALL_THROUGH_TOLERANCE) {
        return UndergroundSnapOutcome::NoSnap;
    }
    if !movement_admitted {
        return UndergroundSnapOutcome::Blocked {
            corrected_z: floor_z,
        };
    }
    UndergroundSnapOutcome::Snapped {
        corrected_z: floor_z,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gates_with(update: impl FnOnce(&mut ValidatePositionGates)) -> ValidatePositionGates {
        let mut gates = ValidatePositionGates::default();
        update(&mut gates);
        gates
    }

    #[test]
    fn mobile_report_is_accepted_and_gates_follow_js_order() {
        let gates = ValidatePositionGates::default();
        assert_eq!(
            validate_position_decision(&gates, (0, 0, 0), (100, 0, 0), 1_000),
            ValidatePositionDecision::Accept
        );
        // Teleport pending wins over every other state.
        let gates = gates_with(|g| {
            g.teleport_pending = true;
            g.dead = true;
            g.seated = true;
        });
        assert_eq!(
            validate_position_decision(&gates, (0, 0, 0), (999, 0, 0), 1_000),
            ValidatePositionDecision::IgnoreTeleportPending
        );
        // Every immobile source ignores the report and only stops beyond tolerance.
        for update in [
            (|g: &mut ValidatePositionGates| g.dead = true) as fn(&mut ValidatePositionGates),
            |g| g.fake_dead = true,
            |g| g.effects_can_move = false,
            |g| g.seated = true,
            |g| g.private_store = true,
            |g| g.weight_penalty_immobile = true,
        ] {
            let gates = gates_with(update);
            assert!(is_immobile(&gates));
            assert_eq!(
                validate_position_decision(&gates, (0, 0, 0), (16, 0, 64), 1_000),
                ValidatePositionDecision::Immobile { send_stop: false }
            );
            assert_eq!(
                validate_position_decision(&gates, (0, 0, 0), (17, 0, 0), 1_000),
                ValidatePositionDecision::Immobile { send_stop: true }
            );
            assert_eq!(
                validate_position_decision(&gates, (0, 0, 0), (0, 0, 65), 1_000),
                ValidatePositionDecision::Immobile { send_stop: true }
            );
            assert_eq!(
                validate_position_decision(&gates, (0, 0, 0), (0, 0, -65), 1_000),
                ValidatePositionDecision::Immobile { send_stop: true }
            );
        }
    }

    #[test]
    fn immobile_tolerance_uses_hypot_for_xy_and_abs_for_z() {
        let origin = (1_000, -2_000, -3_000);
        assert!(!immobile_stop_needed(origin, (1_016, -2_000, -3_000)));
        assert!(immobile_stop_needed(origin, (1_017, -2_000, -3_000)));
        assert!(!immobile_stop_needed(origin, (1_012, -1_990, -3_000))); // hypot 15.62
        assert!(immobile_stop_needed(origin, (1_012, -1_989, -3_000))); // hypot 16.28
        assert!(!immobile_stop_needed(origin, (1_000, -2_000, -2_936)));
        assert!(immobile_stop_needed(origin, (1_000, -2_000, -2_935)));
        assert!(immobile_stop_needed(origin, (1_000, -2_000, -3_065)));
    }

    #[test]
    fn falling_cooldown_ignores_reports_unless_flying() {
        let gates = gates_with(|g| g.falling_until_ms = 11_000);
        assert_eq!(
            validate_position_decision(&gates, (0, 0, 0), (100, 0, 0), 10_000),
            ValidatePositionDecision::FallingCooldown
        );
        // The cooldown is strictly greater-than (`fallingUntil > now`).
        assert_eq!(
            validate_position_decision(&gates, (0, 0, 0), (100, 0, 0), 11_000),
            ValidatePositionDecision::Accept
        );
        let flying = gates_with(|g| {
            g.falling_until_ms = 11_000;
            g.flying = true;
        });
        assert_eq!(
            validate_position_decision(&flying, (0, 0, 0), (100, 0, 0), 10_000),
            ValidatePositionDecision::Accept
        );
    }

    fn fall(previous_z: i32, next_z: i32, max_hp: f64, current_hp: f64) -> FallOutcome {
        evaluate_fall(&FallInput {
            previous_z,
            next_z,
            max_hp,
            current_hp,
            fall_add: 0.0,
            fall_mul: 1.0,
            has_geodata: true,
            dead: false,
            flying: false,
            falling_until_ms: 0,
            now_ms: 1_000,
        })
    }

    #[test]
    fn fall_height_threshold_is_333_and_requires_geodata() {
        assert_eq!(fall(333, 0, 1_000.0, 1_000.0), FallOutcome::Inactive);
        assert_eq!(
            fall(334, 0, 1_000.0, 1_000.0),
            FallOutcome::Fall {
                damage: 334,
                hp_after: 666.0,
                system_message_296: true,
                cooldown_until_ms: 11_000,
            }
        );
        assert_eq!(
            evaluate_fall(&FallInput {
                previous_z: 2_000,
                next_z: 0,
                max_hp: 1_000.0,
                current_hp: 1_000.0,
                fall_add: 0.0,
                fall_mul: 1.0,
                has_geodata: false,
                dead: false,
                flying: false,
                falling_until_ms: 0,
                now_ms: 1_000,
            }),
            FallOutcome::Inactive
        );
    }

    #[test]
    fn fall_damage_formula_applies_add_mul_floor_and_hp_floor() {
        // base = 1000 * 1000 / 1000 = 1000; HP clamps at 1.
        assert_eq!(
            fall(1_000, 0, 1_000.0, 1_000.0),
            FallOutcome::Fall {
                damage: 1_000,
                hp_after: 1.0,
                system_message_296: true,
                cooldown_until_ms: 11_000,
            }
        );
        // 334 * 333 / 1000 = 111.222 -> floor 111; at 1 HP the message still fires.
        assert_eq!(
            fall(334, 0, 333.0, 1.0),
            FallOutcome::Fall {
                damage: 111,
                hp_after: 1.0,
                system_message_296: true,
                cooldown_until_ms: 11_000,
            }
        );
        // fallAdd + fallMul: floor(max(0, 334 + 100) * 2) = 868.
        assert_eq!(
            evaluate_fall(&FallInput {
                previous_z: 334,
                next_z: 0,
                max_hp: 1_000.0,
                current_hp: 1_000.0,
                fall_add: 100.0,
                fall_mul: 2.0,
                has_geodata: true,
                dead: false,
                flying: false,
                falling_until_ms: 0,
                now_ms: 1_000,
            }),
            FallOutcome::Fall {
                damage: 868,
                hp_after: 132.0,
                system_message_296: true,
                cooldown_until_ms: 11_000,
            }
        );
        // Negative add clamps the base damage at zero; the cooldown still starts.
        assert_eq!(
            evaluate_fall(&FallInput {
                previous_z: 334,
                next_z: 0,
                max_hp: 1_000.0,
                current_hp: 500.0,
                fall_add: -5_000.0,
                fall_mul: 1.0,
                has_geodata: true,
                dead: false,
                flying: false,
                falling_until_ms: 0,
                now_ms: 1_000,
            }),
            FallOutcome::Fall {
                damage: 0,
                hp_after: 500.0,
                system_message_296: false,
                cooldown_until_ms: 11_000,
            }
        );
        // A zero multiplier zeroes the damage but still starts the cooldown.
        assert_eq!(
            evaluate_fall(&FallInput {
                previous_z: 1_000,
                next_z: 0,
                max_hp: 1_000.0,
                current_hp: 1_000.0,
                fall_add: 0.0,
                fall_mul: 0.0,
                has_geodata: true,
                dead: false,
                flying: false,
                falling_until_ms: 0,
                now_ms: 1_000,
            }),
            FallOutcome::Fall {
                damage: 0,
                hp_after: 1_000.0,
                system_message_296: false,
                cooldown_until_ms: 11_000,
            }
        );
        // A non-finite multiplier mirrors JS NaN: no positive damage and no
        // SystemMessage, but the 10 s cooldown still starts.
        assert_eq!(
            evaluate_fall(&FallInput {
                previous_z: 1_000,
                next_z: 0,
                max_hp: 1_000.0,
                current_hp: 1_000.0,
                fall_add: 0.0,
                fall_mul: f64::NAN,
                has_geodata: true,
                dead: false,
                flying: false,
                falling_until_ms: 0,
                now_ms: 1_000,
            }),
            FallOutcome::Fall {
                damage: 0,
                hp_after: 1_000.0,
                system_message_296: false,
                cooldown_until_ms: 11_000,
            }
        );
        // Current HP 0 is not raised; the positive damage still reports 296.
        assert_eq!(
            fall(1_000, 0, 1_000.0, 0.0),
            FallOutcome::Fall {
                damage: 1_000,
                hp_after: 0.0,
                system_message_296: true,
                cooldown_until_ms: 11_000,
            }
        );
    }

    #[test]
    fn fall_cooldown_and_dead_or_flying_are_inactive() {
        let input = FallInput {
            previous_z: 1_000,
            next_z: 0,
            max_hp: 1_000.0,
            current_hp: 1_000.0,
            fall_add: 0.0,
            fall_mul: 1.0,
            has_geodata: true,
            dead: true,
            flying: false,
            falling_until_ms: 0,
            now_ms: 1_000,
        };
        assert_eq!(evaluate_fall(&input), FallOutcome::Inactive);
        assert_eq!(
            evaluate_fall(&FallInput {
                dead: false,
                flying: true,
                ..input
            }),
            FallOutcome::Inactive
        );
        assert_eq!(
            evaluate_fall(&FallInput {
                dead: false,
                flying: false,
                falling_until_ms: 11_000,
                ..input
            }),
            FallOutcome::Cooldown
        );
    }

    #[test]
    fn non_finite_fall_stats_follow_documented_sanitization() {
        let input = |max_hp, current_hp, fall_add, fall_mul| FallInput {
            previous_z: 1_000,
            next_z: 0,
            max_hp,
            current_hp,
            fall_add,
            fall_mul,
            has_geodata: true,
            dead: false,
            flying: false,
            falling_until_ms: 0,
            now_ms: 1_000,
        };
        let no_damage = FallOutcome::Fall {
            damage: 0,
            hp_after: 1_000.0,
            system_message_296: false,
            cooldown_until_ms: 11_000,
        };
        // maxHp NaN and ±Infinity all sanitize to 0 (`Number(x) || 0` for NaN;
        // ±Infinity is deliberately clamped), so no damage is dealt.
        assert_eq!(
            evaluate_fall(&input(f64::NAN, 1_000.0, 0.0, 1.0)),
            no_damage
        );
        assert_eq!(
            evaluate_fall(&input(f64::INFINITY, 1_000.0, 0.0, 1.0)),
            no_damage
        );
        assert_eq!(
            evaluate_fall(&input(f64::NEG_INFINITY, 1_000.0, 0.0, 1.0)),
            no_damage
        );
        // NaN and ±Infinity fallAdd/fallMul sanitize to no positive damage
        // (JS NaN parity; JS +Infinity is out of the integer contract).
        assert_eq!(
            evaluate_fall(&input(1_000.0, 1_000.0, f64::NAN, 1.0)),
            no_damage
        );
        assert_eq!(
            evaluate_fall(&input(1_000.0, 1_000.0, f64::INFINITY, 1.0)),
            no_damage
        );
        assert_eq!(
            evaluate_fall(&input(1_000.0, 1_000.0, f64::NEG_INFINITY, 1.0)),
            no_damage
        );
        assert_eq!(
            evaluate_fall(&input(1_000.0, 1_000.0, 0.0, f64::NAN)),
            no_damage
        );
        assert_eq!(
            evaluate_fall(&input(1_000.0, 1_000.0, 0.0, f64::INFINITY)),
            no_damage
        );
        assert_eq!(
            evaluate_fall(&input(1_000.0, 1_000.0, 0.0, f64::NEG_INFINITY)),
            no_damage
        );
        // currentHp NaN mirrors `Number(currentHp) || 0`: the fall damage and
        // SystemMessage 296 still apply, HP stays 0 (never raised).
        assert_eq!(
            evaluate_fall(&input(1_000.0, f64::NAN, 0.0, 1.0)),
            FallOutcome::Fall {
                damage: 1_000,
                hp_after: 0.0,
                system_message_296: true,
                cooldown_until_ms: 11_000,
            }
        );
        // currentHp +Infinity is sanitized to 0 too (documented divergence: JS
        // would keep Infinity); the damage and SystemMessage are unchanged.
        assert_eq!(
            evaluate_fall(&input(1_000.0, f64::INFINITY, 0.0, 1.0)),
            FallOutcome::Fall {
                damage: 1_000,
                hp_after: 0.0,
                system_message_296: true,
                cooldown_until_ms: 11_000,
            }
        );
    }

    #[test]
    fn evaluate_fall_with_area_damage_applies_mul_before_diff() {
        // Drop of 500 on 200 max_hp -> base_damage = 100.0.
        // p_area_damage: 100.0 * 0.6 - 30.0 = 30.0 (NOT (100 - 30) * 0.6 = 42.0).
        let input = FallInput {
            previous_z: 0,
            next_z: -500,
            max_hp: 200.0,
            current_hp: 200.0,
            fall_add: 0.0,
            fall_mul: 1.0,
            has_geodata: true,
            dead: false,
            flying: false,
            falling_until_ms: 0,
            now_ms: 1_000,
        };
        assert_eq!(
            evaluate_fall_with_area_damage(&input, 0.6, -30.0),
            FallOutcome::Fall {
                damage: 30,
                hp_after: 170.0,
                system_message_296: true,
                cooldown_until_ms: 1_000 + FALLING_VALIDATION_DELAY_MS,
            }
        );
        assert_eq!(
            evaluate_fall_with_area_damage(&input, f64::NAN, f64::INFINITY),
            FallOutcome::Fall {
                damage: 100,
                hp_after: 100.0,
                system_message_296: true,
                cooldown_until_ms: 1_000 + FALLING_VALIDATION_DELAY_MS,
            }
        );
    }

    #[test]
    fn underground_snap_boundaries_and_water_guard() {
        assert!(can_check_underground(false, false, false, 0, true, false));
        assert!(!can_check_underground(true, false, false, 0, true, false));
        assert!(!can_check_underground(false, true, false, 0, true, false));
        assert!(!can_check_underground(false, false, true, 0, true, false));
        assert!(!can_check_underground(false, false, false, 1, true, false));
        assert!(!can_check_underground(false, false, false, 0, false, false));
        assert!(!can_check_underground(false, false, false, 0, true, true));
        // floor - target must exceed 100; floor - previous must not exceed 100.
        assert_eq!(
            underground_snap(true, 0, -300, -200, true),
            UndergroundSnapOutcome::NoSnap
        );
        assert_eq!(
            underground_snap(true, 0, -301, -200, true),
            UndergroundSnapOutcome::Snapped { corrected_z: -200 }
        );
        assert_eq!(
            underground_snap(true, 0, -501, -400, true),
            UndergroundSnapOutcome::Snapped { corrected_z: -400 }
        );
        // Floor 101 above the previous Z is a roof/overhang: do not snap up.
        assert_eq!(
            underground_snap(true, 0, -500, 101, true),
            UndergroundSnapOutcome::NoSnap
        );
        assert_eq!(
            underground_snap(true, 0, 50, 200, true),
            UndergroundSnapOutcome::NoSnap
        );
        assert_eq!(
            underground_snap(true, 0, -501, -400, false),
            UndergroundSnapOutcome::Blocked { corrected_z: -400 }
        );
        assert_eq!(
            underground_snap(false, 0, -500, -400, true),
            UndergroundSnapOutcome::NotApplicable
        );
    }

    #[test]
    fn heading_and_stop_move_tolerance_match_native_c4_rules() {
        assert_eq!(compute_l2_heading(1.0, 0.0, 0), 0);
        assert_eq!(compute_l2_heading(0.0, 1.0, 0), 16384);
        assert_eq!(compute_l2_heading(-1.0, 0.0, 0), 32768);
        assert_eq!(compute_l2_heading(0.0, -1.0, 0), 49152);
        assert_eq!(compute_l2_heading(0.0, 0.0, 1234), 1234);
        assert_eq!(compute_l2_heading(f64::NAN, 1.0, 1234), 1234);
        assert_eq!(compute_l2_heading(1.0, f64::INFINITY, 1234), 1234);
        assert_eq!(compute_l2_heading(f64::NEG_INFINITY, 0.0, 1234), 1234);

        assert_eq!(stop_move_tolerance_check((0, 0, 0), (512, 0, 0)), (true, 262_144.0));
        assert_eq!(stop_move_tolerance_check((0, 0, 0), (513, 0, 0)), (false, 263_169.0));
        assert_eq!(stop_move_tolerance_check((0, 0, 0), (362, 362, 0)), (true, 262_088.0));
        assert_eq!(stop_move_tolerance_check((0, 0, 0), (363, 363, 0)), (false, 263_538.0));
    }

    #[test]
    fn player_move_destination_matches_c4_geodata_and_bypass_rules() {
        let base = PlayerMoveDestInput {
            from_x: 0,
            from_y: 0,
            from_z: -3200,
            to_x: 100,
            to_y: 0,
            dst_z: -3200.0,
            size: 0.0,
            has_geo_from: true,
            has_geo_to: true,
            start_cell_z: -3200,
            end_cell_z: -3180,
            can_walk_straight: true,
            flying: false,
            state_water: false,
            in_water: false,
            boat: false,
            boat_id: 0,
        };
        assert_eq!(resolve_player_move_destination(&base), (100, 0, -3180));
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput {
                size: 23.7,
                end_cell_z: -3177,
                ..base
            }),
            (100, 0, -3177)
        );
        // Bypass flags keep destination Z.
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { flying: true, ..base }),
            (100, 0, -3200)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { state_water: true, ..base }),
            (100, 0, -3200)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { in_water: true, ..base }),
            (100, 0, -3200)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { boat: true, ..base }),
            (100, 0, -3200)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { boat_id: 42, ..base }),
            (100, 0, -3200)
        );
        // Distance 9900 vs 9901.
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { to_x: 9900, ..base }),
            (9900, 0, -3180)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { to_x: 9901, ..base }),
            (9901, 0, -3200)
        );
        // Missing geodata / not straight walkable.
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { has_geo_from: false, ..base }),
            (100, 0, -3200)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { has_geo_to: false, ..base }),
            (100, 0, -3200)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { can_walk_straight: false, ..base }),
            (100, 0, -3200)
        );
        // Height tolerance ±64 vs ±65.
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { start_cell_z: -3136, ..base }),
            (100, 0, -3180)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { start_cell_z: -3135, ..base }),
            (100, 0, -3200)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { end_cell_z: -3136, ..base }),
            (100, 0, -3136)
        );
        assert_eq!(
            resolve_player_move_destination(&PlayerMoveDestInput { end_cell_z: -3135, ..base }),
            (100, 0, -3200)
        );
    }
}

/// Maximum 2-D travel distance (world units) allowed for geodata destination snapping.
pub const PLAYER_MOVE_GEO_MAX_DISTANCE: f64 = 9900.0;

/// Maximum vertical delta between player Z and cell Z allowed for destination snapping.
pub const PLAYER_MOVE_GEO_MAX_Z_DIFF: i32 = 64;

/// Inputs for `resolve_player_move_destination` (`movement.player_destination`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerMoveDestInput {
    pub from_x: i32,
    pub from_y: i32,
    pub from_z: i32,
    pub to_x: i32,
    pub to_y: i32,
    pub dst_z: f64,
    pub size: f64,
    pub has_geo_from: bool,
    pub has_geo_to: bool,
    pub start_cell_z: i32,
    pub end_cell_z: i32,
    pub can_walk_straight: bool,
    pub flying: bool,
    pub state_water: bool,
    pub in_water: bool,
    pub boat: bool,
    pub boat_id: i64,
}

/// Resolves a player's requested move destination `(loc_x, loc_y, loc_z)` using
/// the C4 geodata snap and bypass rules (`movement.player_destination`).
pub fn resolve_player_move_destination(input: &PlayerMoveDestInput) -> (i32, i32, i32) {
    let raw_z = input.dst_z + input.size;
    let to_z0 = if raw_z.is_finite() {
        raw_z.trunc().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        input.from_z
    };
    let unchanged = (input.to_x, input.to_y, to_z0);
    if input.flying || input.state_water || input.in_water || input.boat || input.boat_id != 0 {
        return unchanged;
    }
    let dist = (f64::from(input.to_x) - f64::from(input.from_x))
        .hypot(f64::from(input.to_y) - f64::from(input.from_y));
    if !dist.is_finite() || dist > PLAYER_MOVE_GEO_MAX_DISTANCE {
        return unchanged;
    }
    if !input.has_geo_from || !input.has_geo_to {
        return unchanged;
    }
    let max_dz = i64::from(PLAYER_MOVE_GEO_MAX_Z_DIFF);
    if (i64::from(input.start_cell_z) - i64::from(input.from_z)).abs() > max_dz
        || (i64::from(input.end_cell_z) - i64::from(to_z0)).abs() > max_dz
    {
        return unchanged;
    }
    if input.end_cell_z == to_z0 || !input.can_walk_straight {
        return unchanged;
    }
    (input.to_x, input.to_y, input.end_cell_z)
}
