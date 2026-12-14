//! Worker-safe Node-API bindings for `l2_bot_ai_core::spot_routing`.

use l2_bot_ai_core::spot_routing::{
    band_fallback_select, best_leveling_fallback_idx, checked_outing_bound, easier_fallback_select,
    explicit_clan_raid_spot, is_solo_mode, outing_check_fit, outing_choose_with,
    outing_deaths_with, outing_min_maxer, rank_select, tendency_chance, tendency_hash_raw_units,
    tendency_hash_str, tendency_mulberry, tendency_roll_parts, BandFallbackCallbacks,
    EasierFallbackCallbacks, OutingUnfitReason, RankCallbacks, FNV_OFFSET,
};
use napi::bindgen_prelude::*;
use napi::{Env, JsFunction, JsObject, JsUnknown, ValueType};
use napi_derive::napi;
use std::cell::RefCell;

// ---------------------------------------------------------------------------
// Internal JS Value Helpers
// ---------------------------------------------------------------------------

fn unk_to_f64_or(u: JsUnknown, default: f64) -> Result<f64> {
    match u.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(default),
        _ => u.coerce_to_number()?.get_double(),
    }
}

fn unk_to_bool(u: JsUnknown) -> Result<bool> {
    match u.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(false),
        _ => u.coerce_to_bool()?.get_value(),
    }
}

fn unk_to_opt_string(u: JsUnknown) -> Result<Option<String>> {
    match u.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(None),
        _ => Ok(Some(u.coerce_to_string()?.into_utf8()?.into_owned()?)),
    }
}

fn unk_to_string_or_empty(u: JsUnknown) -> Result<String> {
    Ok(unk_to_opt_string(u)?.unwrap_or_default())
}

fn call_idx_bool(
    env: &Env,
    cb: &JsFunction,
    idx: usize,
    err_slot: &RefCell<Option<Error>>,
) -> bool {
    if err_slot.borrow().is_some() {
        return false;
    }
    let res = (|| -> Result<bool> {
        let arg = env.create_uint32(idx as u32)?.into_unknown();
        let ret = cb.call(None, &[arg])?;
        unk_to_bool(ret)
    })();
    match res {
        Ok(v) => v,
        Err(e) => {
            *err_slot.borrow_mut() = Some(e);
            false
        }
    }
}

fn call_idx_f64(
    env: &Env,
    cb: &JsFunction,
    idx: usize,
    err_slot: &RefCell<Option<Error>>,
) -> f64 {
    if err_slot.borrow().is_some() {
        return f64::NAN;
    }
    let res = (|| -> Result<f64> {
        let arg = env.create_uint32(idx as u32)?.into_unknown();
        let ret = cb.call(None, &[arg])?;
        unk_to_f64_or(ret, f64::NAN)
    })();
    match res {
        Ok(v) => v,
        Err(e) => {
            *err_slot.borrow_mut() = Some(e);
            f64::NAN
        }
    }
}

// ---------------------------------------------------------------------------
// 1. TendencyRoll N-API Exports
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_ai_spot_tendency_chance(p: Option<f64>) -> f64 {
    tendency_chance(p.unwrap_or(f64::NAN))
}

#[napi]
pub fn bot_ai_spot_tendency_seed(seed: JsUnknown) -> Result<u32> {
    if seed.get_type()? == ValueType::String {
        let text = seed.coerce_to_string()?.into_utf8()?.into_owned()?;
        return Ok(tendency_hash_str(FNV_OFFSET, &text));
    }
    let arr = seed.coerce_to_object()?;
    let len = arr.get_array_length()?;
    let mut units = Vec::with_capacity(len as usize);
    for i in 0..len {
        let n = unk_to_f64_or(arr.get_element::<JsUnknown>(i)?, 0.0)?;
        let unit = if n.is_finite() {
            (n as i64 & 0xFFFF) as u16
        } else {
            0
        };
        units.push(unit);
    }
    Ok(tendency_hash_raw_units(FNV_OFFSET, &units))
}

#[napi]
pub fn bot_ai_spot_tendency_mulberry(h: u32) -> f64 {
    tendency_mulberry(h)
}

#[napi]
pub fn bot_ai_spot_tendency_roll(parts: Vec<JsUnknown>) -> Result<f64> {
    let mut owned: Vec<Option<String>> = Vec::with_capacity(parts.len());
    for part in parts {
        owned.push(unk_to_opt_string(part)?);
    }
    let refs: Vec<Option<&str>> = owned.iter().map(|s| s.as_deref()).collect();
    Ok(tendency_roll_parts(&refs))
}

