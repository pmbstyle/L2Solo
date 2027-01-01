#![forbid(unsafe_code)]

//! Pure-safe, zero-dependency bot AI planning, combat/rest/danger policy,
//! spot routing, dialogue/chatter policy, and PvP/clan decision engines.

pub mod arrival;
pub mod combat_policy;
pub mod dialogue_policy;
pub mod gear_planner;
pub mod pvp_clan_policy;
pub mod spot_routing;
pub mod tools;
