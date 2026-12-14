//! Thin, stateless, `worker_threads`-safe Node-API bindings for
//! `l2_bot_economy_core::decision_sections` (`botEcoDecision*`).
//! Zero global mutable state, zero `unsafe`, zero `.unwrap()` / `.expect()` / `panic!()`.

use l2_bot_economy_core::decision_sections::{
    self as core, AffordAtInput, AffordKind, AffordThreshold, CanonicalValue, KitView,
    KitViewInput, LeafDescriptor, LinkValue, MoneyBaseline, OccupationState, PartyView,
    PotionsStockInput, RelationRow, RouteInputs, RoutePoint, RouteTravel, RoundMoved, RoundView,
    RoundViewInput, SemanticFacts, SnapshotContext, SnapshotEarningInput, StateView,
    StateViewInput, StoresInput, SupplyInput, SupplyRow, TravelState, FIELD_ACTIVITIES,
    LINE_BELOW, LINE_OUT, LINK_INPUTS,
};
use napi::bindgen_prelude::*;
use napi::{JsObject, JsUnknown, ValueType};
use napi_derive::napi;

const HASH_MAX_DEPTH: usize = 64;
const BASELINE_MAX_DEPTH: usize = 8;

// ============================================================================
// JsUnknown <-> CanonicalValue / LinkValue / Typed Field Helpers
// ============================================================================

fn js_str(val: JsUnknown) -> Result<String> {
    Ok(val.coerce_to_string()?.into_utf8()?.as_str()?.to_owned())
}

fn opt_js_str(val: JsUnknown) -> Result<Option<String>> {
    match val.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(None),
        _ => Ok(Some(js_str(val)?)),
    }
}

fn get_opt_prop(obj: &JsObject, key: &str) -> Result<Option<JsUnknown>> {
    if !obj.has_named_property(key)? {
        return Ok(None);
    }
    let val: JsUnknown = obj.get_named_property(key)?;
    if matches!(val.get_type()?, ValueType::Undefined | ValueType::Null) {
        Ok(None)
    } else {
        Ok(Some(val))
    }
}

fn get_opt_obj_prop(obj: &JsObject, key: &str) -> Result<Option<JsObject>> {
    match get_opt_prop(obj, key)? {
        Some(v) if v.get_type()? == ValueType::Object => Ok(Some(v.coerce_to_object()?)),
        _ => Ok(None),
    }
}

fn get_opt_str_prop(obj: &JsObject, key: &str) -> Result<Option<String>> {
    match get_opt_prop(obj, key)? {
        Some(v) => Ok(Some(js_str(v)?)),
        None => Ok(None),
    }
}

fn get_bool_prop(obj: &JsObject, key: &str) -> Result<bool> {
    match get_opt_prop(obj, key)? {
        Some(v) => match v.get_type()? {
            ValueType::Boolean => v.coerce_to_bool()?.get_value(),
            ValueType::Number => {
                let n = v.coerce_to_number()?.get_double()?;
                Ok(!n.is_nan() && n != 0.0)
            }
            ValueType::String => Ok(!js_str(v)?.is_empty()),
            ValueType::Object | ValueType::Function | ValueType::Symbol | ValueType::External => {
                Ok(true)
            }
            _ => Ok(false),
        },
        None => Ok(false),
    }
}

fn get_opt_f64_prop(obj: &JsObject, key: &str) -> Result<Option<f64>> {
    match get_opt_prop(obj, key)? {
        Some(v) => Ok(Some(v.coerce_to_number()?.get_double()?)),
        None => Ok(None),
    }
}

fn get_f64_prop_or(obj: &JsObject, key: &str, default: f64) -> Result<f64> {
    match get_opt_prop(obj, key)? {
        Some(v) => Ok(v.coerce_to_number()?.get_double()?),
        None => Ok(default),
    }
}

fn get_f64_prop_or_zero_lossy(obj: &JsObject, key: &str) -> Result<f64> {
    let n = get_f64_prop_or(obj, key, 0.0)?;
    Ok(if n.is_nan() { 0.0 } else { n })
}

fn get_i32_prop_or(obj: &JsObject, key: &str, default: i32) -> Result<i32> {
    let n = get_f64_prop_or(obj, key, f64::from(default))?;
    Ok(if n.is_finite() { n as i32 } else { default })
}

fn get_opt_i32_prop(obj: &JsObject, key: &str) -> Result<Option<i32>> {
    match get_opt_f64_prop(obj, key)? {
        Some(n) if n.is_finite() => Ok(Some(n as i32)),
        _ => Ok(None),
    }
}

#[inline]
fn f64_to_u32(n: f64) -> Option<u32> {
    (n.is_finite() && n >= 0.0 && n <= f64::from(u32::MAX)).then_some(n as u32)
}

fn get_opt_u32_prop(obj: &JsObject, key: &str) -> Result<Option<u32>> {
    Ok(get_opt_f64_prop(obj, key)?.and_then(f64_to_u32))
}

fn js_unknown_to_canonical(val: JsUnknown, depth: usize) -> Result<CanonicalValue> {
    if depth > HASH_MAX_DEPTH {
        return Err(Error::new(
            Status::InvalidArg,
            "decision_hash_depth_exceeded",
        ));
    }
    match val.get_type()? {
        ValueType::Undefined | ValueType::Function | ValueType::Symbol => {
            Ok(CanonicalValue::Undefined)
        }
        ValueType::Null => Ok(CanonicalValue::Null),
        ValueType::Boolean => Ok(CanonicalValue::Bool(val.coerce_to_bool()?.get_value()?)),
        ValueType::Number => Ok(CanonicalValue::Number(val.coerce_to_number()?.get_double()?)),
        ValueType::String => Ok(CanonicalValue::String(js_str(val)?)),
        ValueType::Object => {
            if val.is_array()? {
                let arr = val.coerce_to_object()?;
                let len = arr.get_array_length()?;
                let mut items = Vec::with_capacity((len as usize).min(4096));
                for idx in 0..len {
                    items.push(js_unknown_to_canonical(arr.get_element(idx)?, depth + 1)?);
                }
                Ok(CanonicalValue::Array(items))
            } else {
                let obj = val.coerce_to_object()?;
                let keys = obj.get_property_names()?;
                let len = keys.get_array_length()?;
                let mut entries = Vec::with_capacity((len as usize).min(4096));
                for idx in 0..len {
                    let key = js_str(keys.get_element(idx)?)?;
                    if !obj.has_own_property(&key)? {
                        continue;
                    }
                    let prop: JsUnknown = obj.get_named_property(&key)?;
                    entries.push((key, js_unknown_to_canonical(prop, depth + 1)?));
                }
                Ok(CanonicalValue::Object(entries))
            }
        }
        ValueType::BigInt => Err(Error::new(
            Status::InvalidArg,
            "Do not know how to serialize a BigInt",
        )),
        ValueType::External | ValueType::Unknown => Ok(CanonicalValue::Undefined),
    }
}

fn js_unknown_to_baseline_canonical(val: JsUnknown, depth: usize) -> Result<CanonicalValue> {
    if depth > BASELINE_MAX_DEPTH {
        return Err(Error::new(Status::InvalidArg, "decision_baseline_depth"));
    }
    match val.get_type()? {
        ValueType::Null => Ok(CanonicalValue::Null),
        ValueType::Boolean => Ok(CanonicalValue::Bool(val.coerce_to_bool()?.get_value()?)),
        ValueType::String => Ok(CanonicalValue::String(js_str(val)?)),
        ValueType::Number => {
            let n = val.coerce_to_number()?.get_double()?;
            if n.is_finite() {
                Ok(CanonicalValue::Number(n))
            } else {
                Err(Error::new(Status::InvalidArg, "decision_baseline_value"))
            }
        }
        ValueType::Object => {
            if val.is_array()? {
                let arr = val.coerce_to_object()?;
                let len = arr.get_array_length()?;
                let mut items = Vec::with_capacity((len as usize).min(4096));
                for idx in 0..len {
                    items.push(js_unknown_to_baseline_canonical(
                        arr.get_element(idx)?,
                        depth + 1,
                    )?);
                }
                Ok(CanonicalValue::Array(items))
            } else {
                let obj = val.coerce_to_object()?;
                let keys = obj.get_property_names()?;
                let len = keys.get_array_length()?;
                let mut entries = Vec::with_capacity((len as usize).min(4096));
                for idx in 0..len {
                    let key = js_str(keys.get_element(idx)?)?;
                    if !obj.has_own_property(&key)? {
                        continue;
                    }
                    let prop: JsUnknown = obj.get_named_property(&key)?;
                    if prop.get_type()? == ValueType::Undefined {
                        continue;
                    }
                    entries.push((key, js_unknown_to_baseline_canonical(prop, depth + 1)?));
                }
                Ok(CanonicalValue::Object(entries))
            }
        }
        _ => Err(Error::new(Status::InvalidArg, "decision_baseline_value")),
    }
}

