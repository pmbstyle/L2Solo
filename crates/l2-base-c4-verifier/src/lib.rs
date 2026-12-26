#![forbid(unsafe_code)]
//! Unified Layer 1 (Base C4 Game, 0 bots) verifier crate.
//!
//! Provides deterministic checks across all 4 pillars of Base C4 verification,
//! a reusable isolated zero-bot `ServerHarness`, and a typed `C4WireClient`
//! built directly over `l2-c4-protocol` with zero bot-crate dependencies.

pub mod c4_checks;
pub mod c4_map;
pub mod checker;
pub mod ci_guard;
pub mod cli;
pub mod f64_parity_probe;
pub mod oracles;
pub mod perf;
pub mod registry;
pub mod repo_checks;
pub mod report;
pub mod selftest;
pub mod server_harness;
pub mod smokes;
pub mod strict;
pub mod wire_client;
