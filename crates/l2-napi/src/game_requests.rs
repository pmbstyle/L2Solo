//! Thin, stateless, `worker_threads`-safe Node-API bindings for L2 C4 inbound
//! GameServer request decoders (`l2_c4_protocol::game_requests`) and Seven Signs
//! status page encoders (`l2_c4_protocol::ssq_status`).
//!
//! Zero global mutable state, `#![forbid(unsafe_code)]` inherited from `l2-napi`,
//! strict `f64` boundary validation (no `ToUint32` wrapping, zero panics across FFI).

use l2_c4_protocol::{
    game_requests::{
        decode_clan_war_name, decode_fields, decode_macro_make, decode_pledge_crest,
        decode_pledge_power, decode_private_store_buy_rows, decode_private_store_list_buy_rows,
        decode_private_store_list_sell_rows, decode_private_store_sell_rows, decode_purchase,
        decode_recipe_shop_list_set, decode_sell, decode_set_pledge_crest, decode_speak,
        decode_warehouse_lines, RequestDecodeError, SetPledgeCrestOutcome,
    },
    ssq_status::{encode_ssq_status_page2, encode_ssq_status_page3, encode_ssq_status_page4},
    wire::{js_num_to_wire_i32, js_num_to_wire_u8, WireError},
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

fn map_req_err(err: RequestDecodeError) -> Error {
    match err {
        RequestDecodeError::Wire(WireError::UnterminatedString { offset }) => {
            Error::new(Status::InvalidArg, format!("UNTERMINATED_STRING:{offset}"))
        }
        other => Error::new(Status::InvalidArg, other.to_string()),
    }
}

fn validate_nonneg_usize(value: f64, label: &str) -> Result<usize> {
    if !value.is_finite() || value < 0.0 || value > f64::from(u32::MAX) || value.fract() != 0.0 {
        return Err(Error::new(
            Status::InvalidArg,
            format!("{label} must be a non-negative 32-bit integer (got {value})"),
        ));
    }
    Ok(value as usize)
}

#[napi(object)]
pub struct JsDecodedFields {
    pub ints: Vec<i32>,
    pub strings: Vec<String>,
    pub end_offset: u32,
}

#[napi]
pub fn c4_decode_fields(buf: Buffer, spec: String) -> Result<JsDecodedFields> {
    let decoded = decode_fields(buf.as_ref(), &spec).map_err(map_req_err)?;
    Ok(JsDecodedFields {
        ints: decoded.ints,
        strings: decoded.strings,
        end_offset: decoded.end_offset.min(u32::MAX as usize) as u32,
    })
}

#[napi(object)]
pub struct JsSpeakRequest {
    pub text: String,
    pub kind: i32,
    pub target: Option<String>,
}

#[napi]
pub fn c4_decode_speak(buf: Buffer) -> Result<JsSpeakRequest> {
    let decoded = decode_speak(buf.as_ref()).map_err(map_req_err)?;
    Ok(JsSpeakRequest {
        text: decoded.text,
        kind: decoded.kind,
        target: decoded.target,
    })
}

#[napi(object)]
pub struct JsPurchaseRequest {
    pub list_id: i32,
    pub items_flat: Int32Array,
}

#[napi]
pub fn c4_decode_purchase(buf: Buffer, max_count: f64) -> Result<Option<JsPurchaseRequest>> {
    let max_c = validate_nonneg_usize(max_count, "max_count")?;
    let parsed = decode_purchase(buf.as_ref(), max_c).map_err(map_req_err)?;
    Ok(parsed.map(|p| JsPurchaseRequest {
        list_id: p.list_id,
        items_flat: Int32Array::new(p.items_flat),
    }))
}

#[napi]
pub fn c4_decode_sell(buf: Buffer, max_count: f64) -> Result<Option<Int32Array>> {
    let max_c = validate_nonneg_usize(max_count, "max_count")?;
    let parsed = decode_sell(buf.as_ref(), max_c).map_err(map_req_err)?;
    Ok(parsed.map(Int32Array::new))
}

#[napi]
pub fn c4_decode_warehouse_lines(buf: Buffer) -> Option<Int32Array> {
    decode_warehouse_lines(buf.as_ref()).map(Int32Array::new)
}

#[napi]
pub fn c4_decode_private_store_buy_rows(buf: Buffer, count: f64) -> Result<Int32Array> {
    let c = validate_nonneg_usize(count, "count")?;
    let rows = decode_private_store_buy_rows(buf.as_ref(), c).map_err(map_req_err)?;
    Ok(Int32Array::new(rows))
}

#[napi]
pub fn c4_decode_private_store_sell_rows(buf: Buffer, count: f64) -> Result<Int32Array> {
    let c = validate_nonneg_usize(count, "count")?;
    let rows = decode_private_store_sell_rows(buf.as_ref(), c).map_err(map_req_err)?;
    Ok(Int32Array::new(rows))
}

#[napi]
pub fn c4_decode_private_store_list_buy_rows(buf: Buffer, count: f64) -> Result<Int32Array> {
    let c = validate_nonneg_usize(count, "count")?;
    let rows = decode_private_store_list_buy_rows(buf.as_ref(), c).map_err(map_req_err)?;
    Ok(Int32Array::new(rows))
}

#[napi]
pub fn c4_decode_private_store_list_sell_rows(buf: Buffer, count: f64) -> Result<Int32Array> {
    let c = validate_nonneg_usize(count, "count")?;
    let rows = decode_private_store_list_sell_rows(buf.as_ref(), c).map_err(map_req_err)?;
    Ok(Int32Array::new(rows))
}

#[napi]
pub fn c4_decode_recipe_shop_list_set(buf: Buffer) -> Option<Int32Array> {
    decode_recipe_shop_list_set(buf.as_ref()).map(Int32Array::new)
}

#[napi(object)]
pub struct JsMacroCommand {
    pub entry: u32,
    pub r#type: u32,
    pub d1: i32,
    pub d2: u32,
    pub command: String,
}

#[napi(object)]
pub struct JsMacroMakeRequest {
    pub id: i32,
    pub name: String,
    pub descr: String,
    pub acronym: String,
    pub icon: u32,
    pub commands: Vec<JsMacroCommand>,
}

#[napi]
pub fn c4_decode_macro_make(buf: Buffer) -> Result<Option<JsMacroMakeRequest>> {
    let parsed = decode_macro_make(buf.as_ref()).map_err(map_req_err)?;
    Ok(parsed.map(|m| JsMacroMakeRequest {
        id: m.id,
        name: m.name,
        descr: m.descr,
        acronym: m.acronym,
        icon: u32::from(m.icon),
        commands: m
            .commands
            .into_iter()
            .map(|c| JsMacroCommand {
                entry: u32::from(c.entry),
                r#type: u32::from(c.cmd_type),
                d1: c.d1,
                d2: u32::from(c.d2),
                command: c.command,
            })
            .collect(),
    }))
}

#[napi(object)]
pub struct JsPledgeCrestRequest {
    pub crest_id: i32,
    pub clan_id: i32,
}

#[napi]
pub fn c4_decode_pledge_crest(buf: Buffer) -> Result<JsPledgeCrestRequest> {
    let (crest_id, clan_id) = decode_pledge_crest(buf.as_ref()).map_err(map_req_err)?;
    Ok(JsPledgeCrestRequest { crest_id, clan_id })
}

#[napi(object)]
pub struct JsSetPledgeCrestOutcome {
    pub status: String,
    pub length: i32,
    pub data: Option<Buffer>,
}

#[napi]
pub fn c4_decode_set_pledge_crest(buf: Buffer, max_bytes: f64) -> Result<JsSetPledgeCrestOutcome> {
    let max_b = validate_nonneg_usize(max_bytes, "max_bytes")?;
    let outcome = decode_set_pledge_crest(buf.as_ref(), max_b);
    Ok(match outcome {
        SetPledgeCrestOutcome::TruncatedHeader => JsSetPledgeCrestOutcome {
            status: "truncated_header".to_string(),
            length: 0,
            data: None,
        },
        SetPledgeCrestOutcome::InvalidSize(length) => JsSetPledgeCrestOutcome {
            status: "invalid_size".to_string(),
            length,
            data: None,
        },
        SetPledgeCrestOutcome::TruncatedData(length) => JsSetPledgeCrestOutcome {
            status: "truncated_data".to_string(),
            length,
            data: None,
        },
        SetPledgeCrestOutcome::Valid { length, data } => JsSetPledgeCrestOutcome {
            status: "ok".to_string(),
            length,
            data: Some(Buffer::from(data)),
        },
    })
}

#[napi(object)]
pub struct JsPledgePowerRequest {
    pub member_id: i32,
    pub action: i32,
    pub privileges: i32,
}

#[napi]
pub fn c4_decode_pledge_power(buf: Buffer) -> Result<Option<JsPledgePowerRequest>> {
    let parsed = decode_pledge_power(buf.as_ref()).map_err(map_req_err)?;
    Ok(parsed.map(|(member_id, action, privileges)| JsPledgePowerRequest {
        member_id,
        action,
        privileges,
    }))
}

#[napi]
pub fn c4_decode_clan_war_name(buf: Buffer) -> Result<Option<String>> {
    decode_clan_war_name(buf.as_ref()).map_err(map_req_err)
}

#[napi]
pub fn c4_encode_ssq_status_page2(
    period: f64,
    points: Int32Array,
    scores: Int32Array,
    name_counts: Uint8Array,
    names: Vec<String>,
) -> Result<Buffer> {
    let pts: &[i32; 5] = points
        .as_ref()
        .try_into()
        .map_err(|_| Error::new(Status::InvalidArg, "ssq page2 points must have 5 elements"))?;
    let sc: &[i32; 10] = scores
        .as_ref()
        .try_into()
        .map_err(|_| Error::new(Status::InvalidArg, "ssq page2 scores must have 10 elements"))?;
    let nc: &[u8; 10] = name_counts.as_ref().try_into().map_err(|_| {
        Error::new(
            Status::InvalidArg,
            "ssq page2 name_counts must have 10 elements",
        )
    })?;
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    Ok(Buffer::from(encode_ssq_status_page2(
        js_num_to_wire_u8(period),
        pts,
        sc,
        nc,
        &refs,
    )))
}

#[napi]
pub fn c4_encode_ssq_status_page3(
    period: f64,
    owners: Int32Array,
    dusk_pct: Int32Array,
    dawn_pct: Int32Array,
) -> Result<Buffer> {
    if owners.len() != 3 || dusk_pct.len() != 3 || dawn_pct.len() != 3 {
        return Err(Error::new(
            Status::InvalidArg,
            "ssq page3 arrays must each have 3 elements",
        ));
    }
    let own = [
        js_num_to_wire_u8(f64::from(owners[0])),
        js_num_to_wire_u8(f64::from(owners[1])),
        js_num_to_wire_u8(f64::from(owners[2])),
    ];
    let dp = [
        js_num_to_wire_u8(f64::from(dusk_pct[0])),
        js_num_to_wire_u8(f64::from(dusk_pct[1])),
        js_num_to_wire_u8(f64::from(dusk_pct[2])),
    ];
    let wp = [
        js_num_to_wire_u8(f64::from(dawn_pct[0])),
        js_num_to_wire_u8(f64::from(dawn_pct[1])),
        js_num_to_wire_u8(f64::from(dawn_pct[2])),
    ];
    Ok(Buffer::from(encode_ssq_status_page3(
        js_num_to_wire_u8(period),
        own,
        dp,
        wp,
    )))
}

#[napi]
pub fn c4_encode_ssq_status_page4(
    page: f64,
    period: f64,
    outcome_winner: f64,
    seal_owners: Int32Array,
    seal_messages: Int32Array,
) -> Result<Buffer> {
    if seal_owners.len() != 3 || seal_messages.len() != 3 {
        return Err(Error::new(
            Status::InvalidArg,
            "ssq page4 arrays must each have 3 elements",
        ));
    }
    let own = [
        js_num_to_wire_u8(f64::from(seal_owners[0])),
        js_num_to_wire_u8(f64::from(seal_owners[1])),
        js_num_to_wire_u8(f64::from(seal_owners[2])),
    ];
    let msgs = [
        (js_num_to_wire_i32(f64::from(seal_messages[0])) & 0xffff) as u16,
        (js_num_to_wire_i32(f64::from(seal_messages[1])) & 0xffff) as u16,
        (js_num_to_wire_i32(f64::from(seal_messages[2])) & 0xffff) as u16,
    ];
    Ok(Buffer::from(encode_ssq_status_page4(
        js_num_to_wire_u8(page),
        js_num_to_wire_u8(period),
        js_num_to_wire_u8(outcome_winner),
        own,
        msgs,
    )))
}