fn canonical_to_js(env: &Env, val: &CanonicalValue) -> Result<JsUnknown> {
    match val {
        CanonicalValue::Undefined => Ok(env.get_undefined()?.into_unknown()),
        CanonicalValue::Null => Ok(env.get_null()?.into_unknown()),
        CanonicalValue::Bool(b) => Ok(env.get_boolean(*b)?.into_unknown()),
        CanonicalValue::Number(n) => Ok(env.create_double(*n)?.into_unknown()),
        CanonicalValue::String(s) => Ok(env.create_string(s)?.into_unknown()),
        CanonicalValue::Array(items) => {
            let mut arr = env.create_array_with_length(items.len())?;
            for (idx, item) in items.iter().enumerate() {
                arr.set_element(idx as u32, canonical_to_js(env, item)?)?;
            }
            Ok(arr.into_unknown())
        }
        CanonicalValue::Object(entries) => {
            let mut obj = env.create_object()?;
            for (key, item) in entries {
                if !matches!(item, CanonicalValue::Undefined) {
                    obj.set_named_property(key, canonical_to_js(env, item)?)?;
                }
            }
            Ok(obj.into_unknown())
        }
    }
}

fn js_unknown_to_link_value(val: JsUnknown) -> Result<LinkValue> {
    match val.get_type()? {
        ValueType::Undefined => Ok(LinkValue::Undefined),
        ValueType::Null => Ok(LinkValue::Null),
        ValueType::Boolean => Ok(LinkValue::Bool(val.coerce_to_bool()?.get_value()?)),
        ValueType::Number => Ok(LinkValue::Num(val.coerce_to_number()?.get_double()?)),
        ValueType::String => Ok(LinkValue::Str(js_str(val)?)),
        _ => Ok(LinkValue::Undefined),
    }
}

fn grade_str_static(grade: &str) -> &'static str {
    match grade {
        "s" => "s",
        "a" => "a",
        "b" => "b",
        "c" => "c",
        "d" => "d",
        _ => "none",
    }
}

fn parse_money_baseline(val: JsUnknown) -> Result<Option<MoneyBaseline>> {
    if val.get_type()? != ValueType::Object || val.is_array()? {
        return Ok(None);
    }
    let obj = val.coerce_to_object()?;
    let afford_at = match get_opt_obj_prop(&obj, "affordAt")? {
        Some(aobj) => match get_opt_f64_prop(&aobj, "at")? {
            Some(at) => {
                let kind_str = get_opt_str_prop(&aobj, "kind")?;
                Some(AffordThreshold {
                    at,
                    kind: AffordKind::from_str_lossy(kind_str.as_deref()),
                })
            }
            None => None,
        },
        None => None,
    };
    Ok(Some(MoneyBaseline {
        afford_at,
        bag_at: get_opt_f64_prop(&obj, "bagAt")?,
        funded_at: get_opt_f64_prop(&obj, "fundedAt")?,
    }))
}

fn parse_route_point(obj: &JsObject) -> Result<RoutePoint> {
    Ok(RoutePoint {
        loc_x: get_f64_prop_or(obj, "locX", 0.0)?,
        loc_y: get_f64_prop_or(obj, "locY", 0.0)?,
        loc_z: get_f64_prop_or(obj, "locZ", 0.0)?,
    })
}

fn supply_rows_to_js(env: &Env, supply: &[SupplyRow; 2]) -> Result<JsObject> {
    let mut arr = env.create_array_with_length(2)?;
    for (idx, row) in supply.iter().enumerate() {
        let mut tuple = env.create_array_with_length(3)?;
        tuple.set_element(0, env.create_string(row.kind)?)?;
        tuple.set_element(1, env.create_double(row.item_id)?)?;
        tuple.set_element(2, env.create_int32(row.status)?)?;
        arr.set_element(idx as u32, tuple)?;
    }
    Ok(arr)
}

fn supply_rows_from_js(val: JsUnknown) -> Result<[SupplyRow; 2]> {
    let mut out = [
        SupplyRow {
            kind: "shots",
            item_id: 0.0,
            status: 0,
        },
        SupplyRow {
            kind: "potions",
            item_id: 0.0,
            status: 0,
        },
    ];
    if val.get_type()? != ValueType::Object || !val.is_array()? {
        return Ok(out);
    }
    let arr = val.coerce_to_object()?;
    let len = arr.get_array_length()?.min(2);
    for idx in 0..len {
        let row_unk: JsUnknown = arr.get_element(idx)?;
        if row_unk.get_type()? != ValueType::Object || !row_unk.is_array()? {
            continue;
        }
        let row = row_unk.coerce_to_object()?;
        let row_len = row.get_array_length()?;
        if row_len >= 2 {
            let id_unk: JsUnknown = row.get_element(1)?;
            if id_unk.get_type()? == ValueType::Number {
                out[idx as usize].item_id = id_unk.coerce_to_number()?.get_double()?;
            }
        }
        if row_len >= 3 {
            let st_unk: JsUnknown = row.get_element(2)?;
            if st_unk.get_type()? == ValueType::Number {
                let n = st_unk.coerce_to_number()?.get_double()?;
                out[idx as usize].status = if n.is_finite() { n as i32 } else { 0 };
            }
        }
    }
    Ok(out)
}

fn parse_relations_array(val: JsUnknown) -> Result<Vec<RelationRow>> {
    if val.get_type()? != ValueType::Object || !val.is_array()? {
        return Ok(Vec::new());
    }
    let arr = val.coerce_to_object()?;
    let len = arr.get_array_length()?;
    let mut rows = Vec::with_capacity((len as usize).min(4096));
    for idx in 0..len {
        let elem: JsUnknown = arr.get_element(idx)?;
        if elem.get_type()? != ValueType::Object {
            continue;
        }
        let obj = elem.coerce_to_object()?;
        rows.push(RelationRow {
            target_id: get_opt_f64_prop(&obj, "targetId")?,
            trust: get_opt_f64_prop(&obj, "trust")?,
            affinity: get_opt_f64_prop(&obj, "affinity")?,
            hostility: get_opt_f64_prop(&obj, "hostility")?,
            anger: get_opt_f64_prop(&obj, "anger")?,
        });
    }
    Ok(rows)
}

fn write_semantic_facts_props(env: &Env, obj: &mut JsObject, facts: &SemanticFacts) -> Result<()> {
    obj.set_named_property("build", facts.build)?;
    obj.set_named_property("gear", facts.gear)?;
    obj.set_named_property("grade", facts.grade)?;
    obj.set_named_property("outleveled", facts.outleveled)?;
    match facts.recipes {
        Some(r) => obj.set_named_property("recipes", r)?,
        None => obj.set_named_property("recipes", env.get_null()?)?,
    }
    obj.set_named_property("relations", facts.relations)?;
    obj.set_named_property("clan", facts.clan)?;
    obj.set_named_property("party", facts.party)?;
    obj.set_named_property("occupation", facts.occupation)?;
    obj.set_named_property("dead", facts.dead)?;
    obj.set_named_property("riskDeaths", facts.risk_deaths)?;
    obj.set_named_property("recovery", facts.recovery)?;
    obj.set_named_property("karma", facts.karma)?;
    obj.set_named_property("lines", facts.lines)?;
    obj.set_named_property("stores", facts.stores)?;
    obj.set_named_property("bag", facts.bag)?;
    obj.set_named_property("bagNeed", facts.bag_need)?;
    obj.set_named_property("kills", facts.kills)?;
    obj.set_named_property("stall", facts.stall)?;
    obj.set_named_property("outgrown", facts.outgrown)?;
    Ok(())
}

