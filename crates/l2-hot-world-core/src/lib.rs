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
pub mod multi_rate;

pub use aggro_rules::*;
pub use aosoa::*;
pub use multi_rate::*;
