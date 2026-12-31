#![forbid(unsafe_code)]

//! Pure-safe, zero-dependency Lineage 2 Chronicle 4 quest engine and definitions.
//!
//! Architecture:
//! - Every quest handler (`on_talk`, `on_event`, `on_kill`, `on_abort`) is a pure
//!   deterministic state transition given an immutable `ActorContext` snapshot,
//!   name resolver, and caller-provided `FnMut() -> f64` RNG callback.
//! - Transitions return compact, typed effect descriptors (`QuestStepSpec`, HTML,
//!   sound cue) so a single thin N-API call executes the full quest decision while
//!   the host executes atomic database transactions (`QuestStep.apply`).
//! - Zero external crates, zero `napi` dependency, `#![forbid(unsafe_code)]`.

pub mod beast_farm;
pub mod beginner_defs;
pub mod beginner_reward;
pub mod class_transfer_marks;
pub mod declarative;
pub mod forest_watch;
pub mod json;
pub mod low_level_defs;
pub mod mid_quest;
pub mod recipe_contract;
pub mod recipe_quests_a;
pub mod recipe_quests_s;
pub mod registry;
pub mod runtime_rules;
pub mod scripted;
pub mod second_prof;
pub mod soul_crystal;
pub mod third_profession;