fn semantic_facts_to_js(env: &Env, facts: &SemanticFacts) -> Result<JsObject> {
    let mut obj = env.create_object()?;
    write_semantic_facts_props(env, &mut obj, facts)?;
    Ok(obj)
}

fn semantic_facts_from_js(obj: &JsObject) -> Result<SemanticFacts> {
    let grade = grade_str_static(
        get_opt_str_prop(obj, "grade")?
            .as_deref()
            .unwrap_or("none"),
    );
    Ok(SemanticFacts {
        build: get_opt_u32_prop(obj, "build")?.unwrap_or(0),
        gear: get_opt_u32_prop(obj, "gear")?.unwrap_or(0),
        grade,
        outleveled: get_i32_prop_or(obj, "outleveled", 0)?,
        recipes: get_opt_u32_prop(obj, "recipes")?,
        relations: get_opt_u32_prop(obj, "relations")?.unwrap_or(0),
        clan: get_f64_prop_or(obj, "clan", 0.0)?,
        party: get_opt_u32_prop(obj, "party")?.unwrap_or(0),
        occupation: get_opt_u32_prop(obj, "occupation")?.unwrap_or(0),
        dead: get_i32_prop_or(obj, "dead", 0)?,
        risk_deaths: get_f64_prop_or(obj, "riskDeaths", 0.0)?,
        recovery: get_f64_prop_or(obj, "recovery", 0.0)?,
        karma: get_i32_prop_or(obj, "karma", 0)?,
        lines: get_i32_prop_or(obj, "lines", 0)?,
        stores: get_opt_u32_prop(obj, "stores")?.unwrap_or(0),
        bag: get_opt_u32_prop(obj, "bag")?.unwrap_or(0),
        bag_need: get_i32_prop_or(obj, "bagNeed", 0)?,
        kills: get_f64_prop_or(obj, "kills", 0.0)?,
        stall: get_f64_prop_or(obj, "stall", 0.0)?,
        outgrown: get_i32_prop_or(obj, "outgrown", 0)?,
    })
}

fn parse_kit_from_state(state: &JsObject, kit_hashes: Vec<u32>, gear: u32) -> Result<KitViewInput> {
    let stats = get_opt_obj_prop(state, "stats")?;
    let craft_level = get_opt_f64_prop(state, "craftLevel")?;
    let dwarven_craft_level = match &stats {
        Some(s) => get_opt_f64_prop(s, "dwarvenCraftLevel")?,
        None => None,
    };
    let craft_station_id = match &stats {
        Some(s) => match get_opt_prop(s, "craftStationId")? {
            Some(v) => {
                let c = js_unknown_to_canonical(v, 0)?;
                if matches!(c, CanonicalValue::Undefined) {
                    CanonicalValue::Null
                } else {
                    c
                }
            }
            None => CanonicalValue::Null,
        },
        None => CanonicalValue::Null,
    };
    let karma = match &stats {
        Some(s) => get_f64_prop_or_zero_lossy(s, "karma")?,
        None => 0.0,
    };
    Ok(KitViewInput {
        kit_hashes,
        gear,
        craft_level,
        dwarven_craft_level,
        craft_station_id,
        karma,
    })
}

fn parse_u32_array(val: JsUnknown) -> Result<Vec<u32>> {
    if val.get_type()? != ValueType::Object || !val.is_array()? {
        return Ok(Vec::new());
    }
    let arr = val.coerce_to_object()?;
    let len = arr.get_array_length()?;
    let mut out = Vec::with_capacity((len as usize).min(4096));
    for idx in 0..len {
        let elem: JsUnknown = arr.get_element(idx)?;
        if elem.get_type()? == ValueType::Number {
            if let Some(v) = f64_to_u32(elem.coerce_to_number()?.get_double()?) {
                out.push(v);
            }
        }
    }
    Ok(out)
}

fn parse_recipes_array(obj: &JsObject, key: &str) -> Result<Option<Vec<i64>>> {
    match get_opt_prop(obj, key)? {
        Some(v) if v.get_type()? == ValueType::Object && v.is_array()? => {
            let arr = v.coerce_to_object()?;
            let len = arr.get_array_length()?;
            let mut out = Vec::with_capacity((len as usize).min(4096));
            for idx in 0..len {
                let elem: JsUnknown = arr.get_element(idx)?;
                if elem.get_type()? == ValueType::Number {
                    let n = elem.coerce_to_number()?.get_double()?;
                    if n.is_finite() {
                        out.push(n as i64);
                    }
                }
            }
            Ok(Some(out))
        }
        _ => Ok(None),
    }
}

// ============================================================================
// Typed N-API Structs (minimal, only where JS passes module-resolved data)
// ============================================================================

#[napi(object)]
pub struct JsUnspentFlags {
    pub changed: bool,
    pub drop_afford: bool,
    pub drop_bag: bool,
    pub drop_funded: bool,
}

#[napi(object)]
pub struct JsSupplyInput {
    pub kit_rates: Option<Vec<f64>>,
    pub shots_per_hour: f64,
    pub potions_per_hour: f64,
    pub shot_id: f64,
    pub shot_inventory_amount: f64,
    pub shot_beginner_amount: f64,
    pub potion_id: f64,
    pub potion_inventory_amount: f64,
}

impl JsSupplyInput {
    fn as_core(&self) -> SupplyInput<'_> {
        SupplyInput {
            kit_rates: self.kit_rates.as_deref(),
            shots_per_hour: self.shots_per_hour,
            potions_per_hour: self.potions_per_hour,
            shot_id: self.shot_id,
            shot_inventory_amount: self.shot_inventory_amount,
            shot_beginner_amount: self.shot_beginner_amount,
            potion_id: self.potion_id,
            potion_inventory_amount: self.potion_inventory_amount,
        }
    }
}

#[napi(object)]
pub struct JsOutleveledInput {
    pub earning_spot_id: Option<String>,
    pub earning_outleveled: i32,
    pub state_spot_id: Option<String>,
    pub party_id: String,
    pub in_town_zone: bool,
    pub activity: Option<String>,
    pub state_outleveled: i32,
}

impl JsOutleveledInput {
    fn eval(&self) -> i32 {
        core::outleveled_on(
            self.earning_spot_id.as_deref(),
            self.earning_outleveled,
            self.state_spot_id.as_deref(),
            &self.party_id,
            self.in_town_zone,
            self.activity.as_deref(),
            self.state_outleveled,
        )
    }
}

#[napi(object)]
pub struct JsRoundMoved {
    pub supply: bool,
    pub bag: bool,
}

#[napi(object)]
pub struct JsRoundViewInput {
    pub level: f64,
    pub outleveled_input: JsOutleveledInput,
    pub fights_won: f64,
    pub stall_kills: f64,
    pub supply_input: JsSupplyInput,
    pub bag_need: i32,
}

type ParsedSupplyInput = (Option<Vec<f64>>, f64, f64, f64, f64, f64, f64, f64);

fn parse_supply_input_obj(obj: &JsObject) -> Result<ParsedSupplyInput> {
    let kit_rates = match get_opt_prop(obj, "kitRates")? {
        Some(v) if v.get_type()? == ValueType::Object && v.is_array()? => {
            let arr = v.coerce_to_object()?;
            let len = arr.get_array_length()?;
            let mut out = Vec::with_capacity((len as usize).min(4096));
            for idx in 0..len {
                let elem: JsUnknown = arr.get_element(idx)?;
                out.push(if elem.get_type()? == ValueType::Number {
                    elem.coerce_to_number()?.get_double()?
                } else {
                    f64::NAN
                });
            }
            Some(out)
        }
        _ => None,
    };
    Ok((
        kit_rates,
        get_f64_prop_or_zero_lossy(obj, "shotsPerHour")?,
        get_f64_prop_or_zero_lossy(obj, "potionsPerHour")?,
        get_f64_prop_or_zero_lossy(obj, "shotId")?,
        get_f64_prop_or_zero_lossy(obj, "shotInventoryAmount")?,
        get_f64_prop_or_zero_lossy(obj, "shotBeginnerAmount")?,
        get_f64_prop_or_zero_lossy(obj, "potionId")?,
        get_f64_prop_or_zero_lossy(obj, "potionInventoryAmount")?,
    ))
}

