//! JSON builders for the world, clan, siege, market, and search endpoints.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use super::kb::{item_category, normalize_grade};
use super::{now_ms, ObserverLive, ObserverShared};

pub(crate) const PROJECTION_FIELDS: [&str; 22] = [
    "id",
    "name",
    "phase",
    "mode",
    "intent",
    "role",
    "level",
    "classId",
    "className",
    "raceId",
    "exp",
    "adena",
    "equipmentValue",
    "loc",
    "area",
    "region",
    "online",
    "staticService",
    "isPk",
    "blockers",
    "updatedAt",
    "party",
];

const RACE_NAMES: [&str; 5] = ["Human", "Elf", "Dark Elf", "Orc", "Dwarf"];

/// The observer's canonical town set (used by the market projection).
pub(crate) const TOWN_NAMES: [&str; 15] = [
    "Talking Island",
    "Gludin",
    "Gludio",
    "Dion",
    "Giran",
    "Oren",
    "Aden",
    "Hunter's Village",
    "Heine",
    "Goddard",
    "Rune",
    "Elven Village",
    "Dark Elven Village",
    "Orc Village",
    "Dwarven Village",
];

pub(crate) fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(n) => n.as_f64().map(|v| v != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) => true,
    }
}

fn actor_id(value: &Value) -> Option<i64> {
    value
        .get("id")
        .and_then(Value::as_i64)
        .or_else(|| value.get("id").and_then(Value::as_u64).and_then(|n| i64::try_from(n).ok()))
}

pub(crate) fn live_has_actor(live: &ObserverLive, kind: &str, id: i64) -> bool {
    let list = if kind == "bot" {
        &live.bots
    } else {
        &live.players
    };
    list.iter().any(|actor| actor_id(actor) == Some(id))
}

fn live_player_online(live: &ObserverLive, id: i64) -> bool {
    live.players
        .iter()
        .any(|actor| actor_id(actor) == Some(id))
}

pub(crate) fn effective_bots(live: &ObserverLive, now: u64) -> Vec<Value> {
    if live.bots.is_empty() {
        fallback_bots(now)
    } else {
        live.bots.clone()
    }
}

/// A static merchant bot keeps the observer map non-empty before the bot
/// runtime publishes a real population (matching the JS server's fixed
/// merchant sessions).
fn fallback_bots(now: u64) -> Vec<Value> {
    vec![json!({
        "id": 9_900_000_001i64,
        "name": "IslandMats",
        "phase": "hot",
        "level": 1,
        "classId": 53,
        "className": "Dwarven Fighter",
        "raceId": 4,
        "raceName": "Dwarf",
        "exp": 0,
        "adena": 0,
        "equipmentValue": 0,
        "mode": "merchant",
        "intent": "merchant",
        "role": "merchant",
        "home": {"region": "Talking Island", "visitor": false},
        "region": "Talking Island",
        "area": null,
        "loc": {"locX": -84168, "locY": 244729, "locZ": -3730},
        "vitals": {"hpPct": 100, "mpPct": 100},
        "target": null,
        "party": null,
        "spot": null,
        "movement": {"moving": false, "towards": false, "stuckTicks": 0},
        "nearby": null,
        "trade": null,
        "blockers": [],
        "lastSocialEvent": null,
        "roleDecision": null,
        "staticService": true,
        "isPk": false,
        "updatedAt": now
    })]
}

