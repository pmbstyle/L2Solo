//! Borrow the fields read by the map. Equality deliberately excludes the
//! publication clock and inspector-only changes such as target HP or chat.
use super::{BotRow, Leader, Value};
use serde::Serialize;

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(in crate::observer) struct MapBot<'a> {
    id: i64,
    kind: &'static str,
    name: &'a str,
    phase: &'a str,
    pub(super) mode: &'a str,
    pub(super) intent: &'a str,
    pub(super) role: &'a str,
    level: i32,
    class_id: u32,
    class_name: &'a str,
    race_id: i32,
    exp: i64,
    adena: i64,
    equipment_value: i64,
    loc: Location,
    area: Option<&'static Value>,
    pub(super) region: &'a str,
    pub(super) party: Option<Party<'a>>,
    static_service: bool,
    is_pk: bool,
    blockers: &'static [&'static str],
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Location {
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Party<'a> {
    id: &'a str,
    role: &'a str,
    leader_id: Option<i64>,
    leader: Option<Head<'a>>,
    is_leader: bool,
    stance: Option<&'static str>,
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Head<'a> {
    id: i64,
    name: &'a str,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none", flatten)]
    bot: Option<BotInfo<'a>>,
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct BotInfo<'a> {
    level: i32,
    class_id: u32,
    class_name: &'a str,
    role: &'a str,
    phase: &'a str,
}

impl BotRow {
    fn map_party<'a>(&'a self, rows: &'a [Self]) -> Option<Party<'a>> {
        let id = self.party_id.as_deref()?;
        let leader = match self.leader.as_ref() {
            Some(Leader::Bot(slot)) => rows
                .get(*slot)
                .filter(|b| b.party_id.as_deref() == Some(id))
                .map(|b| Head {
                    id: b.id,
                    name: &b.name,
                    kind: "bot",
                    bot: Some(BotInfo {
                        level: b.level,
                        class_id: b.class_id,
                        class_name: &b.class_name,
                        role: &b.role,
                        phase: &b.phase,
                    }),
                }),
            Some(Leader::Player(p)) => Some(Head {
                id: p.0,
                name: &p.1,
                kind: "player",
                bot: None,
            }),
            None => None,
        };
        let leader_id = leader.as_ref().map(|head| head.id);
        Some(Party {
            id,
            role: &self.role,
            leader_id,
            leader,
            is_leader: leader_id == Some(self.id),
            stance: self.active.as_ref().and_then(|a| a.stance),
        })
    }

    pub(in crate::observer) fn map<'a>(&'a self, rows: &'a [Self]) -> MapBot<'a> {
        let active = self.active.as_deref();
        MapBot {
            id: self.id,
            kind: "bot",
            name: &self.name,
            phase: &self.phase,
            mode: active.map_or(&self.activity, |a| &a.mode),
            intent: active.map_or(
                if self.phase == "warm" {
                    "background_active"
                } else {
                    "background_resolve"
                },
                |a| &a.intent,
            ),
            role: if self.merchant_title.is_some() {
                "merchant"
            } else {
                &self.role
            },
            level: self.level,
            class_id: self.class_id,
            class_name: &self.class_name,
            race_id: self.race,
            exp: self.exp,
            adena: self.adena,
            equipment_value: self.equipment_value,
            loc: Location {
                loc_x: self.loc_x,
                loc_y: self.loc_y,
                loc_z: self.loc_z,
            },
            area: self.area,
            region: self.area_name().unwrap_or(&self.current_region),
            party: self.map_party(rows),
            static_service: self.static_service,
            is_pk: self.karma > 0,
            blockers: if self.dead { &["dead"] } else { &[] },
        }
    }
}
