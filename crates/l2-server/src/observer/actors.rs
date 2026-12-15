//! Database-backed actor detail and collection views.

use serde_json::{json, Value};

use super::kb::normalize_grade;
use super::views::{is_bot_username, live_has_actor};
use super::{ObserverLive, ObserverShared};
use crate::persistence::{CharacterRecord, ItemRecord};

const EQUIPMENT_SLOTS: [(i32, &str); 15] = [
    (1, "earring"),
    (2, "earring"),
    (3, "necklace"),
    (4, "ring"),
    (5, "ring"),
    (6, "head"),
    (7, "weapon"),
    (8, "shield"),
    (9, "gloves"),
    (10, "chest"),
    (11, "legs"),
    (12, "feet"),
    (13, "cloak"),
    (14, "two-handed weapon"),
    (15, "full armor"),
];

fn equipment_slot(slot: i32) -> String {
    if slot <= 0 {
        return "other".to_string();
    }
    EQUIPMENT_SLOTS
        .iter()
        .find(|(id, _)| *id == slot)
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| format!("slot {slot}"))
}

fn safe_percent(value: f64, max: f64) -> f64 {
    let ratio = value / max.max(1.0);
    (ratio * 100.0).round().clamp(0.0, 100.0)
}

fn item_stats(template: &l2_world_data::ItemTemplate) -> Value {
    json!({
        "pAtk": template.p_atk,
        "pAtkRnd": template.p_atk_rnd,
        "mAtk": template.m_atk,
        "atkSpd": template.atk_spd,
        "pDef": template.p_def,
        "mDef": template.m_def,
        "evasion": template.evasion,
        "critical": template.crit,
        "accuracy": template.accur,
        "shieldRate": template.shield_rate,
        "bonusMp": template.max_mp,
        "consumedMp": 0.0
    })
}