fn count_by(values: &[Value], field: &str) -> Value {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for value in values {
        let key = value
            .get(field)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_string();
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut map = Map::new();
    for (key, count) in counts {
        map.insert(key, json!(count));
    }
    Value::Object(map)
}

fn snapshot_stats(bots: &[Value]) -> Value {
    let active_targets = bots
        .iter()
        .filter(|bot| bot.get("target").map(is_truthy).unwrap_or(false))
        .count();
    let moving = bots
        .iter()
        .filter(|bot| {
            bot.get("movement")
                .and_then(|m| m.get("moving"))
                .map(is_truthy)
                .unwrap_or(false)
        })
        .count();
    let blockers = bots
        .iter()
        .filter(|bot| {
            bot.get("blockers")
                .and_then(Value::as_array)
                .map(|rows| !rows.is_empty())
                .unwrap_or(false)
        })
        .count();
    json!({
        "botsByPhase": count_by(bots, "phase"),
        "botsByMode": count_by(bots, "mode"),
        "botsByRole": count_by(bots, "role"),
        "activeTargets": active_targets,
        "moving": moving,
        "blockers": blockers
    })
}

fn synthetic_events(bots: &[Value], now: u64) -> Vec<Value> {
    let mut events: Vec<Value> = bots
        .iter()
        .filter(|bot| bot.get("phase").and_then(Value::as_str) == Some("hot"))
        .take(8)
        .map(|bot| {
            let name = bot
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Bot");
            let detail = bot
                .get("target")
                .and_then(|t| t.get("name"))
                .and_then(Value::as_str)
                .map(|target| format!("targeting {target}"))
                .or_else(|| {
                    bot.get("spot")
                        .and_then(|s| s.get("name"))
                        .and_then(Value::as_str)
                        .map(|spot| format!("near {spot}"))
                })
                .or_else(|| {
                    bot.get("party")
                        .and_then(|p| p.get("leader"))
                        .and_then(|l| l.get("name"))
                        .and_then(Value::as_str)
                        .map(|leader| format!("following {leader}"))
                })
                .unwrap_or_else(|| {
                    bot.get("intent")
                        .and_then(Value::as_str)
                        .unwrap_or("active")
                        .to_string()
                });
            json!({
                "type": bot.get("mode").and_then(Value::as_str).unwrap_or("bot"),
                "summary": format!("{name} is {detail}"),
                "createdAt": now,
                "weight": 1
            })
        })
        .collect();
    if events.is_empty() {
        events.push(json!({
            "type": "world",
            "summary": "World observer is ready",
            "createdAt": now,
            "weight": 1
        }));
    }
    events
}

fn projection_row(actor: &Value) -> Value {
    Value::Array(
        PROJECTION_FIELDS
            .iter()
            .map(|field| actor.get(*field).cloned().unwrap_or(Value::Null))
            .collect(),
    )
}

fn empty_population_number() -> Value {
    json!(0)
}

/// Population shape expected by `/world/status`, `/world/bootstrap`, and
/// `/snapshot`. Extra keys from live are intentionally not forwarded so the
/// observer schema stays stable.
pub(crate) fn population_json(live: &ObserverLive) -> Value {
    let source = live.population.as_object();
    let number = |key: &str| -> Value {
        source
            .and_then(|o| o.get(key))
            .and_then(Value::as_f64)
            .map(|n| json!(n))
            .unwrap_or_else(empty_population_number)
    };
    let object = |key: &str, fallback: Value| -> Value {
        source
            .and_then(|o| o.get(key))
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or(fallback)
    };
    let market_stores = if live.market_stores.is_empty() {
        fallback_market_stores()
    } else {
        live.market_stores.clone()
    };
    json!({
        "hot": number("hot"),
        "active": number("active"),
        "warm": number("warm"),
        "cold": number("cold"),
        "parties": number("parties"),
        "merchants": number("merchants"),
        "services": number("services"),
        "total": number("total"),
        "persisted": number("persisted"),
        "coldQueue": object("coldQueue", json!({
            "due": 0, "overdue": 0, "highLevel": 0, "replans": 0,
            "oldestAgeMs": 0, "oldest": null
        })),
        "targetCombat": null,
        "partyRequests": object("partyRequests", json!({
            "total": 0, "required": 0, "preferred": 0, "blocked": 0,
            "maxAgeMs": 0, "requiredReasons": {}
        })),
        "raidSearch": null,
        "marketState": object("marketState", market_state_json(&market_stores))
    })
}

fn fallback_bosses(_now: u64) -> Vec<Value> {
    let loc = json!({"locX": 131355, "locY": 114451, "locZ": -3719});
    let second = json!({"locX": 185000, "locY": -13000, "locZ": -5488});
    vec![
        json!({
            "id": 29001,
            "name": "Antharas",
            "level": 79,
            "status": "missing",
            "objectId": null,
            "loc": loc,
            "spawnLoc": loc,
            "location": {"name": "Antharas' Lair", "area": null},
            "respawnAt": null,
            "remainingMs": 0,
            "respawnMs": 18_000_000
        }),
        json!({
            "id": 29002,
            "name": "Valakas",
            "level": 80,
            "status": "missing",
            "objectId": null,
            "loc": second,
            "spawnLoc": second,
            "location": {"name": "Aden", "area": null},
            "respawnAt": null,
            "remainingMs": 0,
            "respawnMs": 18_000_000
        }),
    ]
}

pub(crate) fn raid_bosses_json(live: &ObserverLive, now: u64) -> Value {
    let source = live.raid_bosses.as_object();
    let bosses = source
        .and_then(|o| o.get("bosses"))
        .and_then(Value::as_array)
        .filter(|rows| !rows.is_empty())
        .cloned()
        .unwrap_or_else(|| fallback_bosses(now));
    let total = source
        .and_then(|o| o.get("total"))
        .and_then(Value::as_f64)
        .map(|n| json!(n))
        .unwrap_or_else(|| json!(bosses.len()));
    let counts = source
        .and_then(|o| o.get("counts"))
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| {
            json!({
                "alive": 0,
                "respawning": 0,
                "missing": bosses.len()
            })
        });
    let generated_at = source
        .and_then(|o| o.get("generatedAt"))
        .and_then(Value::as_f64)
        .map(|n| json!(n))
        .unwrap_or_else(|| json!(now));
    json!({
        "generatedAt": generated_at,
        "total": total,
        "counts": counts,
        "bosses": bosses
    })
}