// ---------------------------------------------------------------------------
// 2. OutingSpot N-API Exports
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBotAiSpotOutingChooseOut {
    pub spot_id: Option<String>,
    pub reason: String,
    pub refused_unsafe: u32,
}

fn parse_checked_bound(bound_unk: JsUnknown) -> Result<f64> {
    let num = match bound_unk.get_type()? {
        ValueType::Undefined => {
            return Err(Error::from_reason(
                "no safe outing deaths bound (got undefined)",
            ))
        }
        ValueType::Null => {
            return Err(Error::from_reason("no safe outing deaths bound (got null)"))
        }
        _ => bound_unk.coerce_to_number()?.get_double()?,
    };
    checked_outing_bound(num).map_err(Error::from_reason)
}

fn read_member_levels(members_unk: JsUnknown) -> Result<Vec<f64>> {
    let arr = members_unk.coerce_to_object()?;
    let len = arr.get_array_length()?;
    let mut levels = Vec::with_capacity(len as usize);
    for i in 0..len {
        let m = arr.get_element::<JsUnknown>(i)?.coerce_to_object()?;
        let lvl = unk_to_f64_or(m.get_named_property::<JsUnknown>("level")?, f64::NAN)?;
        levels.push(lvl);
    }
    Ok(levels)
}

fn eval_member_outing_deaths(member_obj: &JsObject, level: f64) -> Result<f64> {
    let reach_level = unk_to_f64_or(
        member_obj.get_named_property::<JsUnknown>("reachLevel")?,
        f64::NAN,
    )?;
    let outing_hours = unk_to_f64_or(
        member_obj.get_named_property::<JsUnknown>("outingHours")?,
        f64::NAN,
    )?;
    let dbl = member_obj
        .get_named_property::<JsUnknown>("deathsByLevel")?
        .coerce_to_object()?;
    let mut read_err: Option<Error> = None;
    let out = outing_deaths_with(level, reach_level, outing_hours, |at| {
        if read_err.is_some() {
            return 0.0;
        }
        let res = (|| -> Result<f64> {
            let val = if at >= 0 && at <= i64::from(u32::MAX) {
                dbl.get_element::<JsUnknown>(at as u32)?
            } else {
                dbl.get_named_property::<JsUnknown>(&at.to_string())?
            };
            unk_to_f64_or(val, 0.0)
        })();
        match res {
            Ok(v) => v,
            Err(e) => {
                read_err = Some(e);
                0.0
            }
        }
    });
    if let Some(e) = read_err {
        return Err(e);
    }
    Ok(out)
}

fn eval_candidate_deaths(cand_obj: &JsObject, member_levels: &[f64]) -> Result<Vec<f64>> {
    let cand_members = cand_obj
        .get_named_property::<JsUnknown>("members")?
        .coerce_to_object()?;
    let len = cand_members.get_array_length()?;
    let mut deaths = Vec::with_capacity(len as usize);
    for i in 0..len {
        let lvl = member_levels.get(i as usize).copied().ok_or_else(|| {
            Error::from_reason("Cannot read properties of undefined (reading 'level')")
        })?;
        let cm = cand_members
            .get_element::<JsUnknown>(i)?
            .coerce_to_object()?;
        deaths.push(eval_member_outing_deaths(&cm, lvl)?);
    }
    Ok(deaths)
}

fn eval_candidate_unfit(
    cand_obj: &JsObject,
    member_levels: &[f64],
    bound: f64,
) -> Result<Option<OutingUnfitReason>> {
    let avg_level = unk_to_f64_or(
        cand_obj.get_named_property::<JsUnknown>("avgLevel")?,
        f64::NAN,
    )?;
    let deaths = eval_candidate_deaths(cand_obj, member_levels)?;
    Ok(outing_check_fit(avg_level, member_levels, &deaths, bound))
}

#[napi]
pub fn bot_ai_spot_outing_min_maxer(persona: JsUnknown) -> Result<bool> {
    if !matches!(persona.get_type()?, ValueType::Object | ValueType::Function) {
        return Ok(false);
    }
    let obj = persona.coerce_to_object()?;
    let drive = unk_to_opt_string(obj.get_named_property::<JsUnknown>("primaryDrive")?)?;
    let traits_unk = obj.get_named_property::<JsUnknown>("traits")?;
    let ambition = if matches!(
        traits_unk.get_type()?,
        ValueType::Undefined | ValueType::Null
    ) {
        f64::NAN
    } else {
        let traits = traits_unk.coerce_to_object()?;
        unk_to_f64_or(traits.get_named_property::<JsUnknown>("ambition")?, f64::NAN)?
    };
    Ok(outing_min_maxer(drive.as_deref(), ambition))
}

