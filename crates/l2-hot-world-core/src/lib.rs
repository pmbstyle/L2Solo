#![forbid(unsafe_code)]

//! Pure-safe, zero-external-dependency Rust hot-world simulation core for L2Solo.
//!
//! Architecture:
//! - `multi_rate`: `MultiRateScheduler` (`BASE_HZ = 32`, `BASE_DT_US = 31_250` = exact
//!   `2^-5` s in both integers and IEEE-754 floats) with power-of-two periods
//!   `[1, 2, 4, 8, 16, 32]` (`32 / 16 / 8 / 4 / 2 / 1 Hz`), 1-cycle bitmask due checks,
//!   zero LCM phase collisions, and distance-hysteresis LOD tier assignment.
//! - `aosoa`: 64-byte aligned `AoSoA-16` (`ActorBlock16`) dense hot-actor/NPC storage
//!   with O(1) swap-remove `SlotMap`, separate `actor_grid` / `npc_grid` `SpatialGrid2D`
//!   indexes, vectorizable vitals regen and movement interpolation, coarse-grained C4
//!   aggro sweep, batch LOD evaluation, and cache-isolated `FlowField25D` siege steering.

pub mod aggro_rules;
pub mod aosoa;
pub mod arena;
pub mod multi_rate;
pub mod npc_ai;

pub use aggro_rules::*;
pub use aosoa::*;
pub use arena::{
    arena_duel_transition, arena_manager_heal_allowed, arena_prepare_timeout_fires,
    can_choose_arena_buff_mode, can_use_arena_manager, evaluate_arena_combat_isolation,
    evaluate_arena_duel_death, is_arena_buff_eligible, try_select_arena_duel, ArenaBuffInput,
    ArenaDeathOutcome, ArenaDuelAction, ArenaDuelState, ArenaInteractionInput,
    ARENA_MANAGER_MAX_DISTANCE, ARENA_OCCUPIED_REFUSAL, ARENA_PREPARE_TIMEOUT_MS,
};
pub use multi_rate::*;
pub use npc_ai::{
    compute_wander_destination, decide_npc_combat_action, is_npc_wander_eligible,
    npc_attack_timed_out, npc_in_attack_range, npc_is_away_from_home, npc_should_forget_target,
    npc_should_forget_target_3d, raid_healer_should_heal, should_wander_this_tick,
    NpcCombatLoopInput, WanderEligibilityInput, NPC_ATTACK_TIMEOUT_MS, NPC_CHASE_GIVEUP_RANGE,
    NPC_CHASE_MAX_Z_DIFF, NPC_COMBAT_START_DELAY_MS, WANDER_AWAY_THRESHOLD, WANDER_DRIFT_RANGE,
    WANDER_MAX_ACTIVE_WALKS, WANDER_MAX_GEO_CHECKS, WANDER_TERRITORY_RADIUS, WANDER_WALK_RATE,
};
