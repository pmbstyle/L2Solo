#![forbid(unsafe_code)]

//! Pure-safe Rust deterministic spot evaluation and town waypoint engine for L2Solo.
//!
//! Zero external crates and zero `napi-rs` coupling — builds directly on top of
//! `l2-c4-rules-core` and `l2-matchup-core` in-process (zero FFI hops between crates):
//! - `spot_eval`: deterministic expected-value single-fight simulator (no RNG),
//!   exact analytical `stacks/h` via `1 - exp(-lambda * H)` across arbitrary drop/spoil
//!   rates, and bounded dense-storage `SpotEvalCache`.
//! - `town_ways`: flat-buffer town-to-spot waypoint & service-route engine matching
//!   `TownWays.js` routing invariants (hairpin progress, spawn-spur start priority,
//!   town NPC inbound/outbound spurs, and nearest service-route joins).

pub mod spot_eval;
pub mod town_ways;

pub use spot_eval::*;
pub use town_ways::*;
