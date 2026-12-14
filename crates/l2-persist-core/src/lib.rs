#![forbid(unsafe_code)]

//! Pure-safe, zero-external-dependency Rust persistence engine for L2Solo.
//!
//! Provides non-blocking crash-safe world persistence with zero external C or FFI
//! dependencies (100% portable across `linux-x64`, `win32-x64`, and `darwin-arm64`):
//! - `crc32`: IEEE 802.3 CRC32 streaming & one-shot checksums.
//! - `codec`: deterministic little-endian binary framing for WAL batches and
//!   chunked snapshots with strict bounds checking and torn-tail tolerance.
//! - `cow_store`: `ChunkedCowState` (256 bots/chunk `Arc<BotChunk>`), cumulative
//!   incremental delta snapshots, `O_APPEND` group-commit WAL with sticky
//!   fail-closed `persist_faulted` rollback, conserved `l2-economy-verified`
//!   adena transfers, and full crash recovery.

pub mod codec;
pub mod cow_store;
pub mod crc32;
pub mod hot_wal;

pub use codec::*;
pub use cow_store::*;
pub use crc32::*;
pub use hot_wal::*;