fn parse_outleveled_obj(obj: &JsObject) -> Result<i32> {
    Ok(core::outleveled_on(
        get_opt_str_prop(obj, "earningSpotId")?.as_deref(),
        get_i32_prop_or(obj, "earningOutleveled", 0)?,
        get_opt_str_prop(obj, "stateSpotId")?.as_deref(),
        get_opt_str_prop(obj, "partyId")?.as_deref().unwrap_or(""),
        get_bool_prop(obj, "inTownZone")?,
        get_opt_str_prop(obj, "activity")?.as_deref(),
        get_i32_prop_or(obj, "stateOutleveled", 0)?,
    ))
}

struct OwnedStateViewInput {
    kit_input: KitViewInput,
    recipes: Option<Vec<i64>>,
    party: Option<PartyView>,
    clan_id: f64,
    relations: Vec<RelationRow>,
    activity: Option<String>,
    spot_id: Option<CanonicalValue>,
    hp: Option<f64>,
    window_deaths: f64,
    recovery_level_penalty: f64,
    level: f64,
    outleveled: i32,
    fights_won: f64,
    stall_kills: f64,
    kit_rates: Option<Vec<f64>>,
    shots_per_hour: f64,
    potions_per_hour: f64,
    shot_id: f64,
    shot_inventory_amount: f64,
    shot_beginner_amount: f64,
    potion_id: f64,
    potion_inventory_amount: f64,
    bag_need: i32,
    outgrown: i32,
    stores: Vec<CanonicalValue>,
}

impl OwnedStateViewInput {
    fn from_state_and_extras(state: &JsObject, extras: &JsObject) -> Result<Self> {
        let stats = get_opt_obj_prop(state, "stats")?;
        let kit_hashes = parse_u32_array(extras.get_named_property("kitHashes")?)?;
        let gear = get_opt_u32_prop(extras, "gear")?.unwrap_or(0);
        let kit_input = parse_kit_from_state(state, kit_hashes, gear)?;

        let recipes = parse_recipes_array(extras, "recipes")?;

        let party = match get_opt_obj_prop(state, "party")? {
            Some(pobj) => {
                let pobj_pid = get_opt_str_prop(&pobj, "partyId")?;
                let top_pid = get_opt_str_prop(state, "partyId")?;
                let has_party_id = pobj_pid.as_deref().is_some_and(|s| !s.is_empty())
                    || top_pid.as_deref().is_some_and(|s| !s.is_empty());
                if has_party_id {
                    Some(PartyView {
                        party_id: pobj_pid,
                        role: get_opt_str_prop(&pobj, "role")?,
                    })
                } else {
                    None
                }
            }
            None => None,
        };

        let clan_id = match get_opt_f64_prop(state, "clanId")? {
            Some(n) => n,
            None => match &stats {
                Some(s) => get_opt_f64_prop(s, "clanId")?.unwrap_or(0.0),
                None => 0.0,
            },
        };

        let relations = match &stats {
            Some(s) => match get_opt_prop(s, "relations")? {
                Some(v) => parse_relations_array(v)?,
                None => Vec::new(),
            },
            None => Vec::new(),
        };

        let spot_id = match get_opt_prop(state, "spotId")? {
            Some(v) => Some(js_unknown_to_canonical(v, 0)?),
            None => None,
        };

        let hp = match get_opt_obj_prop(state, "vitals")? {
            Some(vobj) if vobj.has_named_property("hp")? => {
                let hp_unk: JsUnknown = vobj.get_named_property("hp")?;
                match hp_unk.get_type()? {
                    ValueType::Undefined => None,
                    ValueType::Null => Some(0.0),
                    _ => Some(hp_unk.coerce_to_number()?.get_double()?),
                }
            }
            _ => None,
        };

        let window_deaths = match &stats {
            Some(s) => match get_opt_obj_prop(s, "spotRisk")? {
                Some(sr) => get_f64_prop_or_zero_lossy(&sr, "windowDeaths")?,
                None => 0.0,
            },
            None => 0.0,
        };
        let fights_won = match &stats {
            Some(s) => get_f64_prop_or_zero_lossy(s, "fightsWon")?,
            None => 0.0,
        };
        let stall_kills = match &stats {
            Some(s) => match get_opt_obj_prop(s, "equipmentPlan")? {
                Some(ep) => match get_opt_obj_prop(&ep, "stall")? {
                    Some(st) => get_f64_prop_or_zero_lossy(&st, "kills")?,
                    None => 0.0,
                },
                None => 0.0,
            },
            None => 0.0,
        };

        let supply_obj: JsObject = extras.get_named_property("supply")?;
        let (
            kit_rates,
            shots_per_hour,
            potions_per_hour,
            shot_id,
            shot_inventory_amount,
            shot_beginner_amount,
            potion_id,
            potion_inventory_amount,
        ) = parse_supply_input_obj(&supply_obj)?;

        let outleveled_obj: JsObject = extras.get_named_property("outleveled")?;
        let outleveled = parse_outleveled_obj(&outleveled_obj)?;

        let demand_keys = match &stats {
            Some(s) => match get_opt_obj_prop(s, "clanMaterialDemand")? {
                Some(dobj) => {
                    let keys = dobj.get_property_names()?;
                    let len = keys.get_array_length()?;
                    let mut out = Vec::with_capacity((len as usize).min(4096));
                    for idx in 0..len {
                        let key = js_str(keys.get_element(idx)?)?;
                        if dobj.has_own_property(&key)? {
                            out.push(key);
                        }
                    }
                    Some(out)
                }
                None => None,
            },
            None => None,
        };
        let clan_shot_refill = match &stats {
            Some(s) => match get_opt_prop(s, "clanShotRefill")? {
                Some(v) => Some(js_unknown_to_canonical(v, 0)?),
                None => None,
            },
            None => None,
        };
        let crystal_identity = match get_opt_prop(extras, "crystalIdentity")? {
            Some(v) => Some(js_unknown_to_canonical(v, 0)?),
            None => None,
        };
        let stores = core::stores_of(&StoresInput {
            demand_keys,
            request_identity: get_opt_str_prop(extras, "requestIdentity")?,
            has_warehouse: get_bool_prop(extras, "hasWarehouse")?,
            crystal_identity,
            dye_version: get_f64_prop_or(extras, "dyeVersion", 0.0)?,
            clan_shot_refill,
        });

        Ok(Self {
            kit_input,
            recipes,
            party,
            clan_id,
            relations,
            activity: get_opt_str_prop(state, "activity")?,
            spot_id,
            hp,
            window_deaths,
            recovery_level_penalty: get_f64_prop_or_zero_lossy(extras, "recovery")?,
            level: get_f64_prop_or_zero_lossy(state, "level")?,
            outleveled,
            fights_won,
            stall_kills,
            kit_rates,
            shots_per_hour,
            potions_per_hour,
            shot_id,
            shot_inventory_amount,
            shot_beginner_amount,
            potion_id,
            potion_inventory_amount,
            bag_need: get_i32_prop_or(extras, "bagNeed", 0)?,
            outgrown: get_i32_prop_or(extras, "outgrown", 0)?,
            stores,
        })
    }

    fn borrow(&self) -> StateViewInput<'_> {
        StateViewInput {
            kit_input: self.kit_input.clone(),
            recipes: self.recipes.clone(),
            party: self.party.clone(),
            clan_id: self.clan_id,
            relations: self.relations.clone(),
            activity: self.activity.clone(),
            spot_id: self.spot_id.clone(),
            hp: self.hp,
            window_deaths: self.window_deaths,
            recovery_level_penalty: self.recovery_level_penalty,
            round_input: RoundViewInput {
                level: self.level,
                outleveled: self.outleveled,
                fights_won: self.fights_won,
                stall_kills: self.stall_kills,
                supply_input: SupplyInput {
                    kit_rates: self.kit_rates.as_deref(),
                    shots_per_hour: self.shots_per_hour,
                    potions_per_hour: self.potions_per_hour,
                    shot_id: self.shot_id,
                    shot_inventory_amount: self.shot_inventory_amount,
                    shot_beginner_amount: self.shot_beginner_amount,
                    potion_id: self.potion_id,
                    potion_inventory_amount: self.potion_inventory_amount,
                },
                bag_need: self.bag_need,
            },
            outgrown: self.outgrown,
            stores: self.stores.clone(),
        }
    }
}

