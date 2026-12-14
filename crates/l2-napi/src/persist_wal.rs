//! Thin Node-API bindings for `l2_persist_core::hot_wal` (`NativeHotCharacterJournal`
//! and `persist_recover_hot_wal`). Kept in a dedicated module so Track 2 persistence work
//! stays isolated from Track 1 bindings in `lib.rs`.

use std::collections::HashMap;
use std::path::Path;

use l2_persist_core::{
    recover_hot_wal_dir, recover_hot_wal_dir_readonly, FieldFloat, FieldInt, HotCharacterDelta,
    HotCharacterFields, HotCharacterJournal,
};
use l2_wish_core::MAX_SAFE_INT;
use napi::bindgen_prelude::*;
use napi::{JsObject, JsUnknown, ValueType};
use napi_derive::napi;

const MAX_SAFE_INT_F64: f64 = MAX_SAFE_INT as f64;
const MIN_SAFE_INT_F64: f64 = -(MAX_SAFE_INT as f64);

fn parse_positive_char_id(v: f64) -> Option<i64> {
    if !v.is_finite() || v <= 0.0 || v > MAX_SAFE_INT_F64 || v.fract() != 0.0 {
        return None;
    }
    Some(v as i64)
}

fn parse_safe_u64(v: f64, name: &str) -> Result<u64> {
    if !v.is_finite() || v < 0.0 || v > MAX_SAFE_INT_F64 || v.fract() != 0.0 {
        return Err(Error::from_reason(format!(
            "{name} must be a safe non-negative integer"
        )));
    }
    Ok(v as u64)
}

fn decode_char_int_arg(val: JsUnknown) -> Result<Option<FieldInt>> {
    match val.get_type()? {
        ValueType::Undefined => Ok(None),
        ValueType::Number => {
            let n = val.coerce_to_number()?.get_double()?;
            if n.is_finite() && (MIN_SAFE_INT_F64..=MAX_SAFE_INT_F64).contains(&n) {
                Ok(Some(FieldInt::Valid(n.trunc() as i64)))
            } else {
                Ok(Some(FieldInt::InvalidNull))
            }
        }
        _ => Ok(Some(FieldInt::InvalidNull)),
    }
}

fn decode_exact_item_amount_arg(val: JsUnknown) -> Result<Option<FieldInt>> {
    match val.get_type()? {
        ValueType::Undefined => Ok(None),
        ValueType::Number => {
            let n = val.coerce_to_number()?.get_double()?;
            if n.is_finite()
                && (MIN_SAFE_INT_F64..=MAX_SAFE_INT_F64).contains(&n)
                && n.fract() == 0.0
            {
                Ok(Some(FieldInt::Valid(n as i64)))
            } else {
                Ok(Some(FieldInt::InvalidNull))
            }
        }
        _ => Ok(Some(FieldInt::InvalidNull)),
    }
}

fn decode_float_arg(val: JsUnknown) -> Result<Option<FieldFloat>> {
    match val.get_type()? {
        ValueType::Undefined => Ok(None),
        ValueType::Number => {
            let n = val.coerce_to_number()?.get_double()?;
            if n.is_finite() {
                Ok(Some(FieldFloat::Valid(n)))
            } else {
                Ok(Some(FieldFloat::InvalidNull))
            }
        }
        _ => Ok(Some(FieldFloat::InvalidNull)),
    }
}

fn set_opt_int(env: &Env, obj: &mut JsObject, key: &str, v: Option<FieldInt>) -> Result<()> {
    match v {
        None => Ok(()),
        Some(FieldInt::Valid(x)) => obj.set_named_property(key, x as f64),
        Some(FieldInt::InvalidNull) => obj.set_named_property(key, env.get_null()?),
    }
}

fn set_opt_float(env: &Env, obj: &mut JsObject, key: &str, v: Option<FieldFloat>) -> Result<()> {
    match v {
        None => Ok(()),
        Some(FieldFloat::Valid(x)) => obj.set_named_property(key, x),
        Some(FieldFloat::InvalidNull) => obj.set_named_property(key, env.get_null()?),
    }
}

