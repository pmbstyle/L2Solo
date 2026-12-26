#![forbid(unsafe_code)]
//! Domain adapter dispatch for the C4 conformance harness.
//!
//! Each domain module exposes `pub fn adapter(rule: &str) -> Option<AdapterFn>`.
//! Adapters are added only for rules whose oracle vectors are executable
//! against an existing Rust pure function (no runtime changes).

use crate::AdapterFn;

pub mod d1;
pub mod d2;
pub mod d3;
pub mod d4;
pub mod d5;
pub mod d6;
pub mod d7;
mod d7_content;
pub mod d8;

/// Resolve the executor adapater for a registry rule id.
pub fn adapter_for(rule: &str) -> Option<AdapterFn> {
    d1::adapter(rule)
        .or_else(|| d2::adapter(rule))
        .or_else(|| d3::adapter(rule))
        .or_else(|| d4::adapter(rule))
        .or_else(|| d5::adapter(rule))
        .or_else(|| d6::adapter(rule))
        .or_else(|| d7::adapter(rule))
        .or_else(|| d8::adapter(rule))
}