fn parse_occupation_state(val: JsUnknown) -> Result<OccupationState> {
    if val.get_type()? != ValueType::Object {
        return Ok(OccupationState::default());
    }
    let obj = val.coerce_to_object()?;
    let stats_opt = get_opt_obj_prop(&obj, "stats")?;
    let (
        trade_meeting,
        party_market_return,
        forced_market_cleanup,
        has_market_return,
        has_town_visit,
        hunt_spot_id,
        travel,
    ) = if let Some(stats) = stats_opt {
        let hunt_spot_id = match get_opt_obj_prop(&stats, "huntSpot")? {
            Some(hs) => get_opt_str_prop(&hs, "spotId")?,
            None => None,
        };
        let travel = match get_opt_obj_prop(&stats, "travel")? {
            Some(tobj) => Some(TravelState {
                spot_id: get_opt_str_prop(&tobj, "spotId")?,
                arrival_activity: get_opt_str_prop(&tobj, "arrivalActivity")?,
                arrival_event: get_opt_str_prop(&tobj, "arrivalEvent")?,
                town_name: get_opt_str_prop(&tobj, "townName")?,
                has_cause: get_bool_prop(&tobj, "cause")?,
                reason: get_opt_str_prop(&tobj, "reason")?,
            }),
            None => None,
        };
        (
            get_bool_prop(&stats, "tradeMeeting")?,
            get_bool_prop(&stats, "partyMarketReturn")?,
            get_bool_prop(&stats, "forcedMarketCleanup")?,
            get_bool_prop(&stats, "marketReturn")?,
            get_bool_prop(&stats, "townVisit")?,
            hunt_spot_id,
            travel,
        )
    } else {
        (false, false, false, false, false, None, None)
    };
    Ok(OccupationState {
        phase: get_opt_str_prop(&obj, "phase")?,
        activity: get_opt_str_prop(&obj, "activity")?,
        spot_id: get_opt_str_prop(&obj, "spotId")?,
        current_region: get_opt_str_prop(&obj, "currentRegion")?,
        trade_meeting,
        party_market_return,
        forced_market_cleanup,
        has_market_return,
        has_town_visit,
        hunt_spot_id,
        travel,
    })
}

fn parse_leaf_descriptor(val: JsUnknown) -> Result<Option<LeafDescriptor>> {
    if val.get_type()? != ValueType::Object {
        return Ok(None);
    }
    let obj = val.coerce_to_object()?;
    Ok(Some(LeafDescriptor {
        activity: get_opt_str_prop(&obj, "activity")?,
        spot_id: get_opt_str_prop(&obj, "spotId")?,
        town: get_opt_str_prop(&obj, "town")?,
    }))
}

// ============================================================================
// Exported N-API Functions
// ============================================================================

#[napi]
pub fn bot_eco_decision_constants(env: Env) -> Result<JsObject> {
    let mut out = env.create_object()?;
    let mut field_arr = env.create_array_with_length(FIELD_ACTIVITIES.len())?;
    for (idx, act) in FIELD_ACTIVITIES.iter().enumerate() {
        field_arr.set_element(idx as u32, env.create_string(act)?)?;
    }
    out.set_named_property("fieldActivities", field_arr)?;
    out.set_named_property("lineBelow", LINE_BELOW)?;
    out.set_named_property("lineOut", LINE_OUT)?;

    let mut links = env.create_object()?;
    for &(name, spec) in LINK_INPUTS {
        let mut entry = env.create_object()?;
        let str_arr = |items: &[&str]| -> Result<JsObject> {
            let mut arr = env.create_array_with_length(items.len())?;
            for (idx, item) in items.iter().enumerate() {
                arr.set_element(idx as u32, env.create_string(item)?)?;
            }
            Ok(arr)
        };
        entry.set_named_property("discrete", str_arr(spec.discrete)?)?;
        entry.set_named_property("continuous", str_arr(spec.continuous)?)?;
        entry.set_named_property("events", str_arr(spec.events)?)?;
        links.set_named_property(name, entry)?;
    }
    out.set_named_property("linkInputs", links)?;
    Ok(out)
}

#[napi]
pub fn bot_eco_decision_hash(val: JsUnknown) -> Result<u32> {
    if val.get_type()? == ValueType::Undefined {
        return Err(Error::new(
            Status::InvalidArg,
            "Cannot compute DecisionSections.hash of undefined",
        ));
    }
    Ok(core::hash(&js_unknown_to_canonical(val, 0)?))
}

#[napi]
pub fn bot_eco_decision_baseline_identity(baseline: JsUnknown) -> Result<Option<String>> {
    if baseline.get_type()? != ValueType::Object || baseline.is_array()? {
        return Ok(None);
    }
    Ok(core::baseline_identity(&js_unknown_to_baseline_canonical(
        baseline, 0,
    )?))
}

#[napi]
pub fn bot_eco_decision_party_id_of(
    party_nested_id: Option<String>,
    top_party_id: Option<String>,
) -> String {
    core::party_id_of(party_nested_id.as_deref(), top_party_id.as_deref())
}

#[napi]
pub fn bot_eco_decision_routed_source_of(
    status: Option<String>,
    routed_spot_id: Option<String>,
    next_spot_id: Option<String>,
    party_nested_id: Option<String>,
    top_party_id: Option<String>,
) -> Option<String> {
    let pid = core::party_id_of(party_nested_id.as_deref(), top_party_id.as_deref());
    core::routed_source_of(
        status.as_deref(),
        routed_spot_id.as_deref(),
        next_spot_id.as_deref(),
        &pid,
    )
}

#[napi]
pub fn bot_eco_decision_money_crossings(
    wallet: JsUnknown,
    baseline: JsUnknown,
    bag: JsUnknown,
) -> Result<Vec<&'static str>> {
    let w = if wallet.get_type()? == ValueType::Number {
        wallet.coerce_to_number()?.get_double()?
    } else {
        f64::NAN
    };
    let b = if bag.get_type()? == ValueType::Undefined {
        None
    } else {
        Some(bag.coerce_to_number()?.get_double()?)
    };
    let base = parse_money_baseline(baseline)?;
    Ok(core::money_crossings(w, base.as_ref(), b))
}

#[napi]
pub fn bot_eco_decision_unspent(
    baseline: JsUnknown,
    wallet: f64,
    bag: JsUnknown,
) -> Result<Option<JsUnspentFlags>> {
    let Some(before) = parse_money_baseline(baseline)? else {
        return Ok(None);
    };
    let b = if bag.get_type()? == ValueType::Undefined {
        None
    } else {
        Some(bag.coerce_to_number()?.get_double()?)
    };
    let Some(after) = core::unspent(Some(&before), wallet, b) else {
        return Ok(None);
    };
    let drop_afford = before.afford_at.is_some() && after.afford_at.is_none();
    let drop_bag = before.bag_at.is_some() && after.bag_at.is_none();
    let drop_funded = before.funded_at.is_some() && after.funded_at.is_none();
    Ok(Some(JsUnspentFlags {
        changed: drop_afford || drop_bag || drop_funded,
        drop_afford,
        drop_bag,
        drop_funded,
    }))
}

