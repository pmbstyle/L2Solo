//! Durable identifiers for battlefield objects. The runtime allocates fresh
//! object IDs on boot. Only catalog IDs, slot IDs and clan IDs survive.
use super::castle::SiegeWindow;
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Battle {
    pub doors: BTreeMap<u32, i64>,
    pub open_gates: BTreeMap<u32, bool>,
    pub towers: BTreeMap<u32, f32>,
    pub seals: BTreeMap<u32, i64>,
    pub flags: BTreeMap<i64, Flag>,
    /// Wall-clock deadline. 0 means the post stays vacant.
    pub dead_guards: BTreeMap<i64, i64>,
    pub wounded_guards: BTreeMap<i64, f32>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Flag {
    pub position: Position,
    pub hp: f32,
    #[serde(default)]
    pub max_hp: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallen_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Position {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

impl WorldStore {
    /// A checkpoint cannot overwrite a new battle, a capture or a newer
    /// commander's plan. SQLite replaces only the nested field document.
    pub(crate) fn save_siege_field(&mut self, w: SiegeWindow, field: &Battle) -> io::Result<()> {
        let json = serde_json::to_string(field).map_err(io::Error::other)?;
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE castle_sieges SET state=json_set(state,'$.siegeWindow.field',json(?))
            WHERE castleId=? AND json_extract(state,'$.siegeWindow.startsAt')=?
            AND json_extract(state,'$.siegeWindow.endsAt')=?
            AND coalesce(json_extract(state,'$.ownerClanId'),0)=?",
            )
            .map_err(sql_err)?
            .execute(params![json, w.castle, w.starts_at, w.ends_at, w.owner])
            .map_err(sql_err)?;
        if changed != 1 {
            return Err(stale());
        }
        Ok(())
    }
}