#[napi]
pub fn bot_ai_spot_outing_unfit(
    candidate: JsUnknown,
    members: JsUnknown,
    bound: JsUnknown,
) -> Result<Option<String>> {
    let bound_val = parse_checked_bound(bound)?;
    if !matches!(
        candidate.get_type()?,
        ValueType::Object | ValueType::Function
    ) {
        if !unk_to_bool(candidate)? {
            return Ok(Some(OutingUnfitReason::NoRow.as_str().to_string()));
        }
        return Err(Error::from_reason("candidate must be an object"));
    }
    let cand_obj = candidate.coerce_to_object()?;
    let member_levels = read_member_levels(members)?;
    Ok(eval_candidate_unfit(&cand_obj, &member_levels, bound_val)?.map(|r| r.as_str().to_string()))
}

#[napi]
pub fn bot_ai_spot_outing_choose(args: JsObject) -> Result<JsBotAiSpotOutingChooseOut> {
    let held = unk_to_opt_string(args.get_named_property::<JsUnknown>("held")?)?;
    let candidates_arr = args
        .get_named_property::<JsUnknown>("candidates")?
        .coerce_to_object()?;
    let members_unk = args.get_named_property::<JsUnknown>("members")?;
    let min_max = unk_to_bool(args.get_named_property::<JsUnknown>("minMax")?)?;
    let bound_unk = args.get_named_property::<JsUnknown>("bound")?;

    let len = candidates_arr.get_array_length()?;
    let mut cand_objs = Vec::with_capacity(len as usize);
    let mut spot_ids = Vec::with_capacity(len as usize);
    let mut values = Vec::with_capacity(len as usize);
    for i in 0..len {
        let c = candidates_arr
            .get_element::<JsUnknown>(i)?
            .coerce_to_object()?;
        let id = unk_to_string_or_empty(c.get_named_property::<JsUnknown>("spotId")?)?;
        let val = unk_to_f64_or(c.get_named_property::<JsUnknown>("value")?, f64::NAN)?;
        cand_objs.push(c);
        spot_ids.push(id);
        values.push(val);
    }

    let member_levels = read_member_levels(members_unk)?;
    let bound_num = if held.is_some() || !cand_objs.is_empty() {
        parse_checked_bound(bound_unk)?
    } else {
        0.0
    };

    let out = outing_choose_with(
        held.as_deref(),
        &spot_ids,
        &values,
        min_max,
        bound_num,
        |opt_idx| match opt_idx {
            None => Ok(Some(OutingUnfitReason::NoRow)),
            Some(i) => eval_candidate_unfit(&cand_objs[i], &member_levels, bound_num),
        },
        |i| {
            let ds = eval_candidate_deaths(&cand_objs[i], &member_levels)?;
            let mut max_d = f64::NEG_INFINITY;
            for d in ds {
                if d.is_nan() {
                    return Ok(f64::NAN);
                }
                if d > max_d {
                    max_d = d;
                }
            }
            Ok(max_d)
        },
    )?;

    Ok(JsBotAiSpotOutingChooseOut {
        spot_id: out.spot_id,
        reason: out.reason,
        refused_unsafe: out.refused_unsafe,
    })
}

// ---------------------------------------------------------------------------
// 3. SpotSearch N-API Exports
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsBotAiSpotRankSelectOut {
    pub pick_idx: Option<u32>,
    pub best_idx: Option<u32>,
    pub capped: bool,
    pub checked_limit: u32,
    pub used_habit: bool,
}

#[napi(object)]
pub struct JsBotAiSpotBandFallbackOut {
    pub pick_idx: Option<u32>,
    pub best_idx: Option<u32>,
    pub capped: bool,
    pub used_habit: bool,
}

#[napi(object)]
pub struct JsBotAiSpotEasierFallbackOut {
    pub pick_idx: Option<u32>,
    pub capped: bool,
    pub used_habit: bool,
}

#[napi]
pub fn bot_ai_spot_is_solo_mode(mode: String) -> bool {
    is_solo_mode(&mode)
}