#[napi]
pub fn bot_eco_decision_route_versions(env: Env, r: JsObject) -> Result<JsObject> {
    let inv = get_opt_obj_prop(&r, "inventory")?;
    let scroll_obj = match inv {
        Some(i) => get_opt_obj_prop(&i, "736")?,
        None => None,
    };
    let scroll_amount = match scroll_obj {
        Some(s) => get_f64_prop_or(&s, "amount", 0.0)?,
        None => 0.0,
    };
    let stats = get_opt_obj_prop(&r, "stats")?;
    let (karma, market_return_loc, travel) = match &stats {
        Some(s) => {
            let mr_loc = match get_opt_obj_prop(s, "marketReturn")? {
                Some(m) => get_opt_obj_prop(&m, "loc")?,
                None => None,
            };
            let mr = mr_loc.map(|l| parse_route_point(&l)).transpose()?;
            let tr = match get_opt_obj_prop(s, "travel")? {
                Some(t) => Some(RouteTravel {
                    town_name: get_opt_str_prop(&t, "townName")?,
                    arrival_activity: get_opt_str_prop(&t, "arrivalActivity")?,
                    to: get_opt_obj_prop(&t, "to")?
                        .map(|pt| parse_route_point(&pt))
                        .transpose()?,
                }),
                None => None,
            };
            (get_f64_prop_or(s, "karma", 0.0)?, mr, tr)
        }
        None => (0.0, None, None),
    };
    let route = RouteInputs {
        activity: get_opt_str_prop(&r, "activity")?.unwrap_or_default(),
        current_region: get_opt_str_prop(&r, "currentRegion")?,
        loc: get_opt_obj_prop(&r, "loc")?
            .map(|pt| parse_route_point(&pt))
            .transpose()?,
        scroll_amount,
        karma,
        market_return_loc,
        travel,
    };
    let v = core::route_versions(&route);
    let mut obj = env.create_object()?;
    obj.set_named_property("route", v.route)?;
    obj.set_named_property("route.activity", v.activity)?;
    match v.region {
        Some(reg) => obj.set_named_property("route.region", reg)?,
        None => obj.set_named_property("route.region", env.get_null()?)?,
    }
    obj.set_named_property("route.loc", v.loc)?;
    obj.set_named_property("route.scroll", v.scroll)?;
    obj.set_named_property("route.karma", v.karma)?;
    obj.set_named_property("route.return", v.return_hash)?;
    obj.set_named_property("route.travel", v.travel_hash)?;
    Ok(obj)
}

#[napi]
pub fn bot_eco_decision_moved_input(
    link: String,
    before: JsObject,
    now: JsObject,
    error: Option<f64>,
    bounds: Option<JsObject>,
) -> Result<String> {
    let Some(spec) = core::link_inputs(&link) else {
        return Ok(String::new());
    };
    let mut before_vals = Vec::with_capacity(spec.discrete.len() + spec.continuous.len());
    let mut now_vals = Vec::with_capacity(spec.discrete.len() + spec.continuous.len());
    for &name in spec.discrete.iter().chain(spec.continuous.iter()) {
        before_vals.push((
            name,
            js_unknown_to_link_value(before.get_named_property(name)?)?,
        ));
        now_vals.push((
            name,
            js_unknown_to_link_value(now.get_named_property(name)?)?,
        ));
    }
    let mut bound_pairs = Vec::new();
    if let Some(bobj) = bounds {
        for &name in spec.continuous {
            if let Some(range_unk) = get_opt_prop(&bobj, name)? {
                if range_unk.get_type()? == ValueType::Object && range_unk.is_array()? {
                    let arr = range_unk.coerce_to_object()?;
                    if arr.get_array_length()? >= 2 {
                        let lo = arr
                            .get_element::<JsUnknown>(0)?
                            .coerce_to_number()?
                            .get_double()?;
                        let hi = arr
                            .get_element::<JsUnknown>(1)?
                            .coerce_to_number()?
                            .get_double()?;
                        bound_pairs.push((name, [lo, hi]));
                    }
                }
            }
        }
    }
    Ok(core::moved_input_with_spec(
        spec,
        &before_vals,
        &now_vals,
        error.unwrap_or(0.0),
        &bound_pairs,
    )
    .to_string())
}

#[napi]
pub fn bot_eco_decision_kit(kit_hashes: Vec<u32>, gear: u32, state: JsObject) -> Result<u32> {
    Ok(core::kit(&parse_kit_from_state(&state, kit_hashes, gear)?))
}

#[napi]
pub fn bot_eco_decision_kit_moved(before_build: Option<u32>, after_build: Option<u32>) -> bool {
    core::kit_moved(before_build, after_build)
}

#[napi]
pub fn bot_eco_decision_grade_of_level(level: f64) -> &'static str {
    core::grade_of_level(level)
}

#[napi]
pub fn bot_eco_decision_income_error(
    knowledge_enabled: bool,
    understanding: Option<f64>,
    lifelong_kills: Option<f64>,
    fights_won: Option<f64>,
    half_life: f64,
) -> Result<f64> {
    core::income_error(
        knowledge_enabled,
        understanding,
        lifelong_kills,
        fights_won,
        half_life,
    )
    .map_err(|msg| Error::new(Status::InvalidArg, msg))
}

#[napi]
pub fn bot_eco_decision_supply_of(env: Env, input: JsSupplyInput) -> Result<JsObject> {
    supply_rows_to_js(&env, &core::supply_of(&input.as_core()))
}

#[napi]
pub fn bot_eco_decision_lines_of(supply: JsUnknown) -> Result<i32> {
    Ok(core::lines_of(&supply_rows_from_js(supply)?))
}

#[napi]
pub fn bot_eco_decision_line_at(lines: i32, kind: String) -> i32 {
    core::line_at(lines, &kind)
}

#[napi]
pub fn bot_eco_decision_relation_target_ids(
    env: Env,
    memory_relations: JsUnknown,
    stats_relations: JsUnknown,
) -> Result<JsObject> {
    let mem = if memory_relations.get_type()? == ValueType::Object && memory_relations.is_array()?
    {
        Some(parse_relations_array(memory_relations)?)
    } else {
        None
    };
    let stats = parse_relations_array(stats_relations)?;
    let [friend, enemy] = core::relation_target_ids(mem.as_deref(), &stats);
    let mut arr = env.create_array_with_length(2)?;
    match friend {
        Some(id) => arr.set_element(0, env.create_double(id)?)?,
        None => arr.set_element(0, env.get_null()?)?,
    }
    match enemy {
        Some(id) => arr.set_element(1, env.create_double(id)?)?,
        None => arr.set_element(1, env.get_null()?)?,
    }
    Ok(arr)
}

#[napi]
pub fn bot_eco_decision_round_view(
    env: Env,
    input: JsRoundViewInput,
    was: Option<JsObject>,
    moved: Option<JsRoundMoved>,
) -> Result<JsObject> {
    let was_rv = if let Some(wobj) = was {
        Some(RoundView {
            grade: grade_str_static(
                get_opt_str_prop(&wobj, "grade")?
                    .as_deref()
                    .unwrap_or("none"),
            ),
            outleveled: get_i32_prop_or(&wobj, "outleveled", 0)?,
            kills: get_f64_prop_or(&wobj, "kills", 0.0)?,
            stall: get_f64_prop_or(&wobj, "stall", 0.0)?,
            supply: supply_rows_from_js(wobj.get_named_property("supply")?)?,
            bag_need: get_i32_prop_or(&wobj, "bagNeed", 0)?,
        })
    } else {
        None
    };
    let moved_rv = moved.map(|m| RoundMoved {
        supply: m.supply,
        bag: m.bag,
    });
    let rv_input = RoundViewInput {
        level: input.level,
        outleveled: input.outleveled_input.eval(),
        fights_won: input.fights_won,
        stall_kills: input.stall_kills,
        supply_input: input.supply_input.as_core(),
        bag_need: input.bag_need,
    };
    let rv = core::round_view(&rv_input, was_rv.as_ref(), moved_rv);
    let mut out = env.create_object()?;
    out.set_named_property("grade", rv.grade)?;
    out.set_named_property("outleveled", rv.outleveled)?;
    out.set_named_property("kills", rv.kills)?;
    out.set_named_property("stall", rv.stall)?;
    out.set_named_property("supply", supply_rows_to_js(&env, &rv.supply)?)?;
    out.set_named_property("bagNeed", rv.bag_need)?;
    Ok(out)
}