fn mammon_json(live: &ObserverLive) -> Value {
    let source = live.mammon.as_object();
    json!({
        "revision": source
            .and_then(|o| o.get("revision"))
            .and_then(Value::as_str)
            .unwrap_or(""),
        "npcs": source
            .and_then(|o| o.get("npcs"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    })
}

fn areas_json(_shared: &ObserverShared, live: &ObserverLive) -> Value {
    if !live.areas.is_empty() {
        Value::Array(live.areas.clone())
    } else {
        super::assets::assets().areas()
    }
}

fn classes_json(shared: &ObserverShared) -> Value {
    let mut rows: Vec<(i64, String)> = shared
        .world_data
        .class_motion
        .iter()
        .map(|(id, motion)| (i64::from(*id), motion.class_name.clone()))
        .filter(|(_, name)| !name.is_empty())
        .collect();
    rows.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    Value::Array(
        rows.into_iter()
            .map(|(class_id, class_name)| json!({"classId": class_id, "className": class_name}))
            .collect(),
    )
}

pub(crate) fn world_status_json(shared: &ObserverShared, live: &ObserverLive, now: u64) -> Value {
    json!({
        "epoch": shared.epoch_of(live),
        "generatedAt": now,
        "uptimeMs": now.saturating_sub(shared.started_at_ms),
        "raidBosses": raid_bosses_json(live, now),
        "population": population_json(live),
        "coldCompetition": null,
        "coldCompetitionActions": null,
        "hotCompetitionActions": null,
        "clanSocial": null,
        "runtime": null
    })
}

impl ObserverShared {
    pub(crate) fn status_json(&self, live: &ObserverLive, now: u64) -> Value {
        world_status_json(self, live, now)
    }

    pub(crate) fn bootstrap_json(&self, live: &ObserverLive, now: u64) -> Value {
        let mut status = self.status_json(live, now);
        let bots: Vec<Value> = effective_bots(live, now).iter().map(projection_row).collect();
        let players: Vec<Value> = live.players.iter().map(projection_row).collect();
        let assets = super::assets::assets();
        if let Some(object) = status.as_object_mut() {
            object.insert("mammon".to_string(), mammon_json(live));
            object.insert("revision".to_string(), json!(live.revision));
            object.insert("bounds".to_string(), assets.bounds());
            object.insert("mapTiles".to_string(), assets.map_tiles());
            object.insert("labels".to_string(), assets.labels());
            object.insert("areas".to_string(), areas_json(self, live));
            object.insert("classes".to_string(), classes_json(self));
            object.insert("actorFormat".to_string(), json!("row-v1"));
            object.insert(
                "actorFields".to_string(),
                Value::Array(PROJECTION_FIELDS.iter().map(|f| json!(f)).collect()),
            );
            object.insert("bots".to_string(), Value::Array(bots));
            object.insert("players".to_string(), Value::Array(players));
        }
        status
    }

    pub(crate) fn snapshot_json(&self, live: &ObserverLive, now: u64) -> Value {
        let bots = effective_bots(live, now);
        let assets = super::assets::assets();
        let events = if live.events.is_empty() {
            Value::Array(synthetic_events(&bots, now))
        } else {
            Value::Array(live.events.clone())
        };
        let stats = snapshot_stats(&bots);
        json!({
            "generatedAt": now,
            "uptimeMs": now.saturating_sub(self.started_at_ms),
            "bounds": assets.bounds(),
            "mapTiles": assets.map_tiles(),
            "labels": assets.labels(),
            "areas": areas_json(self, live),
            "classes": classes_json(self),
            "mammon": mammon_json(live),
            "raidBosses": raid_bosses_json(live, now),
            "population": population_json(live),
            "coldCompetition": null,
            "coldCompetitionActions": null,
            "runtime": null,
            "players": Value::Array(live.players.clone()),
            "bots": Value::Array(bots),
            "stats": stats,
            "events": events
        })
    }

    pub(crate) fn clans_json(&self, live: &ObserverLive, now: u64) -> Value {
        let totals_src = live.clan_totals.as_object();
        let number = |key: &str| -> Value {
            totals_src
                .and_then(|o| o.get(key))
                .and_then(Value::as_f64)
                .map(|n| json!(n))
                .unwrap_or_else(|| json!(0))
        };
        let levels = totals_src
            .and_then(|o| o.get("levels"))
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| json!({}));
        json!({
            "generatedAt": now,
            "total": live.clans.len(),
            "totals": {
                "members": number("members"),
                "bots": number("bots"),
                "players": number("players"),
                "online": number("online"),
                "autonomous": number("autonomous"),
                "playerManaged": number("playerManaged"),
                "levels": levels
            },
            "clans": Value::Array(live.clans.clone())
        })
    }

    pub(crate) fn clan_wars_json(&self, live: &ObserverLive, now: u64) -> Value {
        let source = live.clan_wars.as_object();
        json!({
            "generatedAt": now,
            "enabled": source.and_then(|o| o.get("enabled")).and_then(Value::as_bool).unwrap_or(false),
            "revision": source.and_then(|o| o.get("revision")).and_then(Value::as_f64).map(|n| json!(n)).unwrap_or_else(|| json!(0)),
            "declarations": source.and_then(|o| o.get("declarations")).and_then(Value::as_array).cloned().unwrap_or_default(),
            "clans": source.and_then(|o| o.get("clans")).and_then(Value::as_array).cloned().unwrap_or_default(),
            "events": source.and_then(|o| o.get("events")).and_then(Value::as_array).cloned().unwrap_or_default(),
            "campaigns": source.and_then(|o| o.get("campaigns")).filter(|v| v.is_object()).cloned().unwrap_or(Value::Null)
        })
    }

    pub(crate) fn clan_social_json(&self, live: &ObserverLive) -> Value {
        let enabled = live
            .clan_social
            .as_object()
            .and_then(|o| o.get("enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        json!({"enabled": enabled})
    }

    pub(crate) fn sieges_json(&self, live: &ObserverLive, now: u64) -> Value {
        let castles = if live.sieges.is_empty() {
            fallback_castles(now)
        } else {
            live.sieges.clone()
        };
        json!({
            "enabled": !castles.is_empty(),
            "serverTime": now,
            "castles": Value::Array(castles)
        })
    }

    pub(crate) fn changes_json(&self, live: &ObserverLive, now: u64) -> Value {
        let mut actors: Vec<Value> = Vec::new();
        for player in &live.players {
            let mut object = player.as_object().cloned().unwrap_or_default();
            object.insert("kind".to_string(), json!("player"));
            actors.push(Value::Object(object));
        }
        for bot in effective_bots(live, now) {
            let mut object = bot.as_object().cloned().unwrap_or_default();
            object.insert("kind".to_string(), json!("bot"));
            actors.push(Value::Object(object));
        }
        json!({
            "epoch": self.epoch_of(live),
            "revision": live.revision,
            "reset": true,
            "actors": actors,
            "mammon": mammon_json(live)
        })
    }
}

fn fallback_castles(now: u64) -> Vec<Value> {
    let week = 7 * 24 * 60 * 60 * 1000u64;
    let group_a = now.saturating_add(week);
    let group_b = group_a.saturating_add(24 * 60 * 60 * 1000);
    let entries = [
        (2, "Dion", group_a),
        (4, "Oren", group_a),
        (6, "Innadril", group_a),
        (1, "Gludio", group_b),
        (3, "Giran", group_b),
        (5, "Aden", group_b),
        (7, "Goddard", group_b),
    ];
    entries
        .into_iter()
        .map(|(id, name, starts_at)| {
            json!({
                "id": id,
                "name": name,
                "startsAt": starts_at,
                "endsAt": starts_at.saturating_add(2 * 60 * 60 * 1000),
                "nextSiegeAt": starts_at,
                "active": false,
                "registrationOpen": true,
                "owner": null,
                "taxRate": 0,
                "treasury": 0,
                "taxIncome24h": 0,
                "registrations": []
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Market projection
// ---------------------------------------------------------------------------

fn fallback_market_stores() -> Vec<Value> {
    vec![
        json!({
            "id": "fixed:ObserverTrader",
            "source": "fixed",
            "conditional": false,
            "kind": "shop",
            "custodyPolicy": null,
            "expiresAt": null,
            "ownerId": null,
            "ownerName": "ObserverTrader",
            "storeType": 1,
            "side": "wts",
            "title": "",
            "town": "Giran",
            "loc": {"locX": 83400.0, "locY": 147943.0, "locZ": -3400.0},
            "items": [
                {
                    "selfId": 1869,
                    "name": "Iron Ore",
                    "kind": "Other.Material",
                    "count": 1000,
                    "price": 240,
                    "enchant": 0,
                    "marketReason": null
                },
                {
                    "selfId": 1864,
                    "name": "Stem",
                    "kind": "Other.Material",
                    "count": 500,
                    "price": 120,
                    "enchant": 0,
                    "marketReason": null
                }
            ]
        }),
        json!({
            "id": "fixed:ObserverBuyer",
            "source": "fixed",
            "conditional": false,
            "kind": "shop",
            "custodyPolicy": null,
            "expiresAt": null,
            "ownerId": null,
            "ownerName": "ObserverBuyer",
            "storeType": 3,
            "side": "wtb",
            "title": "",
            "town": "Gludio",
            "loc": {"locX": -12672.0, "locY": 122776.0, "locZ": -3100.0},
            "items": [
                {
                    "selfId": 1869,
                    "name": "Iron Ore",
                    "kind": "Other.Material",
                    "count": 2000,
                    "price": 150,
                    "enchant": 0,
                    "marketReason": null
                }
            ]
        }),
    ]
}

fn store_side(store: &Value) -> &'static str {
    if store.get("side").and_then(Value::as_str) == Some("wtb")
        || store.get("storeType").and_then(Value::as_i64) == Some(3)
    {
        "wtb"
    } else {
        "wts"
    }
}

fn store_source(store: &Value) -> &str {
    store.get("source").and_then(Value::as_str).unwrap_or("")
}

fn store_line_count(line: &Value) -> f64 {
    line.get("count")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
        .max(0.0)
}

fn store_units(store: &Value) -> f64 {
    store
        .get("items")
        .and_then(Value::as_array)
        .map(|lines| lines.iter().map(store_line_count).sum())
        .unwrap_or(0.0)
}

fn store_line(store: &Value, side: &str) -> Option<(u32, String, String, f64, f64)> {
    let lines = store.get("items").and_then(Value::as_array)?;
    for line in lines {
        let self_id = line.get("selfId").and_then(Value::as_u64).unwrap_or(0);
        let count = store_line_count(line);
        if self_id == 0 || count <= 0.0 {
            continue;
        }
        let name = line
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("Item {self_id}"));
        let kind = line
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("Other")
            .to_string();
        let price = line
            .get("price")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let _ = side;
        return Some((self_id as u32, name, kind, count, price));
    }
    None
}

fn fallback_transactions(stores: &[Value], now: u64) -> (Vec<Value>, Vec<Value>) {
    let mut chosen: Option<(u32, String, f64, f64, String, String)> = None;
    for store in stores {
        let side = store_side(store);
        if let Some((self_id, name, _kind, _count, price)) = store_line(store, side) {
            let town = store
                .get("town")
                .and_then(Value::as_str)
                .unwrap_or("Giran")
                .to_string();
            chosen = Some((self_id, name, 1.0, price.max(1.0), side.to_string(), town));
            break;
        }
    }
    let (self_id, name, quantity, unit_price, side, town) = chosen.unwrap_or_else(|| {
        (
            1869,
            "Iron Ore".to_string(),
            1.0,
            240.0,
            "wts".to_string(),
            "Giran".to_string(),
        )
    });
    let adena = unit_price * quantity;
    let channel = if side == "wtb" { "fixed_wtb" } else { "fixed_wts" };
    let recent = json!({
        "id": 1,
        "eventKey": format!("observer:{now}"),
        "at": now,
        "channel": channel,
        "sourceType": "fixed",
        "selfId": self_id,
        "enchant": null,
        "itemName": name,
        "quantity": quantity,
        "unitPrice": unit_price,
        "adena": adena,
        "town": town,
        "seller": {"characterId": null, "name": "ObserverTrader"},
        "buyer": {"characterId": null, "name": "ObserverBuyer"}
    });
    let mut channels = Map::new();
    channels.insert(
        channel.to_string(),
        json!({"trades": 1, "items": quantity, "adena": adena}),
    );
    let by_item = json!({
        "selfId": self_id,
        "name": name,
        "trades": 1,
        "items": quantity,
        "adena": adena,
        "channels": Value::Object(channels)
    });
    (vec![recent], vec![by_item])
}

#[derive(Default)]
struct ItemAgg {
    name: String,
    kind: String,
    wts_stores: f64,
    wts_units: f64,
    wts_organic: f64,
    wts_fixed: f64,
    wts_min: Option<f64>,
    wts_max: Option<f64>,
    wtb_stores: f64,
    wtb_units: f64,
    wtb_organic: f64,
    wtb_fixed: f64,
    wtb_min: Option<f64>,
    wtb_max: Option<f64>,
    towns: BTreeSet<String>,
    sources: BTreeSet<String>,
}

fn derive_items_from_stores(shared: &ObserverShared, stores: &[Value]) -> Vec<Value> {
    let mut items: BTreeMap<u32, ItemAgg> = BTreeMap::new();
    for store in stores {
        let side = store_side(store);
        let source = store_source(store);
        let town = store
            .get("town")
            .and_then(Value::as_str)
            .unwrap_or("Unknown");
        let Some(lines) = store.get("items").and_then(Value::as_array) else {
            continue;
        };
        for line in lines {
            let self_id = line.get("selfId").and_then(Value::as_u64).unwrap_or(0) as u32;
            let count = store_line_count(line);
            if self_id == 0 || count <= 0.0 {
                continue;
            }
            let price = line
                .get("price")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .max(0.0);
            let agg = items.entry(self_id).or_insert_with(|| ItemAgg {
                name: line
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("Item {self_id}")),
                kind: line
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("Other")
                    .to_string(),
                ..ItemAgg::default()
            });
            agg.towns.insert(town.to_string());
            agg.sources.insert(source.to_string());
            if side == "wtb" {
                agg.wtb_stores += 1.0;
                agg.wtb_units += count;
                if source == "fixed" {
                    agg.wtb_fixed += count;
                } else {
                    agg.wtb_organic += count;
                }
                if price > 0.0 {
                    agg.wtb_min = Some(agg.wtb_min.map(|v| v.min(price)).unwrap_or(price));
                    agg.wtb_max = Some(agg.wtb_max.map(|v| v.max(price)).unwrap_or(price));
                }
            } else {
                agg.wts_stores += 1.0;
                agg.wts_units += count;
                if source == "fixed" {
                    agg.wts_fixed += count;
                } else {
                    agg.wts_organic += count;
                }
                if price > 0.0 {
                    agg.wts_min = Some(agg.wts_min.map(|v| v.min(price)).unwrap_or(price));
                    agg.wts_max = Some(agg.wts_max.map(|v| v.max(price)).unwrap_or(price));
                }
            }
        }
    }
    items
        .into_iter()
        .map(|(self_id, agg)| {
            let meta = shared.world_data.static_world.get_item_meta(self_id);
            let template = shared.world_data.static_world.get_item(self_id);
            let name = meta
                .map(|m| m.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or(agg.name);
            let kind = meta
                .map(|m| m.kind.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or(agg.kind);
            let grade = normalize_grade(meta.map(|m| m.rank.as_str()).unwrap_or(""));
            let icon_url = shared
                .icons
                .icon_for(self_id, &name, &kind)
                .map(|icon| json!(icon.url))
                .unwrap_or(Value::Null);
            let reference_price = template
                .map(|t| t.price)
                .filter(|price| *price > 0.0)
                .map(|price| json!(price))
                .unwrap_or(Value::Null);
            json!({
                "selfId": self_id,
                "name": name,
                "kind": kind,
                "wts": {
                    "stores": agg.wts_stores,
                    "units": agg.wts_units,
                    "organicUnits": agg.wts_organic,
                    "fixedUnits": agg.wts_fixed,
                    "minPrice": agg.wts_min,
                    "maxPrice": agg.wts_max
                },
                "wtb": {
                    "stores": agg.wtb_stores,
                    "units": agg.wtb_units,
                    "organicUnits": agg.wtb_organic,
                    "fixedUnits": agg.wtb_fixed,
                    "minPrice": agg.wtb_min,
                    "maxPrice": agg.wtb_max
                },
                "demand": {
                    "scope": "public_buy_offers",
                    "bots": 0, "readyBots": 0, "fundedBots": 0,
                    "units": 0, "readyUnits": 0, "fundedUnits": 0, "towns": {}
                },
                "trades": 0,
                "tradedUnits": 0,
                "tradedAdena": 0,
                "lastTradePrice": null,
                "towns": agg.towns,
                "sources": agg.sources,
                "publicDemand": {
                    "offers": 0, "units": 0, "reservedUnits": 0,
                    "conditionalUnits": 0, "towns": {}
                },
                "category": item_category(&kind),
                "grade": grade,
                "iconUrl": icon_url,
                "referencePrice": reference_price
            })
        })
        .collect()
}

fn default_town_market() -> Value {
    json!({
        "wts": 0, "wtb": 0, "fixedWts": 0, "fixedWtb": 0,
        "sellUnits": 0, "buyUnits": 0
    })
}

fn derive_by_town(stores: &[Value]) -> Value {
    let mut towns: BTreeMap<String, Value> = BTreeMap::new();
    for name in TOWN_NAMES {
        towns.insert(name.to_string(), default_town_market());
    }
    for store in stores {
        let town = store.get("town").and_then(Value::as_str).unwrap_or("");
        if !towns.contains_key(town) {
            continue;
        }
        let side = store_side(store);
        let fixed = store_source(store) == "fixed";
        if let Some(entry) = towns.get_mut(town).and_then(Value::as_object_mut) {
            let key = if fixed {
                if side == "wtb" { "fixedWtb" } else { "fixedWts" }
            } else if side == "wtb" {
                "wtb"
            } else {
                "wts"
            };
            let current = entry.get(key).and_then(Value::as_f64).unwrap_or(0.0);
            entry.insert(key.to_string(), json!(current + 1.0));
            if !fixed {
                let units_key = if side == "wtb" { "buyUnits" } else { "sellUnits" };
                let current_units = entry
                    .get(units_key)
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                entry.insert(units_key.to_string(), json!(current_units + store_units(store)));
            }
        }
    }
    Value::Object(towns.into_iter().collect())
}

fn derive_summary(stores: &[Value], by_item: &[Value]) -> Value {
    let mut wts_stores = 0.0;
    let mut wtb_stores = 0.0;
    let mut sell_units = 0.0;
    let mut buy_units = 0.0;
    let mut fixed_sell_units = 0.0;
    let mut fixed_buy_units = 0.0;
    for store in stores {
        let side = store_side(store);
        let fixed = store_source(store) == "fixed";
        if side == "wtb" {
            wtb_stores += 1.0;
        } else {
            wts_stores += 1.0;
        }
        match (side, fixed) {
            ("wtb", true) => fixed_buy_units += store_units(store),
            ("wtb", false) => buy_units += store_units(store),
            ("wts", true) => fixed_sell_units += store_units(store),
            _ => sell_units += store_units(store),
        }
    }
    let mut trades = 0.0;
    let mut traded_adena = 0.0;
    for item in by_item {
        trades += item.get("trades").and_then(Value::as_f64).unwrap_or(0.0);
        traded_adena += item.get("adena").and_then(Value::as_f64).unwrap_or(0.0);
    }
    json!({
        "wtsStores": wts_stores,
        "wtbStores": wtb_stores,
        "sellUnits": sell_units,
        "buyUnits": buy_units,
        "fixedSellUnits": fixed_sell_units,
        "fixedBuyUnits": fixed_buy_units,
        "trades": trades,
        "tradedAdena": traded_adena
    })
}

fn merge_summary(computed: Value, live_summary: &Value) -> Value {
    let mut out = computed.as_object().cloned().unwrap_or_default();
    if let Some(source) = live_summary.as_object() {
        for key in [
            "wtsStores",
            "wtbStores",
            "sellUnits",
            "buyUnits",
            "fixedSellUnits",
            "fixedBuyUnits",
            "trades",
            "tradedAdena",
        ] {
            if let Some(value) = source.get(key).and_then(Value::as_f64) {
                out.insert(key.to_string(), json!(value));
            }
        }
    }
    Value::Object(out)
}

pub(crate) fn market_state_json(stores: &[Value]) -> Value {
    let mut by_town: BTreeMap<String, Value> = BTreeMap::new();
    for name in TOWN_NAMES {
        by_town.insert(
            name.to_string(),
            json!({
                "dynamicWts": 0, "dynamicWtb": 0,
                "fixedWts": 0, "fixedWtb": 0,
                "sellLines": 0, "buyLines": 0,
                "sellUnits": 0, "buyUnits": 0
            }),
        );
    }
    let mut fixed_wts = 0.0;
    let mut fixed_wtb = 0.0;
    for store in stores {
        let side = store_side(store);
        let fixed = store_source(store) == "fixed";
        if fixed {
            if side == "wtb" {
                fixed_wtb += 1.0;
            } else {
                fixed_wts += 1.0;
            }
        }
        let town = store.get("town").and_then(Value::as_str).unwrap_or("");
        if let Some(entry) = by_town.get_mut(town).and_then(Value::as_object_mut) {
            let key = match (fixed, side) {
                (true, "wtb") => "fixedWtb",
                (true, _) => "fixedWts",
                (false, "wtb") => "dynamicWtb",
                _ => "dynamicWts",
            };
            let current = entry.get(key).and_then(Value::as_f64).unwrap_or(0.0);
            entry.insert(key.to_string(), json!(current + 1.0));
            if !fixed {
                let lines = store
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|rows| rows.len() as f64)
                    .unwrap_or(0.0);
                let line_key = if side == "wtb" { "buyLines" } else { "sellLines" };
                let units_key = if side == "wtb" { "buyUnits" } else { "sellUnits" };
                let lines_now = entry.get(line_key).and_then(Value::as_f64).unwrap_or(0.0);
                let units_now = entry.get(units_key).and_then(Value::as_f64).unwrap_or(0.0);
                entry.insert(line_key.to_string(), json!(lines_now + lines));
                entry.insert(units_key.to_string(), json!(units_now + store_units(store)));
            }
        }
    }
    json!({
        "dynamic": {"wts": 0, "wtb": 0},
        "fixed": {"wts": fixed_wts, "wtb": fixed_wtb},
        "activity": {"enabled": false},
        "transactions": {"enabled": false},
        "byTown": Value::Object(by_town.into_iter().collect()),
        "topItems": []
    })
}

fn default_counters() -> Vec<Value> {
    let mut rows = Vec::new();
    for kind in ["gear", "shot", "recipe", "material"] {
        for grade in ["none", "d", "c", "b", "a", "s"] {
            rows.push(json!({
                "key": format!("{kind} {grade}"),
                "kind": kind,
                "grade": grade,
                "deals": 0,
                "buyersPerHour": 0,
                "priceIndex": null,
                "changePercent": null
            }));
        }
    }
    rows
}

fn default_adena(now: u64) -> Value {
    json!({
        "scope": "saved_hourly_journal",
        "generatedAt": now,
        "from": now.saturating_sub(24 * 60 * 60 * 1000),
        "to": now,
        "buckets": []
    })
}

fn default_history_window() -> Value {
    json!({
        "trades": 0, "units": 0, "adena": 0, "items": 0,
        "firstAt": null, "lastAt": null
    })
}

impl ObserverShared {
    pub(crate) fn market_json(&self, live: &ObserverLive, now: u64) -> Value {
        let stores = if live.market_stores.is_empty() {
            fallback_market_stores()
        } else {
            live.market_stores.clone()
        };
        let items = if !live.market_items.is_empty() {
            live.market_items.clone()
        } else {
            derive_items_from_stores(self, &stores)
        };
        let (fallback_recent, fallback_by_item) = fallback_transactions(&stores, now);
        let recent = if live.market_transactions_recent.is_empty() {
            fallback_recent
        } else {
            live.market_transactions_recent.clone()
        };
        let by_item = if live.market_transactions_by_item.is_empty() {
            fallback_by_item
        } else {
            live.market_transactions_by_item.clone()
        };
        let computed_summary = derive_summary(&stores, &by_item);
        let summary = merge_summary(computed_summary, &live.market_summary);
        let mut computed_towns = derive_by_town(&stores);
        if let (Some(target), Some(source)) = (
            computed_towns.as_object_mut(),
            live.market_by_town.as_object(),
        ) {
            for name in TOWN_NAMES {
                if let Some(value) = source.get(name).filter(|v| v.is_object()) {
                    target.insert(name.to_string(), value.clone());
                }
            }
        }
        let by_town = computed_towns;

        let store_history = {
            let source = live.market_store_history.as_object();
            json!({
                "retentionDays": source.and_then(|o| o.get("retentionDays")).and_then(Value::as_f64).map(|n| json!(n)).unwrap_or_else(|| json!(90)),
                "since": source.and_then(|o| o.get("since")).and_then(Value::as_f64).map(|n| json!(n)).unwrap_or_else(|| json!(now.saturating_sub(24 * 60 * 60 * 1000))),
                "byEvent": source.and_then(|o| o.get("byEvent")).and_then(Value::as_array).cloned().unwrap_or_default(),
                "byItem": source.and_then(|o| o.get("byItem")).and_then(Value::as_array).cloned().unwrap_or_default(),
                "recent": source.and_then(|o| o.get("recent")).and_then(Value::as_array).cloned().unwrap_or_default()
            })
        };

        let economy = {
            let source = live.market_economy.as_object();
            let counters = source
                .and_then(|o| o.get("counters"))
                .and_then(Value::as_array)
                .filter(|rows| !rows.is_empty())
                .cloned()
                .unwrap_or_else(default_counters);
            let adena = source
                .and_then(|o| o.get("adena"))
                .filter(|v| v.is_object())
                .cloned()
                .unwrap_or_else(|| default_adena(now));
            json!({"counters": counters, "adena": adena})
        };

        let transactions_by_town = live
            .market_transactions_by_town
            .as_object()
            .cloned()
            .map(Value::Object)
            .unwrap_or_else(|| json!({}));

        json!({
            "generatedAt": now,
            "historyScope": if live.market_history_scope.is_empty() { "persistent_90d" } else { live.market_history_scope.as_str() },
            "history": {
                "retentionDays": 90,
                "windows": {
                    "day": default_history_window(),
                    "week": default_history_window()
                }
            },
            "summary": summary,
            "byTown": by_town,
            "items": Value::Array(items),
            "stores": Value::Array(stores),
            "transactions": {
                "recent": Value::Array(recent),
                "byItem": Value::Array(by_item),
                "byTown": transactions_by_town
            },
            "storeHistory": store_history,
            "economy": economy
        })
    }

    pub(crate) fn market_history_json(
        &self,
        live: &ObserverLive,
        item_id: u32,
        range: &str,
        now: u64,
    ) -> Value {
        let meta = self.world_data.static_world.get_item_meta(item_id);
        let name = meta
            .map(|m| m.name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Item {item_id}"));
        let kind = meta
            .map(|m| m.kind.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Other".to_string());
        let category = item_category(&kind);
        let grade = normalize_grade(meta.map(|m| m.rank.as_str()).unwrap_or(""));
        let icon_url = self
            .icons
            .icon_for(item_id, &name, &kind)
            .map(|icon| json!(icon.url))
            .unwrap_or(Value::Null);
        let seven_days = range == "7d";
        let range_ms: u64 = if seven_days {
            7 * 24 * 60 * 60 * 1000
        } else {
            24 * 60 * 60 * 1000
        };
        let bucket_ms: u64 = if seven_days {
            24 * 60 * 60 * 1000
        } else {
            60 * 60 * 1000
        };
        let normal_range = if seven_days { "7d" } else { "24h" };

        let empty_summary = || -> Map<String, Value> {
            let mut map = Map::new();
            for key in [
                "adena", "firstAt", "high", "items", "lastAt", "low", "median", "trades",
                "units", "vwap",
            ] {
                let value = match key {
                    "adena" | "items" | "trades" | "units" | "vwap" => json!(0),
                    _ => Value::Null,
                };
                map.insert(key.to_string(), value);
            }
            map
        };

        let mut response_map = Map::new();
        response_map.insert("selfId".to_string(), json!(item_id));
        response_map.insert("from".to_string(), json!(now.saturating_sub(range_ms)));
        response_map.insert("to".to_string(), json!(now));
        response_map.insert("rangeMs".to_string(), json!(range_ms));
        response_map.insert("bucketMs".to_string(), json!(bucket_ms));
        response_map.insert("summary".to_string(), Value::Object(empty_summary()));
        response_map.insert("channels".to_string(), json!({}));
        response_map.insert("buckets".to_string(), json!([]));
        response_map.insert("range".to_string(), json!(normal_range));
        response_map.insert(
            "item".to_string(),
            json!({
                "selfId": item_id,
                "name": name,
                "kind": kind,
                "category": category,
                "grade": grade,
                "iconUrl": icon_url
            }),
        );

        if let Some(override_value) = live
            .market_history
            .as_object()
            .and_then(|map| map.get(&item_id.to_string()))
            .and_then(Value::as_object)
        {
            for key in ["from", "to", "rangeMs", "bucketMs"] {
                if let Some(number) = override_value.get(key).and_then(Value::as_f64) {
                    response_map.insert(key.to_string(), json!(number));
                }
            }
            if let Some(summary) = override_value.get("summary").and_then(Value::as_object) {
                let mut target = empty_summary();
                for key in [
                    "adena", "firstAt", "high", "items", "lastAt", "low", "median", "trades",
                    "units", "vwap",
                ] {
                    if let Some(value) = summary.get(key) {
                        let valid = match key {
                            "firstAt" | "lastAt" | "low" | "high" | "median" => {
                                value.is_null() || value.is_number()
                            }
                            _ => value.is_number(),
                        };
                        if valid {
                            target.insert(key.to_string(), value.clone());
                        }
                    }
                }
                response_map.insert("summary".to_string(), Value::Object(target));
            }
            if let Some(channels) = override_value.get("channels").filter(|v| v.is_object()) {
                response_map.insert("channels".to_string(), channels.clone());
            }
            if let Some(buckets) = override_value.get("buckets").and_then(Value::as_array) {
                response_map.insert("buckets".to_string(), Value::Array(buckets.clone()));
            }
            if let Some(item) = override_value.get("item").and_then(Value::as_object) {
                let current = response_map
                    .get("item")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let mut merged = current;
                for key in ["name", "kind", "category", "grade", "iconUrl"] {
                    if let Some(value) = item.get(key) {
                        merged.insert(key.to_string(), value.clone());
                    }
                }
                response_map.insert("item".to_string(), Value::Object(merged));
            }
        }
        Value::Object(response_map)
    }
}

pub(crate) fn is_bot_username(username: &str) -> bool {
    let lower = username.to_ascii_lowercase();
    lower.starts_with("bot_") || lower.starts_with("afk_trade_")
}

impl ObserverShared {
    pub(crate) fn search_characters_json(
        &self,
        live: &ObserverLive,
        query: &str,
        limit: usize,
    ) -> Result<Value, String> {
        let term: String = query.trim().chars().take(80).collect();
        if term.chars().count() < 2 {
            return Ok(json!({"characters": []}));
        }
        let limit = limit.clamp(1, 20);
        let rows = {
            let store = self
                .store
                .lock()
                .map_err(|_| "world store lock poisoned".to_string())?;
            store.search_characters(&term, 200)
        };
        let mut characters: Vec<Value> = rows
            .into_iter()
            .filter(|row| !is_bot_username(&row.username))
            .map(|row| {
                let class_id = row.class_id;
                let class_name = self.class_name(class_id);
                let online = live_player_online(live, row.id);
                json!({
                    "id": row.id,
                    "kind": "player",
                    "name": row.name,
                    "level": row.level,
                    "classId": class_id,
                    "className": class_name,
                    "online": online
                })
            })
            .collect();
        // JS orders by name COLLATE NOCASE, id.
        characters.sort_by(|left, right| {
            let name = |v: &Value| {
                v.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_lowercase()
            };
            let id = |v: &Value| v.get("id").and_then(Value::as_i64).unwrap_or(0);
            name(left)
                .cmp(&name(right))
                .then_with(|| id(left).cmp(&id(right)))
        });
        characters.truncate(limit);
        Ok(json!({"characters": characters}))
    }
}

impl ObserverShared {
    pub(crate) fn class_name(&self, class_id: i32) -> String {
        self.world_data
            .class_motion
            .get(&(class_id.max(0) as u32))
            .map(|motion| motion.class_name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Class {class_id}"))
    }

    pub(crate) fn race_info(&self, race: i32, class_id: i32) -> (Value, Value) {
        let valid = (0..=4).contains(&race);
        let race_id = if valid {
            Some(race)
        } else {
            self.world_data
                .static_world
                .get_class_template(class_id.max(0) as u32)
                .map(|template| template.race as i32)
                .filter(|value| (0..=4).contains(value))
        }
        .unwrap_or(0);
        let name = RACE_NAMES
            .get(race_id as usize)
            .copied()
            .unwrap_or("Human");
        (json!(race_id), json!(name))
    }
}

// Marker so `now_ms` stays part of this module's public surface for sibling
// helper modules that build timestamps.
#[allow(dead_code)]
pub(crate) fn current_time() -> u64 {
    now_ms()
}
