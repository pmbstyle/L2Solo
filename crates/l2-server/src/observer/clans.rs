//! Read-only data for the existing clan manager. Resolve icons after
//! releasing the WAL snapshot. Item searches never request a world update.
use super::*;
use crate::persistence::{InventoryReader, bot_clans::tasks::order_recipe};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::OnceLock;

#[derive(Default)]
pub(super) struct Panels {
    reader: OnceLock<Mutex<InventoryReader>>,
    items: OnceLock<Vec<Item>>,
}
struct Item {
    id: u32,
    key: String,
    craftable: bool,
}

fn listed(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && !n.starts_with("(not used)")
        && !n.bytes().all(|b| b == b'_' || b.is_ascii_digit())
}

impl ObserverShared {
    fn order_item(&self, id: u32, name: &str) -> (String, Option<String>) {
        let kind = self
            .world_data
            .static_world
            .get_item_meta(id)
            .map(|m| m.kind.clone())
            .unwrap_or_default();
        let icon = self.icons.icon_for(id, name, &kind).map(|i| i.url);
        (kind, icon)
    }

    pub(super) fn order_items(&self, query: &HashMap<String, String>) -> Value {
        let q = query.get("q").map(String::as_str).unwrap_or("");
        let needle = q.trim().chars().take(80).collect::<String>().to_lowercase();
        let id = needle.parse::<u32>().ok();
        let limit = query
            .get("limit")
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|&n| n != 0)
            .unwrap_or(40)
            .clamp(1, 80) as usize;
        let items = self.clan_panels.items.get_or_init(|| {
            let craftable = self
                .world_data
                .recipes_by_item_id
                .values()
                .filter(|r| order_recipe(r))
                .map(|r| r.product_id as u32)
                .collect::<HashSet<_>>();
            let mut entries = self
                .world_data
                .item_wire
                .iter()
                .filter_map(|(&id, it)| {
                    let key = it.name.to_lowercase();
                    (!matches!(id, 0 | 57) && listed(&key)).then(|| Item {
                        id,
                        key,
                        craftable: craftable.contains(&id),
                    })
                })
                .collect::<Vec<_>>();
            entries.sort_unstable_by(|a, b| a.key.cmp(&b.key).then(a.id.cmp(&b.id)));
            entries
        });
        let mut buckets: [Vec<&Item>; 3] = Default::default();
        for item in items {
            let category = if needle.is_empty() || id == Some(item.id) || needle == item.key {
                0
            } else if item.key.starts_with(&needle) {
                1
            } else if item.key.contains(&needle) {
                2
            } else {
                continue;
            };
            if buckets[category].len() < limit {
                buckets[category].push(item);
            }
            if buckets[0].len() == limit {
                break;
            }
        }
        let matches=buckets.into_iter().flatten().take(limit).map(|row|{
            let it=&self.world_data.item_wire[&row.id];
            let(kind,icon)=self.order_item(row.id,&it.name);
            json!({"id":row.id,"name":it.name,"kind":kind,"price":it.price.max(0.) as i64,"iconUrl":icon,"craftable":row.craftable})
        }).collect::<Vec<_>>();
        json!({"query":q,"items":matches})
    }

    pub(super) fn clan_panel(
        &self,
        clan: i64,
        live: &ObserverLive,
        now: u64,
    ) -> io::Result<Option<Value>> {
        let entry = &self.clan_panels.reader;
        if entry.get().is_none() {
            let reader = self
                .store
                .lock()
                .map_err(|_| io::Error::other("world store offline"))?
                .inventory_reader()
                .ok_or_else(|| io::Error::other("world reader offline"))?;
            let _ = entry.set(Mutex::new(reader));
        }
        let Some(mut panel) = entry
            .get()
            .ok_or_else(|| io::Error::other("world reader offline"))?
            .lock()
            .map_err(|_| io::Error::other("reader offline"))?
            .clan_panel(clan)?
        else {
            return Ok(None);
        };
        panel["generatedAt"] = now.into();
        let bots = live
            .bot_rows
            .iter()
            .filter(|b| b.clan_id == clan)
            .map(|b| (b.id, b))
            .collect::<HashMap<_, _>>();
        let players = live
            .players
            .iter()
            .filter_map(|m| m["id"].as_i64())
            .collect::<HashSet<_>>();
        let leader = panel["clan"]["leaderId"].as_i64();
        let mut online = 0usize;
        let mut members = Vec::new();
        if let Some(rows) = panel["members"].as_array_mut() {
            for m in rows {
                let id = m["id"].as_i64().unwrap_or_default();
                m["className"] = self
                    .class_name(m["classId"].as_i64().unwrap_or_default() as i32)
                    .into();
                m["isLeader"] = (Some(id) == leader).into();
                let bot = m["kind"] == "bot";
                m["isBot"] = bot.into();
                let connected = players.contains(&id) || bots.contains_key(&id);
                online += usize::from(connected);
                m["online"] = connected.into();
                if let Some(b) = bots.get(&id) {
                    m["role"] = b.role.clone().into();
                    m["level"] = b.level.into();
                    m["phase"] = b.phase.clone().into();
                    m["activity"] = b.activity.clone().into();
                    m["region"] = b.current_region.clone().into();
                    m["partyId"] = json!(b.party_id);
                }
                if bot {
                    members.push(m.clone());
                }
            }
        }
        panel["bots"] = members.into();
        panel["clan"]["onlineMembers"] = online.into();
        let mut blood = 0i64;
        for it in panel["warehouse"].as_array_mut().into_iter().flatten() {
            let id = it["selfId"].as_u64().unwrap_or_default() as u32;
            if id == 1419 {
                blood = blood.saturating_add(it["amount"].as_i64().unwrap_or(0));
            }
            let (kind, icon) = self.order_item(id, it["name"].as_str().unwrap_or_default());
            it["kind"] = kind.into();
            it["iconUrl"] = json!(icon);
        }
        panel["clan"]["warehouse"]["bloodMarks"] = blood.into();
        let icon = |order: &mut Value| {
            if let Some(id) = order["itemId"].as_u64() {
                order["iconUrl"] = json!(
                    self.order_item(id as u32, order["itemName"].as_str().unwrap_or_default())
                        .1
                );
            }
        };
        icon(&mut panel["order"]);
        for order in panel["orderHistory"].as_array_mut().into_iter().flatten() {
            icon(order);
        }
        Ok(Some(panel))
    }
}