fn fields_to_js_object(env: &Env, fields: &HotCharacterFields) -> Result<JsObject> {
    let mut obj = env.create_object()?;
    set_opt_int(env, &mut obj, "level", fields.level)?;
    set_opt_int(env, &mut obj, "exp", fields.exp)?;
    set_opt_int(env, &mut obj, "sp", fields.sp)?;
    set_opt_float(env, &mut obj, "hp", fields.hp)?;
    set_opt_float(env, &mut obj, "maxHp", fields.max_hp)?;
    set_opt_float(env, &mut obj, "mp", fields.mp)?;
    set_opt_float(env, &mut obj, "maxMp", fields.max_mp)?;
    set_opt_int(env, &mut obj, "locX", fields.loc_x)?;
    set_opt_int(env, &mut obj, "locY", fields.loc_y)?;
    set_opt_int(env, &mut obj, "locZ", fields.loc_z)?;
    set_opt_int(env, &mut obj, "head", fields.head)?;
    set_opt_int(env, &mut obj, "pvp", fields.pvp)?;
    set_opt_int(env, &mut obj, "pk", fields.pk)?;
    set_opt_int(env, &mut obj, "karma", fields.karma)?;
    Ok(obj)
}

fn delta_state_to_js(env: &Env, delta: &HotCharacterDelta) -> Result<JsObject> {
    let character = fields_to_js_object(env, &delta.fields)?;
    let mut items = env.create_object()?;
    for (&item_id, &val) in &delta.items {
        let mut item_obj = env.create_object()?;
        item_obj.set_named_property("id", item_id as f64)?;
        match val {
            FieldInt::Valid(amount) => {
                item_obj.set_named_property("amount", amount as f64)?;
                item_obj.set_named_property("delete", amount <= 0)?;
            }
            FieldInt::InvalidNull => {
                item_obj.set_named_property("amount", env.get_null()?)?;
                item_obj.set_named_property("delete", false)?;
            }
        }
        items.set_named_property(&item_id.to_string(), item_obj)?;
    }
    let mut state = env.create_object()?;
    state.set_named_property("character", character)?;
    state.set_named_property("items", items)?;
    Ok(state)
}

fn delta_envelope_to_js(env: &Env, delta: &HotCharacterDelta) -> Result<JsObject> {
    let mut out = env.create_object()?;
    out.set_named_property("characterId", delta.character_id as f64)?;
    out.set_named_property("state", delta_state_to_js(env, delta)?)?;
    out.set_named_property("firstWalSeq", delta.first_wal_seq as f64)?;
    out.set_named_property("lastWalSeq", delta.last_wal_seq as f64)?;
    Ok(out)
}

fn decode_js_delta(character_id: i64, state_obj: &JsObject, first_seq: u64, last_seq: u64) -> Result<HotCharacterDelta> {
    let mut delta = HotCharacterDelta::new(character_id);
    delta.note_wal_seq(first_seq);
    delta.note_wal_seq(last_seq);

    if let Ok(char_val) = state_obj.get_named_property::<JsUnknown>("character") {
        if char_val.get_type()? == ValueType::Object {
            let cobj = char_val.coerce_to_object()?;
            let get_int = |k: &str| -> Result<Option<FieldInt>> {
                if !cobj.has_named_property(k)? {
                    return Ok(None);
                }
                decode_char_int_arg(cobj.get_named_property::<JsUnknown>(k)?)
            };
            let get_flt = |k: &str| -> Result<Option<FieldFloat>> {
                if !cobj.has_named_property(k)? {
                    return Ok(None);
                }
                decode_float_arg(cobj.get_named_property::<JsUnknown>(k)?)
            };
            delta.fields.level = get_int("level")?;
            delta.fields.exp = get_int("exp")?;
            delta.fields.sp = get_int("sp")?;
            delta.fields.hp = get_flt("hp")?;
            delta.fields.max_hp = get_flt("maxHp")?;
            delta.fields.mp = get_flt("mp")?;
            delta.fields.max_mp = get_flt("maxMp")?;
            delta.fields.loc_x = get_int("locX")?;
            delta.fields.loc_y = get_int("locY")?;
            delta.fields.loc_z = get_int("locZ")?;
            delta.fields.head = get_int("head")?;
            delta.fields.pvp = get_int("pvp")?;
            delta.fields.pk = get_int("pk")?;
            delta.fields.karma = get_int("karma")?;
        }
    }

    if let Ok(items_val) = state_obj.get_named_property::<JsUnknown>("items") {
        if items_val.get_type()? == ValueType::Object {
            let iobj = items_val.coerce_to_object()?;
            let keys = iobj.get_property_names()?;
            let len = keys.get_array_length()?;
            for idx in 0..len {
                let key_js = keys.get_element::<napi::JsString>(idx)?;
                let key_utf8 = key_js.into_utf8()?;
                let key_str = key_utf8.as_str()?;
                let item_unk: JsUnknown = iobj.get_named_property(key_str)?;
                if item_unk.get_type()? != ValueType::Object {
                    continue;
                }
                let entry = item_unk.coerce_to_object()?;
                let raw_id: f64 = entry.get_named_property("id").unwrap_or(0.0);
                let Some(item_id) = parse_positive_char_id(raw_id) else {
                    continue;
                };
                let amt_val =
                    decode_exact_item_amount_arg(entry.get_named_property::<JsUnknown>("amount")?)?
                        .unwrap_or(FieldInt::InvalidNull);
                delta.items.insert(item_id, amt_val);
            }
        }
    }

    Ok(delta)
}