#[napi]
pub fn bot_ai_spot_explicit_clan_raid_spot(
    spot_id: String,
    obj_source_kind: JsUnknown,
    obj_clan_op: JsUnknown,
    obj_spot_id: JsUnknown,
    plan_source_kind: JsUnknown,
    plan_spot_id: JsUnknown,
    is_clan_owned_fn: JsFunction,
) -> Result<bool> {
    let o_kind = unk_to_opt_string(obj_source_kind)?;
    let o_op = unk_to_opt_string(obj_clan_op)?;
    let o_spot = unk_to_opt_string(obj_spot_id)?;
    let p_kind = unk_to_opt_string(plan_source_kind)?;
    let p_spot = unk_to_opt_string(plan_spot_id)?;
    let mut cb_err: Option<Error> = None;
    let out = explicit_clan_raid_spot(
        &spot_id,
        o_kind.as_deref(),
        o_op.as_deref(),
        o_spot.as_deref(),
        p_kind.as_deref(),
        p_spot.as_deref(),
        || match is_clan_owned_fn
            .call(None, &[] as &[JsUnknown])
            .and_then(unk_to_bool)
        {
            Ok(v) => v,
            Err(e) => {
                cb_err = Some(e);
                false
            }
        },
    );
    if let Some(e) = cb_err {
        return Err(e);
    }
    Ok(out)
}

struct NapiRankCallbacks<'a> {
    env: &'a Env,
    verdict_fn: &'a JsFunction,
    cached_false_fn: &'a JsFunction,
    value_fn: Option<&'a JsFunction>,
    roll_fn: &'a JsFunction,
    preferred_fn: Option<&'a JsFunction>,
    err: RefCell<Option<Error>>,
}

