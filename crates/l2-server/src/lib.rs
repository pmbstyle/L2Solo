#![forbid(unsafe_code)]
//! Standalone Lineage 2 Chronicle 4 pure-Rust server binary (`l2-server`).
//!
//! Wires `l2-c4-protocol`, `l2-net-tokio`, `rusqlite`, `l2-world-data`,
//! `l2-sim-clock`, `l2-spatial-core`, and `l2-hot-world-core` into a single
//! crash-recoverable LoginServer + GameServer runtime with zero unsafe code.

pub mod auth_server;
pub mod config;
pub mod data_loader;
pub mod game_server;
pub mod json;
pub mod observer;
pub mod persistence;
pub mod rsa_raw;
pub mod server;
pub mod warehouse_limits;

pub use config::{CliOverrides, ServerConfig};
pub use server::{ServerError, ServerRuntime, ServerStartSummary};
