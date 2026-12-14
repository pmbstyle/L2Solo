//! Thin Node-API adapters for `l2_bot_ops_core::merchant_stores` and
//! `l2_bot_ops_core::shop_places`.

use std::collections::HashMap;

use l2_bot_ops_core::{
    merchant_stores::{
        build_all_stores, default_trader_grades, ReserveGrade, DEFAULT_COST_RATE,
        DEFAULT_SPOILER_CLASSES, DEFAULT_SUPPLIER_CLASSES, STATIC_STORES,
    },
    shop_places::{
        candidates_for_town, fill_center, has_plaza, is_on_square, is_on_square_by_index,
        is_stall_area, is_stall_area_by_index, stall_bounds, PlazaBox, PlazaHole, PlazaPoint,
        PlazaPointF64, ShopPlacesRegistry, PLAZAS, SPACING,
    },
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[napi(object)]
pub struct JsMerchantBuildInput {
    pub cost_rate: Option<f64>,
    pub supplier_classes: Option<Vec<i32>>,
    pub spoiler_classes: Option<Vec<i32>>,
    pub trader_grades: Option<HashMap<String, Vec<String>>>,
}

#[napi(object)]
pub struct JsMerchantStoreItem {
    pub self_id: i32,
    pub count: i32,
    pub price_rate: Option<f64>,
    pub npc_rate: Option<f64>,
    pub reserve: Option<bool>,
    pub consignment: Option<bool>,
    pub buyer_classes: Option<Vec<i32>>,
    pub buyer_role: Option<String>,
    pub hourly_stock: Option<i32>,
    pub board_markup: Option<f64>,
}

#[napi(object)]
pub struct JsMerchantStore {
    pub title: String,
    pub town: String,
    pub store_type: i32,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub items: Vec<JsMerchantStoreItem>,
}

#[napi(object)]
pub struct JsMerchantStoreEntry {
    pub name: String,
    pub store: JsMerchantStore,
}

#[napi]
pub fn bot_merchant_store_names() -> Vec<String> {
    STATIC_STORES.iter().map(|s| s.name.to_string()).collect()
}

#[napi]
pub fn bot_merchant_build_stores(
    input: Option<JsMerchantBuildInput>,
) -> Result<Vec<JsMerchantStoreEntry>> {
    let inp = input.unwrap_or(JsMerchantBuildInput {
        cost_rate: None,
        supplier_classes: None,
        spoiler_classes: None,
        trader_grades: None,
    });
    let cost_rate = match inp.cost_rate {
        Some(rate) => {
            if !rate.is_finite() {
                return Err(Error::new(Status::InvalidArg, "costRate must be finite"));
            }
            rate
        }
        None => DEFAULT_COST_RATE,
    };
    let supplier_classes = inp
        .supplier_classes
        .unwrap_or_else(|| DEFAULT_SUPPLIER_CLASSES.to_vec());
    let spoiler_classes = inp
        .spoiler_classes
        .unwrap_or_else(|| DEFAULT_SPOILER_CLASSES.to_vec());
    let trader_grades = inp.trader_grades;

    let built = build_all_stores(
        cost_rate,
        &supplier_classes,
        &spoiler_classes,
        |town| match &trader_grades {
            Some(map) => match map.get(town) {
                Some(list) => list
                    .iter()
                    .filter_map(|g| ReserveGrade::from_str_grade(g))
                    .collect(),
                None => default_trader_grades(town).to_vec(),
            },
            None => default_trader_grades(town).to_vec(),
        },
    );

    Ok(built
        .into_iter()
        .map(|st| JsMerchantStoreEntry {
            name: st.name.to_string(),
            store: JsMerchantStore {
                title: st.title.to_string(),
                town: st.town.to_string(),
                store_type: st.store_type,
                loc_x: st.loc_x,
                loc_y: st.loc_y,
                loc_z: st.loc_z,
                items: st
                    .items
                    .into_iter()
                    .map(|it| JsMerchantStoreItem {
                        self_id: it.self_id,
                        count: it.count,
                        price_rate: it.price_rate,
                        npc_rate: it.npc_rate,
                        reserve: it.reserve,
                        consignment: it.consignment,
                        buyer_classes: it.buyer_classes,
                        buyer_role: it.buyer_role.map(str::to_string),
                        hourly_stock: it.hourly_stock,
                        board_markup: it.board_markup,
                    })
                    .collect(),
            },
        })
        .collect())
}

#[napi(object)]
pub struct JsPlazaHole {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub clearance: i32,
}

impl From<&PlazaHole> for JsPlazaHole {
    fn from(h: &PlazaHole) -> Self {
        Self {
            min_x: h.min_x,
            max_x: h.max_x,
            min_y: h.min_y,
            max_y: h.max_y,
            clearance: h.clearance,
        }
    }
}

#[napi(object)]
pub struct JsPlazaBox {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
}

impl From<PlazaBox> for JsPlazaBox {
    fn from(b: PlazaBox) -> Self {
        Self {
            min_x: b.min_x,
            max_x: b.max_x,
            min_y: b.min_y,
            max_y: b.max_y,
        }
    }
}

#[napi(object)]
pub struct JsPlazaPoint {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: Option<i32>,
}

impl From<PlazaPoint> for JsPlazaPoint {
    fn from(p: PlazaPoint) -> Self {
        Self {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
            loc_z: p.loc_z,
        }
    }
}

#[napi(object)]
pub struct JsPlazaPointF64 {
    pub loc_x: f64,
    pub loc_y: f64,
}

impl From<PlazaPointF64> for JsPlazaPointF64 {
    fn from(p: PlazaPointF64) -> Self {
        Self {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
        }
    }
}

#[napi(object)]
pub struct JsLoc3 {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

#[napi(object)]
pub struct JsPlazaInfo {
    pub name: String,
    pub boundary: Vec<Vec<i32>>,
    pub boundary_heights: Option<Vec<i32>>,
    pub margin: i32,
    pub distribution: Option<String>,
    pub holes: Option<Vec<JsPlazaHole>>,
    pub square: Option<JsPlazaBox>,
    pub center: Option<JsPlazaPoint>,
    pub travel_center: Option<JsPlazaPoint>,
    pub loc_z: i32,
    pub bot_shops: Option<bool>,
}

#[napi]
pub fn bot_shop_places_spacing() -> i32 {
    SPACING
}

#[napi]
pub fn bot_shop_places_plazas() -> Vec<JsPlazaInfo> {
    PLAZAS
        .iter()
        .map(|p| JsPlazaInfo {
            name: p.name.to_string(),
            boundary: p.boundary.iter().map(|pt| vec![pt[0], pt[1]]).collect(),
            boundary_heights: p.boundary_heights.map(|h| h.to_vec()),
            margin: p.margin,
            distribution: p.distribution.map(str::to_string),
            holes: if p.holes.is_empty() {
                None
            } else {
                Some(p.holes.iter().map(JsPlazaHole::from).collect())
            },
            square: p.square.map(JsPlazaBox::from),
            center: p.center.map(JsPlazaPoint::from),
            travel_center: p.travel_center.map(JsPlazaPoint::from),
            loc_z: p.loc_z,
            bot_shops: p.bot_shops,
        })
        .collect()
}

#[napi]
pub fn bot_shop_places_has_plaza(town: String) -> bool {
    has_plaza(&town)
}

#[napi]
pub fn bot_shop_places_is_on_square(town: String, loc_x: f64, loc_y: f64) -> bool {
    is_on_square(&town, loc_x, loc_y)
}

#[napi]
pub fn bot_shop_places_is_on_square_by_index(index: u32, loc_x: f64, loc_y: f64) -> bool {
    is_on_square_by_index(index as usize, loc_x, loc_y)
}

#[napi]
pub fn bot_shop_places_is_stall_area(town: String, loc_x: f64, loc_y: f64) -> bool {
    is_stall_area(&town, loc_x, loc_y)
}

#[napi]
pub fn bot_shop_places_is_stall_area_by_index(index: u32, loc_x: f64, loc_y: f64) -> bool {
    is_stall_area_by_index(index as usize, loc_x, loc_y)
}

#[napi]
pub fn bot_shop_places_stall_bounds(town: String) -> Option<JsPlazaBox> {
    stall_bounds(&town).map(JsPlazaBox::from)
}

#[napi]
pub fn bot_shop_places_fill_center(town: String) -> Option<JsPlazaPointF64> {
    fill_center(&town).map(JsPlazaPointF64::from)
}

#[napi]
pub fn bot_shop_places_candidates(town: String) -> Int32Array {
    Int32Array::new(candidates_for_town(&town))
}

#[napi]
#[derive(Default)]
pub struct BotShopPlacesRegistry {
    inner: ShopPlacesRegistry,
}

#[napi]
pub fn bot_shop_places_create() -> BotShopPlacesRegistry {
    BotShopPlacesRegistry {
        inner: ShopPlacesRegistry::new(),
    }
}

#[napi]
impl BotShopPlacesRegistry {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: ShopPlacesRegistry::new(),
        }
    }

    #[napi]
    pub fn is_town_built(&self, town: String) -> bool {
        self.inner.is_town_built(&town)
    }

    #[napi]
    pub fn init_town(&mut self, town: String, candidates_xyz: Int32Array) -> Result<()> {
        self.inner
            .init_town(&town, candidates_xyz.as_ref())
            .map_err(|msg| Error::new(Status::InvalidArg, msg))
    }

    #[napi]
    pub fn occupy(&mut self, owner: String, town: String, loc_x: f64, loc_y: f64) {
        self.inner.occupy(&owner, &town, loc_x, loc_y);
    }

    #[napi]
    pub fn release(&mut self, owner: String) {
        self.inner.release(&owner);
    }

    #[napi]
    pub fn release_states(&mut self) {
        self.inner.release_states();
    }

    #[napi]
    pub fn sync_state(&mut self, owner: String, town: Option<String>, loc_x: f64, loc_y: f64) {
        self.inner
            .sync_state(&owner, town.as_deref(), loc_x, loc_y);
    }

    #[napi]
    pub fn take(&mut self, town: String, owner: String) -> Option<JsLoc3> {
        self.inner.take(&town, &owner).map(|loc| JsLoc3 {
            loc_x: loc.loc_x,
            loc_y: loc.loc_y,
            loc_z: loc.loc_z,
        })
    }

    #[napi]
    pub fn places(&self, town: String) -> Vec<JsLoc3> {
        self.inner
            .places(&town)
            .into_iter()
            .map(|loc| JsLoc3 {
                loc_x: loc.loc_x,
                loc_y: loc.loc_y,
                loc_z: loc.loc_z,
            })
            .collect()
    }

    #[napi]
    pub fn free_count(&self, town: String) -> u32 {
        self.inner.free_count(&town).min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}