impl<'a> RankCallbacks for NapiRankCallbacks<'a> {
    fn verdict(&mut self, idx: usize) -> bool {
        call_idx_bool(self.env, self.verdict_fn, idx, &self.err)
    }
    fn cached_verdict_is_false(&mut self, idx: usize) -> bool {
        call_idx_bool(self.env, self.cached_false_fn, idx, &self.err)
    }
    fn value(&mut self, idx: usize) -> f64 {
        match self.value_fn {
            Some(f) => call_idx_f64(self.env, f, idx, &self.err),
            None => f64::NAN,
        }
    }
    fn roll(&mut self, idx: usize) -> f64 {
        call_idx_f64(self.env, self.roll_fn, idx, &self.err)
    }
    fn preferred(&mut self, idx: usize) -> bool {
        match self.preferred_fn {
            Some(f) => call_idx_bool(self.env, f, idx, &self.err),
            None => false,
        }
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_spot_rank_select(
    env: Env,
    spot_groups: Uint32Array,
    values: Float64Array,
    sorted: bool,
    max_checks: f64,
    do_habit: bool,
    has_preferred: bool,
    verdict_fn: JsFunction,
    cached_false_fn: JsFunction,
    value_fn: Option<JsFunction>,
    roll_fn: JsFunction,
    preferred_fn: Option<JsFunction>,
) -> Result<JsBotAiSpotRankSelectOut> {
    if spot_groups.len() != values.len() {
        return Err(Error::from_reason(
            "mismatched spotGroups and values lengths",
        ));
    }
    let mut cb = NapiRankCallbacks {
        env: &env,
        verdict_fn: &verdict_fn,
        cached_false_fn: &cached_false_fn,
        value_fn: value_fn.as_ref(),
        roll_fn: &roll_fn,
        preferred_fn: preferred_fn.as_ref(),
        err: RefCell::new(None),
    };
    let out = rank_select(
        &spot_groups,
        &values,
        sorted,
        max_checks,
        do_habit,
        has_preferred,
        &mut cb,
    );
    if let Some(e) = cb.err.into_inner() {
        return Err(e);
    }
    Ok(JsBotAiSpotRankSelectOut {
        pick_idx: out.pick_idx.map(|i| i as u32),
        best_idx: out.best_idx.map(|i| i as u32),
        capped: out.capped,
        checked_limit: out.checked_limit as u32,
        used_habit: out.used_habit,
    })
}

struct NapiBandCallbacks<'a> {
    env: &'a Env,
    allowed_fn: &'a JsFunction,
    roll_fn: &'a JsFunction,
    preferred_fn: Option<&'a JsFunction>,
    err: RefCell<Option<Error>>,
}

impl<'a> BandFallbackCallbacks for NapiBandCallbacks<'a> {
    fn allowed(&mut self, idx: usize) -> bool {
        call_idx_bool(self.env, self.allowed_fn, idx, &self.err)
    }
    fn roll(&mut self, idx: usize) -> f64 {
        call_idx_f64(self.env, self.roll_fn, idx, &self.err)
    }
    fn preferred(&mut self, idx: usize) -> bool {
        match self.preferred_fn {
            Some(f) => call_idx_bool(self.env, f, idx, &self.err),
            None => false,
        }
    }
}

fn decode_band_levels(band_levels: &Float64Array) -> Vec<i64> {
    band_levels
        .iter()
        .map(|&v| {
            let f = if v.is_nan() { 0.0 } else { v.floor() };
            f.clamp(-1e15, 1e15) as i64
        })
        .collect()
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_spot_band_fallback(
    env: Env,
    band_levels: Float64Array,
    values: Float64Array,
    budget: f64,
    do_habit: bool,
    has_preferred: bool,
    allowed_fn: JsFunction,
    roll_fn: JsFunction,
    preferred_fn: Option<JsFunction>,
) -> Result<JsBotAiSpotBandFallbackOut> {
    if band_levels.len() != values.len() {
        return Err(Error::from_reason(
            "mismatched bandLevels and values lengths",
        ));
    }
    let bands = decode_band_levels(&band_levels);
    let mut cb = NapiBandCallbacks {
        env: &env,
        allowed_fn: &allowed_fn,
        roll_fn: &roll_fn,
        preferred_fn: preferred_fn.as_ref(),
        err: RefCell::new(None),
    };
    let out = band_fallback_select(
        &bands,
        &values,
        budget,
        do_habit,
        has_preferred,
        &mut cb,
    );
    if let Some(e) = cb.err.into_inner() {
        return Err(e);
    }
    Ok(JsBotAiSpotBandFallbackOut {
        pick_idx: out.pick_idx.map(|i| i as u32),
        best_idx: out.best_idx.map(|i| i as u32),
        capped: out.capped,
        used_habit: out.used_habit,
    })
}

struct NapiEasierCallbacks<'a> {
    env: &'a Env,
    verdict_fn: &'a JsFunction,
    cached_false_fn: &'a JsFunction,
    roll_fn: &'a JsFunction,
    err: RefCell<Option<Error>>,
}

impl<'a> EasierFallbackCallbacks for NapiEasierCallbacks<'a> {
    fn verdict(&mut self, idx: usize) -> bool {
        call_idx_bool(self.env, self.verdict_fn, idx, &self.err)
    }
    fn cached_verdict_is_false(&mut self, idx: usize) -> bool {
        call_idx_bool(self.env, self.cached_false_fn, idx, &self.err)
    }
    fn roll(&mut self, idx: usize) -> f64 {
        call_idx_f64(self.env, self.roll_fn, idx, &self.err)
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_spot_easier_fallback(
    env: Env,
    band_levels: Float64Array,
    values: Float64Array,
    budget: f64,
    do_habit: bool,
    verdict_fn: JsFunction,
    cached_false_fn: JsFunction,
    roll_fn: JsFunction,
) -> Result<JsBotAiSpotEasierFallbackOut> {
    if band_levels.len() != values.len() {
        return Err(Error::from_reason(
            "mismatched bandLevels and values lengths",
        ));
    }
    let bands = decode_band_levels(&band_levels);
    let budget_usize = if !budget.is_finite() || budget <= 0.0 {
        0
    } else if budget >= usize::MAX as f64 {
        usize::MAX
    } else {
        budget.ceil() as usize
    };
    let mut cb = NapiEasierCallbacks {
        env: &env,
        verdict_fn: &verdict_fn,
        cached_false_fn: &cached_false_fn,
        roll_fn: &roll_fn,
        err: RefCell::new(None),
    };
    let out = easier_fallback_select(&bands, &values, budget_usize, do_habit, &mut cb);
    if let Some(e) = cb.err.into_inner() {
        return Err(e);
    }
    Ok(JsBotAiSpotEasierFallbackOut {
        pick_idx: out.pick_idx.map(|i| i as u32),
        capped: out.capped,
        used_habit: out.used_habit,
    })
}

#[napi]
pub fn bot_ai_spot_best_leveling_fallback(
    foreign: Vec<bool>,
    avg_levels: Float64Array,
    densities: Float64Array,
    target_level: f64,
) -> Result<Option<u32>> {
    if foreign.len() != avg_levels.len() || foreign.len() != densities.len() {
        return Err(Error::from_reason(
            "mismatched leveling fallback array lengths",
        ));
    }
    Ok(
        best_leveling_fallback_idx(&foreign, &avg_levels, &densities, target_level)
            .map(|i| i as u32),
    )
}
