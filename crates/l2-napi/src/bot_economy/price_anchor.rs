//! Thin, stateless, `worker_threads`-safe Node-API bindings for
//! `l2_bot_economy_core::price_anchor` (`bot_eco_price_anchor_*`).

use l2_bot_economy_core::price_anchor::{
    aggregate_hunt_band, compute_all_kit_prices, compute_anchor, compute_gross_crystal_value,
    compute_shot_anchor_from_band, ArmorSetInput, ClassLineSpec, Grade, HuntBand, HuntLevelSamples,
    HuntRoleSample, KitItemInput, KitPrices,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[napi(object)]
#[derive(Clone, Copy)]
pub struct JsHuntBand {
    pub hours: f64,
    pub income: f64,
    pub shot_cost: f64,
}

impl From<HuntBand> for JsHuntBand {
    #[inline]
    fn from(b: HuntBand) -> Self {
        Self {
            hours: b.hours,
            income: b.income,
            shot_cost: b.shot_cost,
        }
    }
}

impl From<JsHuntBand> for HuntBand {
    #[inline]
    fn from(b: JsHuntBand) -> Self {
        Self {
            hours: b.hours,
            income: b.income,
            shot_cost: b.shot_cost,
        }
    }
}

#[napi(object)]
pub struct JsHuntRoleSample {
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub shots: f64,
    pub shot_datapack_price: f64,
}

#[napi(object)]
pub struct JsHuntLevelSamples {
    pub level: u32,
    pub samples: Vec<JsHuntRoleSample>,
}

#[napi(object)]
pub struct JsKitItemInput {
    pub self_id: f64,
    pub name: String,
    pub kind: String,
    pub slot: u32,
    pub rank: String,
    pub price: f64,
    pub p_atk: Option<f64>,
    pub m_atk: Option<f64>,
    pub p_def: Option<f64>,
    pub m_def: Option<f64>,
    pub atk_spd: Option<f64>,
    pub crit: Option<f64>,
    pub shield_rate: Option<f64>,
    pub has_source: bool,
}

#[napi(object)]
pub struct JsArmorSetInput {
    pub chest: f64,
    pub legs: f64,
    pub head: f64,
    pub gloves: f64,
    pub feet: f64,
    pub shield: f64,
    pub p_def_mul: Option<f64>,
    pub p_def_add: Option<f64>,
    pub shield_p_def_mul: Option<f64>,
    pub shield_p_def_add: Option<f64>,
}

#[napi(object)]
pub struct JsClassLineSpec {
    pub is_caster: bool,
    pub uses_shield: bool,
    pub armor_kind: String,
    pub weapon_kinds: Vec<String>,
    pub two_handed_weapon_kinds: Vec<String>,
    pub starter_weapon_kinds: Vec<String>,
}

#[napi(object)]
#[derive(Clone, Copy)]
pub struct JsKitPrices {
    pub c: f64,
    pub b: f64,
    pub a: f64,
    pub s: f64,
}

impl From<KitPrices> for JsKitPrices {
    #[inline]
    fn from(k: KitPrices) -> Self {
        Self {
            c: k.c,
            b: k.b,
            a: k.a,
            s: k.s,
        }
    }
}

#[inline]
fn f64_to_i64_or_zero(v: f64) -> i64 {
    if v.is_finite() && v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0 {
        v as i64
    } else {
        0
    }
}

fn map_level_samples(level_samples: Vec<JsHuntLevelSamples>) -> Vec<HuntLevelSamples> {
    level_samples
        .into_iter()
        .map(|entry| HuntLevelSamples {
            level: entry.level as usize,
            samples: entry
                .samples
                .into_iter()
                .map(|s| HuntRoleSample {
                    exp: s.exp,
                    adena: s.adena,
                    loot: s.loot,
                    shots: s.shots,
                    shot_datapack_price: s.shot_datapack_price,
                })
                .collect(),
        })
        .collect()
}

#[napi]
pub fn bot_eco_price_anchor_aggregate_hunt_band(
    grade: String,
    experience: Vec<f64>,
    level_samples: Vec<JsHuntLevelSamples>,
) -> Result<JsHuntBand> {
    let parsed = Grade::from_rank_str(&grade)
        .ok_or_else(|| Error::from_reason(format!("Invalid hunt grade: {grade}")))?;
    let samples = map_level_samples(level_samples);
    Ok(JsHuntBand::from(aggregate_hunt_band(
        parsed,
        &experience,
        &samples,
    )))
}

#[napi]
pub fn bot_eco_price_anchor_compute_all_kit_prices(
    items: Vec<JsKitItemInput>,
    armor_sets: Vec<JsArmorSetInput>,
    class_lines: Vec<JsClassLineSpec>,
) -> JsKitPrices {
    let core_items: Vec<KitItemInput> = items
        .into_iter()
        .map(|it| KitItemInput {
            self_id: f64_to_i64_or_zero(it.self_id),
            name: it.name,
            kind: it.kind,
            slot: it.slot,
            rank: it.rank,
            price: it.price,
            p_atk: it.p_atk,
            m_atk: it.m_atk,
            p_def: it.p_def,
            m_def: it.m_def,
            atk_spd: it.atk_spd,
            crit: it.crit,
            shield_rate: it.shield_rate,
            has_source: it.has_source,
        })
        .collect();
    let core_sets: Vec<ArmorSetInput> = armor_sets
        .into_iter()
        .map(|s| ArmorSetInput {
            chest: f64_to_i64_or_zero(s.chest),
            legs: f64_to_i64_or_zero(s.legs),
            head: f64_to_i64_or_zero(s.head),
            gloves: f64_to_i64_or_zero(s.gloves),
            feet: f64_to_i64_or_zero(s.feet),
            shield: f64_to_i64_or_zero(s.shield),
            p_def_mul: s.p_def_mul,
            p_def_add: s.p_def_add,
            shield_p_def_mul: s.shield_p_def_mul,
            shield_p_def_add: s.shield_p_def_add,
        })
        .collect();
    let core_lines: Vec<ClassLineSpec> = class_lines
        .into_iter()
        .map(|c| ClassLineSpec {
            is_caster: c.is_caster,
            uses_shield: c.uses_shield,
            armor_kind: c.armor_kind,
            weapon_kinds: c.weapon_kinds,
            two_handed_weapon_kinds: c.two_handed_weapon_kinds,
            starter_weapon_kinds: c.starter_weapon_kinds,
        })
        .collect();
    JsKitPrices::from(compute_all_kit_prices(&core_items, &core_sets, &core_lines))
}

#[napi]
pub fn bot_eco_price_anchor_gross_crystal_value(
    kind: String,
    rank: String,
    cristals: Option<f64>,
    crystal_datapack_price: Option<f64>,
) -> f64 {
    compute_gross_crystal_value(&kind, &rank, cristals, crystal_datapack_price)
}

#[napi]
pub fn bot_eco_price_anchor_compute_anchor(
    datapack_price: Option<f64>,
    grade: String,
    paid_by_hunt: JsHuntBand,
    kit_price: f64,
    gross_crystal_value: f64,
) -> f64 {
    compute_anchor(
        datapack_price,
        &grade,
        HuntBand::from(paid_by_hunt),
        kit_price,
        gross_crystal_value,
    )
}

#[napi]
pub fn bot_eco_price_anchor_compute_shot_anchor(
    self_id: f64,
    datapack_price: Option<f64>,
    hunt: JsHuntBand,
) -> f64 {
    compute_shot_anchor_from_band(
        f64_to_i64_or_zero(self_id),
        datapack_price,
        HuntBand::from(hunt),
    )
}