impl ObserverShared {
    fn compact_item(&self, self_id: u32, name: &str, enchant: i64, slot: i32) -> Value {
        let meta = self.world_data.static_world.get_item_meta(self_id);
        let template = self.world_data.static_world.get_item(self_id);
        let name = if !name.is_empty() {
            name.to_string()
        } else {
            meta.map(|m| m.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Unknown item".to_string())
        };
        let kind = meta.map(|m| m.kind.clone()).unwrap_or_default();
        let rank = normalize_grade(meta.map(|m| m.rank.as_str()).unwrap_or(""));
        let price = template.map(|t| t.price.max(0.0)).unwrap_or(0.0);
        let icon = self.icons.icon_for(self_id, &name, &kind);
        json!({
            "selfId": self_id,
            "name": name,
            "slotId": if slot > 0 { json!(slot) } else { Value::Null },
            "slot": equipment_slot(slot),
            "rank": rank,
            "kind": kind,
            "enchant": enchant,
            "price": price,
            "iconUrl": icon.as_ref().map(|i| json!(i.url)).unwrap_or(Value::Null),
            "iconSource": icon.as_ref().map(|i| json!(i.source)).unwrap_or(Value::Null),
            "iconMatch": icon.as_ref().map(|i| json!(i.match_kind)).unwrap_or(Value::Null),
            "stats": template.map(item_stats).unwrap_or(Value::Null)
        })
    }

    fn empty_weapon(&self) -> Value {
        json!({
            "selfId": null,
            "name": "",
            "slotId": null,
            "slot": "weapon",
            "rank": "no-grade",
            "kind": "",
            "enchant": 0,
            "price": 0,
            "iconUrl": null,
            "iconSource": null,
            "iconMatch": null,
            "stats": null
        })
    }

    fn equipment_json(&self, items: &[ItemRecord]) -> Value {
        let equipped: Vec<&ItemRecord> = items.iter().filter(|item| item.equipped).collect();
        let equipped_json: Vec<Value> = equipped
            .iter()
            .map(|item| self.compact_item(item.self_id, &item.name, i64::from(item.enchant), item.slot))
            .collect();
        let weapon = equipped
            .iter()
            .find(|item| {
                self.world_data
                    .static_world
                    .get_item_meta(item.self_id)
                    .map(|meta| meta.kind.starts_with("Weapon."))
                    .unwrap_or(false)
            })
            .map(|item| self.compact_item(item.self_id, &item.name, i64::from(item.enchant), item.slot))
            .unwrap_or_else(|| self.empty_weapon());
        let mut p_atk = 0.0;
        let mut m_atk = 0.0;
        let mut p_def = 0.0;
        let mut m_def = 0.0;
        let mut load = 0.0;
        for item in &equipped {
            if let Some(template) = self.world_data.static_world.get_item(item.self_id) {
                p_atk += template.p_atk;
                m_atk += template.m_atk;
                p_def += template.p_def;
                m_def += template.m_def;
                load += template.mass;
            }
        }
        json!({
            "weapon": weapon,
            "equipped": equipped_json,
            "totals": {
                "pAtk": p_atk,
                "mAtk": m_atk,
                "pDef": p_def,
                "mDef": m_def,
                "load": load
            }
        })
    }

    fn equipment_value(&self, items: &[ItemRecord]) -> f64 {
        items
            .iter()
            .filter(|item| item.equipped)
            .filter_map(|item| self.world_data.static_world.get_item(item.self_id))
            .map(|template| template.price.max(0.0))
            .sum::<f64>()
            .round()
    }

    fn adena_of(items: &[ItemRecord]) -> f64 {
        items
            .iter()
            .filter(|item| item.self_id == 57 && item.amount > 0)
            .map(|item| item.amount as f64)
            .sum()
    }

    fn persisted_actor_detail(
        &self,
        record: &CharacterRecord,
        kind: &str,
        online: bool,
        clan: Value,
        now: u64,
    ) -> Value {
        let class_id = record.class_id;
        let class_name = self.class_name(class_id);
        let (race_id, race_name) = self.race_info(record.race, class_id);
        let vitals = json!({
            "hp": record.hp,
            "maxHp": record.max_hp,
            "hpPct": safe_percent(record.hp, record.max_hp),
            "mp": record.mp,
            "maxMp": record.max_mp,
            "mpPct": safe_percent(record.mp, record.max_mp),
            "cp": record.cp,
            "maxCp": record.max_cp
        });
        json!({
            "id": record.id,
            "kind": kind,
            "name": if record.name.is_empty() { format!("Player {}", record.id) } else { record.name.clone() },
            "title": record.title,
            "level": record.level,
            "classId": class_id,
            "className": class_name,
            "raceId": race_id,
            "raceName": race_name,
            "exp": record.exp,
            "sp": record.sp,
            "pvp": record.pvp,
            "pk": record.pk,
            "karma": record.karma,
            "adena": Self::adena_of(&record.items),
            "equipmentValue": self.equipment_value(&record.items),
            "loc": {
                "locX": record.loc_x,
                "locY": record.loc_y,
                "locZ": record.loc_z
            },
            "area": null,
            "region": null,
            "online": online,
            "isPk": record.karma > 0,
            "clan": clan,
            "phase": "player",
            "mode": if online { "online" } else { "offline" },
            "intent": if online { "online" } else { "offline" },
            "role": "player",
            "blockers": if online { json!([]) } else { json!(["offline"]) },
            "vitals": vitals,
            "equipment": self.equipment_json(&record.items),
            "updatedAt": if online { now } else { 0 }
        })
    }

    fn clan_of(&self, record: &CharacterRecord, store: &crate::persistence::WorldStore) -> Value {
        if record.clan_id <= 0 {
            return Value::Null;
        }
        let name = store
            .fetch_clans()
            .into_iter()
            .find(|clan| clan.id == record.clan_id)
            .map(|clan| Value::String(clan.name));
        json!({"id": record.clan_id, "name": name.unwrap_or(Value::Null)})
    }

    pub(crate) fn actor_detail_json(
        &self,
        live: &ObserverLive,
        kind: &str,
        id: i64,
        now: u64,
    ) -> Result<Option<Value>, String> {
        if id <= 0 {
            return Ok(None);
        }
        if kind == "bot" {
            if let Some(actor) = live
                .bots
                .iter()
                .find(|actor| actor.get("id").and_then(Value::as_i64) == Some(id))
            {
                return Ok(Some(actor.clone()));
            }
        }
        let (record, clan) = {
            let store = self
                .store
                .lock()
                .map_err(|_| "world store lock poisoned".to_string())?;
            let Some(record) = store.character_by_id(id) else {
                return Ok(None);
            };
            if kind != "bot" && is_bot_username(&record.username) {
                return Ok(None);
            }
            let clan = self.clan_of(&record, &store);
            (record, clan)
        };
        let online = live_has_actor(live, kind, id);
        Ok(Some(
            self.persisted_actor_detail(&record, kind, online, clan, now),
        ))
    }

    fn inventory_row(&self, item: &ItemRecord) -> Value {
        let meta = self.world_data.static_world.get_item_meta(item.self_id);
        let name = if !item.name.is_empty() {
            item.name.clone()
        } else {
            meta.map(|m| m.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Unknown item".to_string())
        };
        let kind = meta.map(|m| m.kind.clone()).unwrap_or_default();
        let grade = normalize_grade(meta.map(|m| m.rank.as_str()).unwrap_or(""));
        let icon = self.icons.icon_for(item.self_id, &name, &kind);
        json!({
            "selfId": item.self_id,
            "name": name,
            "iconUrl": icon.as_ref().map(|i| json!(i.url)).unwrap_or(Value::Null),
            "grade": grade,
            "id": item.id,
            "amount": item.amount,
            "enchant": item.enchant,
            "equipped": item.equipped,
            "slot": if item.slot > 0 { json!(item.slot) } else { Value::Null }
        })
    }

    fn warehouse_row(&self, item: &ItemRecord) -> Value {
        let meta = self.world_data.static_world.get_item_meta(item.self_id);
        let name = if !item.name.is_empty() {
            item.name.clone()
        } else {
            meta.map(|m| m.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Unknown item".to_string())
        };
        let kind = meta.map(|m| m.kind.clone()).unwrap_or_default();
        let grade = normalize_grade(meta.map(|m| m.rank.as_str()).unwrap_or(""));
        let icon = self.icons.icon_for(item.self_id, &name, &kind);
        json!({
            "selfId": item.self_id,
            "name": name,
            "iconUrl": icon.as_ref().map(|i| json!(i.url)).unwrap_or(Value::Null),
            "grade": grade,
            "id": item.id,
            "amount": item.amount,
            "enchant": item.enchant,
            "equipped": false,
            "slot": null
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn actor_collection_json(
        &self,
        live: &ObserverLive,
        kind: &str,
        id: i64,
        section: &str,
        offset: usize,
        limit: usize,
        now: u64,
    ) -> Result<Option<Value>, String> {
        if id <= 0 || limit == 0 {
            return Ok(None);
        }
        let store = self
            .store
            .lock()
            .map_err(|_| "world store lock poisoned".to_string())?;
        let Some(record) = store.character_by_id(id) else {
            return Ok(None);
        };
        if kind != "bot" && is_bot_username(&record.username) {
            return Ok(None);
        }
        let online = live_has_actor(live, kind, id);
        let source = if online { "live_actor" } else { "persisted" };
        let paged = |mut rows: Vec<Value>| -> (Vec<Value>, usize) {
            let total = rows.len();
            if offset >= total {
                rows.clear();
            } else {
                rows = rows.into_iter().skip(offset).take(limit).collect();
            }
            (rows, total)
        };
        match section {
            "inventory" => {
                let all: Vec<Value> = record
                    .items
                    .iter()
                    .filter(|item| item.amount > 0)
                    .map(|item| self.inventory_row(item))
                    .collect();
                let (rows, total) = paged(all);
                Ok(Some(json!({
                    "section": "inventory",
                    "source": source,
                    "rows": rows,
                    "total": total,
                    "offset": offset,
                    "limit": limit,
                    "hasMore": offset.saturating_add(rows.len()) < total,
                    "generatedAt": now
                })))
            }
            "warehouse" => {
                let items = if kind == "bot" || is_bot_username(&record.username) {
                    store.fetch_character_warehouse_items(id).unwrap_or_default()
                } else {
                    store
                        .fetch_account_warehouse_items(id, &record.username)
                        .unwrap_or_default()
                };
                let all: Vec<Value> = items
                    .iter()
                    .filter(|item| item.amount > 0)
                    .map(|item| self.warehouse_row(item))
                    .collect();
                let (rows, total) = paged(all);
                Ok(Some(json!({
                    "section": "warehouse",
                    "source": "persisted",
                    "rows": rows,
                    "total": total,
                    "offset": offset,
                    "limit": limit,
                    "hasMore": offset.saturating_add(rows.len()) < total,
                    "generatedAt": now
                })))
            }
            "skills" => {
                let skills = store.skills_for_character(id);
                let all: Vec<Value> = skills
                    .into_iter()
                    .map(|(self_id, level, passive)| {
                        let name = self
                            .world_data
                            .skill_defs
                            .get(&(self_id.max(0) as u32))
                            .map(|def| def.name.clone())
                            .filter(|name| !name.is_empty())
                            .unwrap_or_else(|| format!("Skill {self_id}"));
                        json!({
                            "selfId": self_id,
                            "name": name,
                            "level": level,
                            "passive": passive
                        })
                    })
                    .collect();
                let (rows, total) = paged(all);
                Ok(Some(json!({
                    "section": "skills",
                    "source": source,
                    "rows": rows,
                    "total": total,
                    "offset": offset,
                    "limit": limit,
                    "hasMore": offset.saturating_add(rows.len()) < total,
                    "generatedAt": now
                })))
            }
            "pvp" => Ok(Some(json!({
                "section": "pvp",
                "generatedAt": now,
                "source": source,
                "totals": {
                    "pvp": record.pvp,
                    "pk": record.pk,
                    "karma": record.karma
                },
                "enemies": [],
                "lastEncounter": null,
                "incidents": []
            }))),
            "board" => Ok(Some(json!({
                "section": "board",
                "source": "board",
                "rows": [],
                "total": 0,
                "offset": offset,
                "limit": limit,
                "hasMore": false,
                "meetings": [],
                "generatedAt": now
            }))),
            _ => Ok(None),
        }
    }
}