#[napi]
pub fn bot_eco_decision_state_view(
    env: Env,
    state: JsObject,
    extras: JsObject,
) -> Result<JsObject> {
    let owned = OwnedStateViewInput::from_state_and_extras(&state, &extras)?;
    let sv = core::state_view(&owned.borrow());

    let mut out = env.create_object()?;
    let mut hashes = env.create_array_with_length(sv.kit.kit_hashes.len())?;
    for (idx, &h) in sv.kit.kit_hashes.iter().enumerate() {
        hashes.set_element(idx as u32, env.create_uint32(h)?)?;
    }
    out.set_named_property("kitHashes", hashes)?;
    out.set_named_property("gear", sv.kit.gear)?;
    out.set_named_property("craftLevel", sv.kit.craft_level)?;
    out.set_named_property(
        "craftStationId",
        canonical_to_js(&env, &sv.kit.craft_station_id)?,
    )?;
    out.set_named_property("closesTowns", sv.kit.closes_towns)?;

    match &sv.recipes {
        Some(ids) => {
            let mut rarr = env.create_array_with_length(ids.len())?;
            for (idx, &id) in ids.iter().enumerate() {
                rarr.set_element(idx as u32, env.create_double(id as f64)?)?;
            }
            out.set_named_property("recipes", rarr)?;
        }
        None => out.set_named_property("recipes", env.get_null()?)?,
    }
    match &sv.party {
        Some(p) => {
            let mut pobj = env.create_object()?;
            match &p.party_id {
                Some(id) => pobj.set_named_property("partyId", id.as_str())?,
                None => pobj.set_named_property("partyId", env.get_null()?)?,
            }
            match &p.role {
                Some(r) => pobj.set_named_property("role", r.as_str())?,
                None => pobj.set_named_property("role", env.get_null()?)?,
            }
            out.set_named_property("party", pobj)?;
        }
        None => out.set_named_property("party", env.get_null()?)?,
    }
    out.set_named_property("clanId", sv.clan_id)?;
    out.set_named_property("relationTargets", env.get_null()?)?;
    match &sv.activity {
        Some(a) => out.set_named_property("activity", a.as_str())?,
        None => out.set_named_property("activity", env.get_undefined()?)?,
    }
    match &sv.spot_id {
        Some(s) => out.set_named_property("spotId", canonical_to_js(&env, s)?)?,
        None => out.set_named_property("spotId", env.get_undefined()?)?,
    }
    out.set_named_property("stats", env.create_object()?)?;
    out.set_named_property("dead", sv.dead)?;
    out.set_named_property("riskDeaths", sv.risk_deaths)?;
    out.set_named_property("recovery", sv.recovery)?;
    out.set_named_property("karma", sv.karma)?;
    out.set_named_property("grade", sv.round.grade)?;
    out.set_named_property("outleveled", sv.round.outleveled)?;
    out.set_named_property("kills", sv.round.kills)?;
    out.set_named_property("stall", sv.round.stall)?;
    out.set_named_property("supply", supply_rows_to_js(&env, &sv.round.supply)?)?;
    out.set_named_property("bagNeed", sv.round.bag_need)?;
    out.set_named_property("outgrown", sv.outgrown)?;

    let mut stores_arr = env.create_array_with_length(sv.stores.len())?;
    for (idx, item) in sv.stores.iter().enumerate() {
        stores_arr.set_element(idx as u32, canonical_to_js(&env, item)?)?;
    }
    out.set_named_property("stores", stores_arr)?;
    Ok(out)
}