#[napi]
pub struct NativeHotCharacterJournal {
    inner: HotCharacterJournal,
}

impl Default for NativeHotCharacterJournal {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl NativeHotCharacterJournal {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: HotCharacterJournal::new(),
        }
    }

    #[napi]
    pub fn attach_wal(&mut self, dir: String, world_token: String, start_seq: f64) -> Result<()> {
        if dir.is_empty() {
            return Err(Error::from_reason("dir must be a non-empty path"));
        }
        if world_token.is_empty() {
            return Err(Error::from_reason("world_token must be non-empty"));
        }
        let seq = parse_safe_u64(start_seq, "start_seq")?;
        self.inner
            .attach_wal(Path::new(&dir), &world_token, seq)
            .map_err(|e| Error::from_reason(format!("attach_wal failed: {e}")))
    }

    #[napi]
    pub fn detach_wal(&mut self, compact_through_seq: Option<f64>) -> Result<()> {
        let seq = match compact_through_seq {
            Some(v) => Some(parse_safe_u64(v, "compact_through_seq")?),
            None => None,
        };
        self.inner.detach_wal(seq);
        Ok(())
    }

    #[napi]
    pub fn is_wal_attached(&self) -> bool {
        self.inner.is_wal_attached()
    }

    #[napi]
    pub fn is_wal_faulted(&self) -> bool {
        self.inner.is_wal_faulted()
    }

    #[napi]
    pub fn durable_seq(&self) -> f64 {
        self.inner.durable_seq() as f64
    }

    #[napi]
    pub fn next_wal_seq(&self) -> f64 {
        self.inner.next_wal_seq() as f64
    }

    #[napi]
    pub fn pending_count(&self) -> u32 {
        self.inner.pending_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn wal_dirty_count(&self) -> u32 {
        self.inner.wal_dirty_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn has_in_flight(&self, character_id: f64) -> bool {
        parse_positive_char_id(character_id).is_some_and(|id| self.inner.has_in_flight(id))
    }

    #[napi]
    pub fn in_flight_count(&self) -> u32 {
        self.inner.in_flight_count().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn record_experience(
        &mut self,
        character_id: f64,
        level: JsUnknown,
        exp: JsUnknown,
        sp: JsUnknown,
    ) -> Result<()> {
        let Some(id) = parse_positive_char_id(character_id) else {
            return Ok(());
        };
        self.inner.record_experience(
            id,
            decode_char_int_arg(level)?,
            decode_char_int_arg(exp)?,
            decode_char_int_arg(sp)?,
        );
        Ok(())
    }

    #[napi]
    pub fn record_location(
        &mut self,
        character_id: f64,
        loc_x: JsUnknown,
        loc_y: JsUnknown,
        loc_z: JsUnknown,
        head: JsUnknown,
    ) -> Result<()> {
        let Some(id) = parse_positive_char_id(character_id) else {
            return Ok(());
        };
        self.inner.record_location(
            id,
            decode_char_int_arg(loc_x)?,
            decode_char_int_arg(loc_y)?,
            decode_char_int_arg(loc_z)?,
            decode_char_int_arg(head)?,
        );
        Ok(())
    }

    #[napi]
    pub fn record_vitals(
        &mut self,
        character_id: f64,
        hp: JsUnknown,
        max_hp: JsUnknown,
        mp: JsUnknown,
        max_mp: JsUnknown,
    ) -> Result<()> {
        let Some(id) = parse_positive_char_id(character_id) else {
            return Ok(());
        };
        self.inner.record_vitals(
            id,
            decode_float_arg(hp)?,
            decode_float_arg(max_hp)?,
            decode_float_arg(mp)?,
            decode_float_arg(max_mp)?,
        );
        Ok(())
    }

    #[napi]
    pub fn record_karma(
        &mut self,
        character_id: f64,
        pvp: JsUnknown,
        pk: JsUnknown,
        karma: JsUnknown,
    ) -> Result<()> {
        let Some(id) = parse_positive_char_id(character_id) else {
            return Ok(());
        };
        self.inner.record_karma(
            id,
            decode_char_int_arg(pvp)?,
            decode_char_int_arg(pk)?,
            decode_char_int_arg(karma)?,
        );
        Ok(())
    }

    #[napi]
    pub fn record_item_amount(
        &mut self,
        character_id: f64,
        item_id: f64,
        amount: JsUnknown,
    ) -> Result<()> {
        let (Some(cid), Some(iid)) = (
            parse_positive_char_id(character_id),
            parse_positive_char_id(item_id),
        ) else {
            return Ok(());
        };
        let amt = decode_exact_item_amount_arg(amount)?.unwrap_or(FieldInt::InvalidNull);
        self.inner.record_item_amount(cid, iid, amt);
        Ok(())
    }

    #[napi]
    pub fn commit_wal(&mut self, wait_durable: bool) -> Result<f64> {
        if self.inner.next_wal_seq() > MAX_SAFE_INT {
            return Err(Error::from_reason("hot WAL sequence exceeds JS safe integer"));
        }
        let seq = self
            .inner
            .commit_wal(wait_durable)
            .map_err(|e| Error::from_reason(format!("commit_wal failed: {e}")))?;
        Ok(seq as f64)
    }

    #[napi]
    pub fn compact_wal(&self, through_seq: f64, wait: bool) -> Result<bool> {
        let seq = parse_safe_u64(through_seq, "through_seq")?;
        self.inner
            .compact_wal(seq, wait)
            .map_err(|e| Error::from_reason(format!("compact_wal failed: {e}")))
    }

    #[napi]
    pub fn flush_wal(&self) -> Result<bool> {
        self.inner
            .flush_wal()
            .map_err(|e| Error::from_reason(format!("flush_wal failed: {e}")))
    }

    #[napi]
    pub fn take_character(&mut self, character_id: f64) -> Option<f64> {
        let id = parse_positive_char_id(character_id)?;
        let (flush_id, _) = self.inner.take_character(id)?;
        Some(flush_id as f64)
    }

    #[napi]
    pub fn take_all(&mut self) -> Option<f64> {
        let (flush_id, _) = self.inner.take_all()?;
        Some(flush_id as f64)
    }

    #[napi]
    pub fn snapshot_flush(&self, env: Env, flush_id: f64) -> Result<Vec<JsObject>> {
        let fid = parse_safe_u64(flush_id, "flush_id")?;
        let deltas = self.inner.snapshot_flush(fid);
        let mut out = Vec::with_capacity(deltas.len());
        for d in &deltas {
            out.push(delta_envelope_to_js(&env, d)?);
        }
        Ok(out)
    }

    #[napi]
    pub fn safe_global_seq_for_flush(&self, flush_id: f64) -> Result<f64> {
        let fid = parse_safe_u64(flush_id, "flush_id")?;
        Ok(self.inner.safe_global_seq_for_flush(fid) as f64)
    }

    #[napi]
    pub fn finish_flush(&mut self, flush_id: f64, retry_ids: Vec<f64>) -> Result<bool> {
        let fid = parse_safe_u64(flush_id, "flush_id")?;
        let ids: Vec<i64> = retry_ids
            .into_iter()
            .filter_map(parse_positive_char_id)
            .collect();
        Ok(self.inner.finish_flush(fid, &ids))
    }

    #[napi]
    pub fn take_for_job(&mut self, env: Env, character_id: f64) -> Result<Option<JsObject>> {
        let Some(id) = parse_positive_char_id(character_id) else {
            return Ok(None);
        };
        let Some(delta) = self.inner.take_for_job(id) else {
            return Ok(None);
        };
        Ok(Some(delta_envelope_to_js(&env, &delta)?))
    }

    #[napi]
    pub fn restore_job_delta(
        &mut self,
        character_id: f64,
        state: JsObject,
        first_wal_seq: f64,
        last_wal_seq: f64,
    ) -> Result<bool> {
        let Some(id) = parse_positive_char_id(character_id) else {
            return Ok(false);
        };
        let first_seq = parse_safe_u64(first_wal_seq, "first_wal_seq")?;
        let last_seq = parse_safe_u64(last_wal_seq, "last_wal_seq")?;
        let delta = decode_js_delta(id, &state, first_seq, last_seq)?;
        Ok(self.inner.restore_delta(delta))
    }

    #[napi]
    pub fn drain_all_for_close(&mut self, env: Env) -> Result<JsObject> {
        let (deltas, max_wal_seq) = self.inner.drain_all_for_close();
        let mut arr = env.create_array_with_length(deltas.len())?;
        for (i, d) in deltas.iter().enumerate() {
            arr.set_element(i as u32, delta_envelope_to_js(&env, d)?)?;
        }
        let mut out = env.create_object()?;
        out.set_named_property("deltas", arr)?;
        out.set_named_property("maxWalSeq", max_wal_seq as f64)?;
        Ok(out)
    }

    #[napi]
    pub fn clear_pending(&mut self) {
        self.inner.clear_pending();
    }
}

/// Recovers unprojected hot character mutations from a `<db>.persist` WAL directory.
/// `char_watermarks_flat`: interleaved `[charId0, walSeq0, charId1, walSeq1, ...]`.
#[napi]
pub fn persist_recover_hot_wal(
    env: Env,
    dir: String,
    expected_world_token: String,
    global_projected_seq: f64,
    char_watermarks_flat: Vec<f64>,
    read_only: bool,
) -> Result<JsObject> {
    if dir.is_empty() {
        return Err(Error::from_reason("dir must be a non-empty path"));
    }
    if expected_world_token.is_empty() {
        return Err(Error::from_reason("expected_world_token must be non-empty"));
    }
    if !char_watermarks_flat.len().is_multiple_of(2) {
        return Err(Error::from_reason(
            "char_watermarks_flat must have even length [charId, walSeq, ...]",
        ));
    }
    let global_seq = parse_safe_u64(global_projected_seq, "global_projected_seq")?;
    let mut watermarks = HashMap::with_capacity(char_watermarks_flat.len() / 2);
    for pair in char_watermarks_flat.as_chunks::<2>().0 {
        let Some(cid) = parse_positive_char_id(pair[0]) else {
            continue;
        };
        let seq = parse_safe_u64(pair[1], "char_watermark_seq")?;
        watermarks
            .entry(cid)
            .and_modify(|cur: &mut u64| *cur = (*cur).max(seq))
            .or_insert(seq);
    }

    let report = if read_only {
        recover_hot_wal_dir_readonly(Path::new(&dir), &expected_world_token, global_seq, &watermarks)
    } else {
        recover_hot_wal_dir(Path::new(&dir), &expected_world_token, global_seq, &watermarks)
    }
    .map_err(|e| Error::from_reason(format!("recover_hot_wal_dir failed: {e}")))?;

    let mut deltas_arr = env.create_array_with_length(report.deltas.len())?;
    for (i, delta) in report.deltas.iter().enumerate() {
        deltas_arr.set_element(i as u32, delta_envelope_to_js(&env, delta)?)?;
    }

    let mut out = env.create_object()?;
    out.set_named_property("deltas", deltas_arr)?;
    out.set_named_property("maxSeq", report.max_seq as f64)?;
    out.set_named_property("replayedFrames", report.replayed_frames as f64)?;
    out.set_named_property("appliedOps", report.applied_ops as f64)?;
    out.set_named_property("skippedOps", report.skipped_ops as f64)?;
    out.set_named_property("tornTailsTrimmed", report.torn_tails_trimmed as f64)?;
    out.set_named_property("tokenMismatch", report.token_mismatch)?;
    Ok(out)
}
