#![forbid(unsafe_code)]

//! Pure-safe, zero-dependency Lineage 2 Chronicle 4 protocol crate.
//!
//! Provides:
//! - `wire`: single-buffer `PacketWriter`, zero-panic bounds-checked `PacketReader`,
//!   UTF-16LE/UCS-2 string codecs, and `wire_d_bounded`/`wire_h_bounded`.
//! - `framing`: 2-byte little-endian L2 packet framing and stateful `TcpStreamFramer`.
//! - `crypto`: pure-safe Blowfish-ECB (L2 LoginServer word-swapped layout, zero
//!   OpenSSL legacy-provider dependency) and C4 8-byte rolling XOR stream cipher.
//! - `auth`: all 7 AuthenticationServer response encoders and 4 request decoders.
//! - `game_responses`, `entity_responses`, `economy_responses`, `social_responses`:
//!   typed C4 GameServer response encoders.

pub mod auth;
mod blowfish_tables;
pub mod crypto;
pub mod door_packets;
pub mod game_requests;
pub mod manor_packets;
pub mod olympiad;
pub mod party_hub;
pub mod siege_tactics;
pub mod bot_windows;
pub mod ssq_status;
pub mod vehicle_packets;
pub mod economy_responses;
pub mod entity_responses;
pub mod ex_responses;
pub mod framing;
pub mod game_responses;
pub mod s2c_core_responses;
pub mod s2c_world_responses;
pub mod social_responses;
pub mod wire;

pub use auth::*;
pub use crypto::*;
pub use framing::*;
pub use game_responses::*;
pub use wire::*;
