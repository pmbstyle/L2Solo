#![forbid(unsafe_code)]
//! Pure-safe, zero-dependency AFK trade board, buy-interest curve,
//! board rules, and trade-meeting anchor core for L2Solo.

pub mod board_index;
pub mod board_rules;
pub mod buy_interest;
pub mod conservation;
pub mod fnv1a;
pub mod meeting_anchor;