#[napi]
pub fn bot_eco_decision_facts_of(
    env: Env,
    view: JsObject,
    memory_relations: JsUnknown,
) -> Result<JsObject> {
    let kit_hashes = parse_u32_array(view.get_named_property("kitHashes")?)?;
    let craft_station_id = match get_opt_prop(&view, "craftStationId")? {
        Some(v) => {
            let c = js_unknown_to_canonical(v, 0)?;
            if matches!(c, CanonicalValue::Undefined) {
                CanonicalValue::Null
            } else {
                c
            }
        }
        None => CanonicalValue::Null,
    };
    let kit = KitView {
        kit_hashes,
        gear: get_opt_u32_prop(&view, "gear")?.unwrap_or(0),
        craft_level: get_f64_prop_or(&view, "craftLevel", 0.0)?,
        craft_station_id,
        closes_towns: get_bool_prop(&view, "closesTowns")?,
    };
    let recipes = parse_recipes_array(&view, "recipes")?;
    let party = match get_opt_obj_prop(&view, "party")? {
        Some(pobj) => Some(PartyView {
            party_id: get_opt_str_prop(&pobj, "partyId")?,
            role: get_opt_str_prop(&pobj, "role")?,
        }),
        None => None,
    };
    let relation_targets = match get_opt_prop(&view, "relationTargets")? {
        Some(v) if v.get_type()? == ValueType::Object && v.is_array()? => {
            let arr = v.coerce_to_object()?;
            let len = arr.get_array_length()?;
            let opt_at = |idx: u32| -> Result<Option<f64>> {
                if idx >= len {
                    return Ok(None);
                }
                let elem: JsUnknown = arr.get_element(idx)?;
                match elem.get_type()? {
                    ValueType::Number => Ok(Some(elem.coerce_to_number()?.get_double()?)),
                    _ => Ok(None),
                }
            };
            Some([opt_at(0)?, opt_at(1)?])
        }
        _ => None,
    };
    let relations = match get_opt_obj_prop(&view, "stats")? {
        Some(sobj) => match get_opt_prop(&sobj, "relations")? {
            Some(r) => parse_relations_array(r)?,
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    let spot_id = match get_opt_prop(&view, "spotId")? {
        Some(v) => Some(js_unknown_to_canonical(v, 0)?),
        None => None,
    };
    let supply = match get_opt_prop(&view, "supply")? {
        Some(v) => supply_rows_from_js(v)?,
        None => supply_rows_from_js(env.get_undefined()?.into_unknown())?,
    };
    let stores = match get_opt_prop(&view, "stores")? {
        Some(v) if v.get_type()? == ValueType::Object && v.is_array()? => {
            match js_unknown_to_canonical(v, 0)? {
                CanonicalValue::Array(items) => items,
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    };
    let state_view = StateView {
        kit,
        recipes,
        party,
        clan_id: get_f64_prop_or(&view, "clanId", 0.0)?,
        relation_targets,
        relations,
        activity: get_opt_str_prop(&view, "activity")?,
        spot_id,
        dead: get_i32_prop_or(&view, "dead", 0)?,
        risk_deaths: get_f64_prop_or(&view, "riskDeaths", 0.0)?,
        recovery: get_f64_prop_or(&view, "recovery", 0.0)?,
        karma: get_i32_prop_or(&view, "karma", 0)?,
        round: RoundView {
            grade: grade_str_static(
                get_opt_str_prop(&view, "grade")?
                    .as_deref()
                    .unwrap_or("none"),
            ),
            outleveled: get_i32_prop_or(&view, "outleveled", 0)?,
            kills: get_f64_prop_or(&view, "kills", 0.0)?,
            stall: get_f64_prop_or(&view, "stall", 0.0)?,
            supply,
            bag_need: get_i32_prop_or(&view, "bagNeed", 0)?,
        },
        outgrown: get_i32_prop_or(&view, "outgrown", 0)?,
        stores,
    };
    let mem_rels = if memory_relations.get_type()? == ValueType::Object && memory_relations.is_array()?
    {
        Some(parse_relations_array(memory_relations)?)
    } else {
        None
    };
    semantic_facts_to_js(&env, &core::facts_of(&state_view, mem_rels.as_deref()))
}

#[napi]
pub fn bot_eco_decision_semantic_facts(
    env: Env,
    state: JsObject,
    extras: JsObject,
    memory_relations: JsUnknown,
) -> Result<JsObject> {
    let owned = OwnedStateViewInput::from_state_and_extras(&state, &extras)?;
    let mem = if memory_relations.get_type()? == ValueType::Object && memory_relations.is_array()?
    {
        Some(parse_relations_array(memory_relations)?)
    } else {
        None
    };
    let facts = core::semantic_facts(&owned.borrow(), mem.as_deref());
    semantic_facts_to_js(&env, &facts)
}

#[napi]
pub fn bot_eco_decision_snapshot(
    env: Env,
    state: JsObject,
    context: JsObject,
    extras: JsObject,
    facts_obj: JsObject,
) -> Result<JsObject> {
    let facts = semantic_facts_from_js(&facts_obj)?;
    let stats = get_opt_obj_prop(&state, "stats")?;
    let ctx_earning = get_opt_obj_prop(&context, "earning")?;
    let stats_earning = match &stats {
        Some(s) => get_opt_obj_prop(s, "earning")?,
        None => None,
    };
    let earning = match ctx_earning.or(stats_earning) {
        Some(eobj) => {
            let facts_outleveled = match get_opt_obj_prop(&eobj, "facts")? {
                Some(f) if f.has_own_property("outleveled")? => get_opt_i32_prop(&f, "outleveled")?,
                _ => None,
            };
            let command = match get_opt_prop(&eobj, "command")? {
                Some(v) if v.get_type()? == ValueType::Boolean => {
                    v.coerce_to_bool()?.get_value()?
                }
                _ => false,
            };
            Some(SnapshotEarningInput {
                at: get_opt_f64_prop(&eobj, "at")?,
                command,
                facts_outleveled,
            })
        }
        None => None,
    };
    let prior = match &stats {
        Some(s) => get_opt_obj_prop(s, "wishSections")?,
        None => None,
    };
    let (prior_at, prior_outleveled) = match &prior {
        Some(p) => (
            get_opt_f64_prop(p, "at")?,
            if p.has_own_property("outleveled")? {
                get_opt_i32_prop(p, "outleveled")?
            } else {
                None
            },
        ),
        None => (None, None),
    };
    let potions = match get_opt_obj_prop(&extras, "potions")? {
        Some(p) => Some(PotionsStockInput {
            current: get_f64_prop_or(&p, "current", 0.0)?,
            line: get_f64_prop_or(&p, "line", 0.0)?,
            survival_price: get_f64_prop_or(&p, "survivalPrice", 0.0)?,
        }),
        None => None,
    };
    let weapon_bridge_price = match get_opt_obj_prop(&context, "weaponBridge")? {
        Some(b) => get_opt_f64_prop(&b, "price")?,
        None => None,
    };
    let earning_decided = match get_opt_prop(&context, "earningDecided")? {
        Some(v) => {
            if v.get_type()? == ValueType::Boolean && !v.coerce_to_bool()?.get_value()? {
                Some(false)
            } else {
                None
            }
        }
        None => None,
    };
    let supply_obj: JsObject = extras.get_named_property("supplyInput")?;
    let (
        kit_rates,
        shots_per_hour,
        potions_per_hour,
        shot_id,
        shot_inventory_amount,
        shot_beginner_amount,
        potion_id,
        potion_inventory_amount,
    ) = parse_supply_input_obj(&supply_obj)?;
    let outleveled_obj: JsObject = extras.get_named_property("outleveledInput")?;
    let fresh_outleveled = parse_outleveled_obj(&outleveled_obj)?;
    let bag_short = match get_opt_obj_prop(&context, "network")? {
        Some(n) => get_f64_prop_or_zero_lossy(&n, "bagShort")?,
        None => 0.0,
    };
    let understanding = match get_opt_obj_prop(&context, "persona")? {
        Some(p) => get_opt_f64_prop(&p, "understanding")?,
        None => None,
    };
    let (lifelong_kills, fights_won) = match &stats {
        Some(s) => (
            get_opt_f64_prop(s, "lifelongKills")?,
            get_opt_f64_prop(s, "fightsWon")?,
        ),
        None => (None, None),
    };
    let ctx = SnapshotContext {
        timestamp: get_f64_prop_or(&context, "timestamp", f64::NAN)?,
        buy_order_escrow: get_f64_prop_or_zero_lossy(&extras, "buyOrderEscrow")?,
        adena: get_f64_prop_or_zero_lossy(&extras, "adena")?,
        afford_input: AffordAtInput {
            potions,
            weapon_bridge_price,
            goal_budget: get_opt_f64_prop(&context, "goalBudget")?,
            planned_budget: get_opt_f64_prop(&context, "plannedBudget")?,
            stock_budget: get_opt_f64_prop(&context, "stockBudget")?,
        },
        bag_short,
        leaf_budget: get_f64_prop_or_zero_lossy(&context, "leafBudget")?,
        earning_decided,
        earning,
        prior_at,
        prior_outleveled,
        supply_input: SupplyInput {
            kit_rates: kit_rates.as_deref(),
            shots_per_hour,
            potions_per_hour,
            shot_id,
            shot_inventory_amount,
            shot_beginner_amount,
            potion_id,
            potion_inventory_amount,
        },
        fresh_outleveled,
        knowledge_enabled: get_bool_prop(&extras, "knowledgeEnabled")?,
        understanding,
        lifelong_kills,
        fights_won,
        income_half_life: get_f64_prop_or(&extras, "incomeHalfLife", 1.0)?,
    };
    let snap = core::snapshot(&ctx, facts).map_err(|msg| Error::new(Status::InvalidArg, msg))?;
    let mut out = env.create_object()?;
    out.set_named_property("at", snap.at)?;
    if let Some(afford) = snap.money.afford_at {
        let mut aobj = env.create_object()?;
        aobj.set_named_property("at", afford.at)?;
        aobj.set_named_property("kind", afford.kind.as_str())?;
        out.set_named_property("affordAt", aobj)?;
    }
    if let Some(bag_at) = snap.money.bag_at {
        out.set_named_property("bagAt", bag_at)?;
    }
    if let Some(funded_at) = snap.money.funded_at {
        out.set_named_property("fundedAt", funded_at)?;
    }
    write_semantic_facts_props(&env, &mut out, &snap.facts)?;
    out.set_named_property("incomeError", snap.income_error)?;
    Ok(out)
}

#[napi]
pub fn bot_eco_decision_decision_refusal(
    state: JsObject,
    decision_seq: JsUnknown,
    activity_leaf: JsUnknown,
    focus: JsUnknown,
) -> Result<&'static str> {
    let stats_obj = get_opt_obj_prop(&state, "stats")?;

    if decision_seq.get_type()? != ValueType::Number {
        return Ok("decision_seq");
    }
    let dseq = decision_seq.coerce_to_number()?.get_double()?;
    let stats_seq = match &stats_obj {
        Some(stats) => get_opt_f64_prop(stats, "decisionSeq")?,
        None => None,
    };
    if core::decision_refusal(stats_seq, Some(0.0), None, dseq, 0.0, None) == "decision_seq" {
        return Ok("decision_seq");
    }

    if activity_leaf.get_type()? != ValueType::Number {
        return Ok("activity_leaf");
    }
    let dleaf = activity_leaf.coerce_to_number()?.get_double()?;
    let stats_leaf = match &stats_obj {
        Some(stats) => get_opt_f64_prop(stats, "activityLeaf")?,
        None => None,
    };
    if core::decision_refusal(Some(0.0), stats_leaf, None, 0.0, dleaf, None) == "activity_leaf" {
        return Ok("activity_leaf");
    }

    let focus_opt = match focus.get_type()? {
        ValueType::Undefined => return Ok("wish_focus"),
        ValueType::Null => None,
        ValueType::String => Some(js_str(focus)?),
        _ => return Ok("wish_focus"),
    };
    let stats_focus = match &stats_obj {
        Some(stats) => match get_opt_prop(stats, "wishFocus")? {
            Some(v) if v.get_type()? == ValueType::Object && v.is_array()? => {
                let arr = v.coerce_to_object()?;
                if arr.get_array_length()? > 0 {
                    opt_js_str(arr.get_element(0)?)?
                } else {
                    None
                }
            }
            _ => None,
        },
        None => None,
    };

    Ok(core::decision_refusal(
        stats_seq,
        stats_leaf,
        stats_focus.as_deref(),
        dseq,
        dleaf,
        focus_opt.as_deref(),
    ))
}

#[napi]
pub fn bot_eco_decision_occupation_planned(state: JsUnknown, leaf: JsUnknown) -> Result<bool> {
    let occ = parse_occupation_state(state)?;
    let leaf_desc = parse_leaf_descriptor(leaf)?;
    Ok(core::occupation_planned(&occ, leaf_desc.as_ref()))
}

#[napi]
pub fn bot_eco_decision_leaf_visit(state: JsUnknown, leaf: JsUnknown) -> Result<bool> {
    let occ = parse_occupation_state(state)?;
    let leaf_desc = parse_leaf_descriptor(leaf)?;
    Ok(core::leaf_visit(&occ, leaf_desc.as_ref()))
}

#[napi]
pub fn bot_eco_decision_leaf_trip(leaf: JsUnknown, town: JsUnknown, forced: bool) -> Result<bool> {
    let leaf_desc = parse_leaf_descriptor(leaf)?;
    let town_str = opt_js_str(town)?;
    Ok(core::leaf_trip(
        leaf_desc.as_ref(),
        town_str.as_deref(),
        forced,
    ))
}
