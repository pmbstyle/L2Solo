#![cfg(test)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Map, Value};

use super::kb::{ItemListParams, NpcListParams};
use super::{now_ms, ObserverLive, ObserverServer, ObserverShared};
use crate::config::ObserverConfig;
use crate::data_loader::LoadedWorldData;
use crate::persistence::{NewCharacterSpec, NewItemSpec, NewShortcutSpec, NewSkillSpec, WorldStore};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repo_static_dir() -> PathBuf {
    manifest_dir().join("../../src/WorldObserver/public")
}

fn golden_schemas() -> &'static Value {
    static GOLDEN: OnceLock<Value> = OnceLock::new();
    GOLDEN.get_or_init(|| {
        serde_json::from_str::<Value>(include_str!("golden-schemas.json"))
            .expect("embedded golden schema fixture parses")
    })
}

fn expected_schema(key: &str) -> Value {
    golden_schemas()
        .get(key)
        .and_then(|entry| entry.get("schema"))
        .cloned()
        .unwrap_or_else(|| panic!("golden schema missing key {key}"))
}

/// Rust equivalent of `schemaFingerprint` in `scripts/wire-suite.js`.
fn schema_fingerprint(value: &Value, depth: usize) -> Value {
    match value {
        Value::Null => json!("null"),
        Value::Bool(_) => json!("boolean"),
        Value::Number(_) => json!("number"),
        Value::String(_) => json!("string"),
        Value::Array(rows) => {
            if rows.is_empty() {
                json!(["empty"])
            } else {
                json!([schema_fingerprint(&rows[0], depth + 1)])
            }
        }
        Value::Object(map) => {
            if depth >= 2 {
                json!("object")
            } else {
                let mut out = Map::new();
                for (key, value) in map {
                    out.insert(key.clone(), schema_fingerprint(value, depth + 1));
                }
                Value::Object(out)
            }
        }
    }
}

fn assert_schema(key: &str, value: &Value) {
    assert_eq!(
        schema_fingerprint(value, 0),
        expected_schema(key),
        "schema mismatch for {key}"
    );
}

struct Fixture {
    shared: Arc<ObserverShared>,
    character_id: i64,
}

fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut store, _) = WorldStore::open(Path::new(":memory:")).expect("open in-memory store");
        store
            .ensure_account("headless_account", "pw")
            .expect("ensure test account");
        let spec = NewCharacterSpec {
            username: "headless_account".to_string(),
            name: "WireHuman1".to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 1,
            hp: 50.0,
            max_hp: 126.4,
            mp: 25.0,
            max_mp: 38.4,
            cp: 50.56,
            max_cp: 50.56,
            loc_x: -72352,
            loc_y: 257936,
            loc_z: -3104,
            starter_items: vec![
                NewItemSpec {
                    self_id: 2369,
                    name: "Squire's Sword".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                },
                NewItemSpec {
                    self_id: 1146,
                    name: "Squire's Shirt".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 10,
                    class1: 0,
                    class2: 0,
                },
                NewItemSpec {
                    self_id: 1147,
                    name: "Squire's Pants".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 11,
                    class1: 0,
                    class2: 0,
                },
                NewItemSpec {
                    self_id: 10,
                    name: "Dagger".to_string(),
                    amount: 1,
                    equipped: false,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                },
            ],
            starter_skills: vec![
                NewSkillSpec {
                    self_id: 194,
                    name: "Lucky".to_string(),
                    passive: true,
                    level: 1,
                },
                NewSkillSpec {
                    self_id: 1322,
                    name: "Common Craft".to_string(),
                    passive: false,
                    level: 1,
                },
            ],
            starter_shortcuts: Vec::<NewShortcutSpec>::new(),
        };
        let character = store
            .create_character(spec)
            .expect("create test character");
        let config = ObserverConfig {
            enabled: true,
            hostname: "127.0.0.1".to_string(),
            port: 0,
            static_dir: repo_static_dir(),
        };
        let shared = ObserverShared::new(
            world_data,
            Arc::new(Mutex::new(store)),
            config,
            now_ms(),
        );
        Fixture {
            shared,
            character_id: character.id,
        }
    })
}

fn neutral_config() -> ObserverConfig {
    ObserverConfig {
        enabled: true,
        hostname: "127.0.0.1".to_string(),
        port: 0,
        static_dir: repo_static_dir(),
    }
}

pub(super) fn new_empty_shared() -> Arc<ObserverShared> {
    let world_data = Arc::new(LoadedWorldData::minimal_builtin());
    let (store, _) = WorldStore::open(Path::new(":memory:")).expect("open in-memory store");
    ObserverShared::new(
        world_data,
        Arc::new(Mutex::new(store)),
        neutral_config(),
        now_ms(),
    )
}

const NOW: u64 = 1_800_000_000_000;

#[test]
fn world_schemas_match_golden() {
    let f = fixture();
    let live = ObserverLive::default();
    assert_schema(
        "GET /observer/api/world/status",
        &f.shared.status_json(&live, NOW),
    );
    assert_schema(
        "GET /observer/api/world/bootstrap",
        &f.shared.bootstrap_json(&live, NOW),
    );
    assert_schema(
        "GET /observer/api/snapshot",
        &f.shared.snapshot_json(&live, NOW),
    );
}

#[test]
fn clan_siege_and_market_schemas_match_golden() {
    let f = fixture();
    let live = ObserverLive::default();
    assert_schema("GET /observer/api/clans", &f.shared.clans_json(&live, NOW));
    assert_schema(
        "GET /observer/api/clans/wars",
        &f.shared.clan_wars_json(&live, NOW),
    );
    assert_schema(
        "GET /observer/api/clans/social",
        &f.shared.clan_social_json(&live),
    );
    assert_schema("GET /observer/api/sieges", &f.shared.sieges_json(&live, NOW));
    assert_schema("GET /observer/api/market", &f.shared.market_json(&live, NOW));
    assert_schema(
        "GET /observer/api/market/history?itemId=57",
        &f.shared.market_history_json(&live, 57, "24h", NOW),
    );
    assert_schema(
        "GET /observer/api/market/history?itemId=invalid",
        &json!({"error": "invalid_market_item"}),
    );
    let sieges = f.shared.sieges_json(&live, NOW);
    assert!(
        sieges
            .get("castles")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().any(|row| row
                .get("name")
                .and_then(Value::as_str)
                .map(|name| name.eq_ignore_ascii_case("Gludio"))
                .unwrap_or(false)))
            .unwrap_or(false),
        "sieges must include Gludio"
    );
}

#[test]
fn knowledge_schemas_match_golden() {
    let f = fixture();
    let icons = &f.shared.icons;
    let meta = f
        .shared
        .knowledge
        .meta_json(icons)
        .expect("knowledge meta");
    assert_schema("GET /observer/api/knowledge/meta", &meta);

    let params = ItemListParams {
        q: "Blue Wolf Breastplate".to_string(),
        category: "all".to_string(),
        grade: "all".to_string(),
        page: None,
        limit: None,
        exact_first: true,
    };
    let items = f
        .shared
        .knowledge
        .list_items_json(icons, &params)
        .expect("knowledge items");
    assert_schema(
        "GET /observer/api/knowledge/items?q=Blue+Wolf+Breastplate",
        &items,
    );
    assert_eq!(
        items
            .get("items")
            .and_then(Value::as_array)
            .and_then(|rows| rows.first())
            .and_then(|row| row.get("name"))
            .and_then(Value::as_str),
        Some("Blue Wolf Breastplate"),
        "exact item name must rank first"
    );

    let item = f
        .shared
        .knowledge
        .item_detail_json(icons, 57)
        .expect("item detail")
        .expect("item 57 exists");
    assert_schema("GET /observer/api/knowledge/items/57", &item);
    assert_eq!(item.get("name").and_then(Value::as_str), Some("Adena"));
    assert_eq!(
        item.get("stats").and_then(Value::as_object).map(Map::len),
        Some(0),
        "Adena stats must be the empty object"
    );
    assert!(f
        .shared
        .knowledge
        .item_detail_json(icons, 99_999_999)
        .expect("item detail missing")
        .is_none());

    let npc_list = f
        .shared
        .knowledge
        .list_npcs_json(
            icons,
            &NpcListParams {
                q: "Gremlin".to_string(),
                min_level: None,
                max_level: None,
                raid: "all".to_string(),
                weaknesses: Vec::new(),
                hp_multipliers: Vec::new(),
                page: None,
                limit: None,
            },
        )
        .expect("npc list");
    let first_npc = npc_list
        .get("items")
        .and_then(Value::as_array)
        .and_then(|rows| rows.first())
        .cloned()
        .expect("Gremlin search returns rows");
    assert_eq!(first_npc.get("name").and_then(Value::as_str), Some("Gremlin"));
    let first_id = first_npc
        .get("id")
        .and_then(Value::as_u64)
        .expect("npc id") as u32;
    let npc = f
        .shared
        .knowledge
        .npc_detail_json(icons, first_id)
        .expect("npc detail")
        .expect("gremlin detail");
    assert_schema("GET /observer/api/knowledge/npcs/:gremlin", &npc);
    assert!(f
        .shared
        .knowledge
        .npc_detail_json(icons, 99_999_999)
        .expect("npc detail missing")
        .is_none());
}

#[test]
fn actor_and_collection_schemas_match_golden() {
    let f = fixture();
    let live = ObserverLive::default();
    let id = f.character_id;

    let detail = f
        .shared
        .actor_detail_json(&live, "player", id, NOW)
        .expect("actor detail")
        .expect("test character exists");
    assert_schema("GET /observer/api/actor/player/:id", &detail);
    assert_eq!(detail.get("name").and_then(Value::as_str), Some("WireHuman1"));

    let search = f
        .shared
        .search_characters_json(&live, "WireHuman1", 6)
        .expect("character search");
    assert_schema(
        "GET /observer/api/characters/search?q=WireHuman1",
        &search,
    );
    assert!(search
        .get("characters")
        .and_then(Value::as_array)
        .map(|rows| rows
            .iter()
            .any(|row| row.get("name").and_then(Value::as_str) == Some("WireHuman1")))
        .unwrap_or(false));

    for (section, golden_key) in [
        ("inventory", "GET /observer/api/actor/player/:id/inventory"),
        ("warehouse", "GET /observer/api/actor/player/:id/warehouse"),
        ("skills", "GET /observer/api/actor/player/:id/skills"),
        ("pvp", "GET /observer/api/actor/player/:id/pvp"),
        ("board", "GET /observer/api/actor/player/:id/board"),
    ] {
        let collection = f
            .shared
            .actor_collection_json(&live, "player", id, section, 0, 100, NOW)
            .expect("collection")
            .expect("test character collection");
        assert_schema(golden_key, &collection);
    }
}

#[cfg(feature = "bots")]
#[test]
fn bot_projection_reuses_only_released_revisions() {
    let shared = new_empty_shared();
    let publish = |id| shared.set_live(ObserverLive {
        updated_at_ms: NOW,
        bot_rows: Arc::new(vec![super::bot_row::BotRow {
            id,
            name: format!("Bot{id}"),
            ..Default::default()
        }]),
        ..Default::default()
    });
    publish(11);
    let held = shared.http_snapshot();
    publish(12);
    assert!(shared.take_bot_buffer().is_empty());
    let actor = shared.actor_detail_json(&held, "bot", 11, NOW + 1).unwrap().unwrap();
    assert_eq!(actor["name"], "Bot11");
    assert_eq!(actor["updatedAt"], NOW);
    assert_eq!(shared.snapshot_json(&held, NOW)["bots"][0], actor);
    let map = shared.changes_json(&held, NOW, 0);
    assert_eq!(map["actors"][0]["id"], actor["id"]);
    assert_eq!(map["actors"][0]["name"], actor["name"]);
    assert!(map["actors"][0].get("combat").is_none());
    assert_eq!(shared.live_snapshot().bots[0]["id"], 12);
    publish(13);
    assert_eq!(shared.take_bot_buffer()[0].id, 12);
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn live_projection_overrides_defaults() {
    let shared = new_empty_shared();
    let mut live = ObserverLive::default();
    live.epoch = "live-epoch".to_string();
    live.revision = 7;
    live.population = json!({"hot": 2, "active": 1, "warm": 0, "cold": 3, "total": 5});
    live.players = vec![json!({
        "id": 42,
        "name": "LivePlayer",
        "phase": "player",
        "mode": "player",
        "intent": "online",
        "role": "player",
        "level": 10,
        "classId": 0,
        "className": "Human Fighter",
        "raceId": 0,
        "exp": 0,
        "adena": 5,
        "equipmentValue": 10,
        "loc": {"locX": 1, "locY": 2, "locZ": 3},
        "area": null,
        "region": null,
        "online": true,
        "isPk": false,
        "blockers": []
    })];
    live.bots = vec![json!({
        "id": 43,
        "name": "LiveBot",
        "phase": "cold",
        "mode": "hunting",
        "intent": "background_resolve",
        "role": "dps",
        "level": 5,
        "classId": 0,
        "className": "Human Fighter",
        "raceId": 0,
        "exp": 0,
        "adena": 0,
        "equipmentValue": 0,
        "loc": {"locX": 4, "locY": 5, "locZ": 6},
        "area": null,
        "region": null,
        "isPk": false,
        "blockers": [],
        "staticService": false,
        "updatedAt": NOW
    })];
    shared.set_live(live);
    let current = shared.live_snapshot();
    let status = shared.status_json(&current, NOW);
    assert_eq!(status.get("epoch").and_then(Value::as_str), Some("live-epoch"));
    let population = status.get("population").expect("population");
    assert_eq!(population.get("hot").and_then(Value::as_f64), Some(2.0));
    assert_eq!(population.get("total").and_then(Value::as_f64), Some(5.0));
    let bootstrap = shared.bootstrap_json(&current, NOW);
    assert_eq!(bootstrap.get("revision").and_then(Value::as_f64), Some(7.0));
    assert_eq!(
        bootstrap
            .get("players")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(1)
    );
    let snapshot = shared.snapshot_json(&current, NOW);
    assert_eq!(
        snapshot
            .get("bots")
            .and_then(Value::as_array)
            .and_then(|rows| rows.first())
            .and_then(|row| row.get("name"))
            .and_then(Value::as_str),
        Some("LiveBot")
    );
}

#[derive(Debug)]
struct HttpResult {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

fn http_request(port: u16, method: &str, path: &str) -> HttpResult {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect observer");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("set timeout");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .expect("write request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(0);
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    HttpResult {
        status,
        headers,
        body: body.to_string(),
    }
}

#[test]
fn http_routes_match_contract() {
    let f = fixture();
    let mut server = ObserverServer::start(Arc::clone(&f.shared)).expect("start observer");
    let port = server.local_port();

    let root = http_request(port, "GET", "/");
    assert_eq!(root.status, 302);
    assert_eq!(root.headers.get("location").map(String::as_str), Some("/observer/"));

    let index = http_request(port, "GET", "/observer/");
    assert_eq!(index.status, 200);
    assert_eq!(
        index.headers.get("content-type").map(String::as_str),
        Some("text/html; charset=utf-8")
    );

    let asset = http_request(port, "GET", "/observer/app.js");
    assert_eq!(asset.status, 200);
    assert_eq!(
        asset.headers.get("content-type").map(String::as_str),
        Some("application/javascript; charset=utf-8")
    );

    let status = http_request(port, "GET", "/observer/api/world/status");
    assert_eq!(status.status, 200);
    assert_eq!(
        status.headers.get("content-type").map(String::as_str),
        Some("application/json; charset=utf-8")
    );
    let body: Value = serde_json::from_str(&status.body).expect("status JSON");
    assert_schema("GET /observer/api/world/status", &body);

    let post = http_request(port, "POST", "/observer/api/sieges");
    assert_eq!(post.status, 405);
    assert!(!post.headers.contains_key("content-type"));
    assert!(post.body.is_empty());

    let bad_history = http_request(port, "GET", "/observer/api/market/history?itemId=not_a_number");
    assert_eq!(bad_history.status, 400);
    let body: Value = serde_json::from_str(&bad_history.body).expect("error JSON");
    assert_schema("GET /observer/api/market/history?itemId=invalid", &body);

    let missing_item = http_request(port, "GET", "/observer/api/knowledge/items/99999999");
    assert_eq!(missing_item.status, 404);
    let body: Value = serde_json::from_str(&missing_item.body).expect("missing item JSON");
    assert_schema("GET /observer/api/knowledge/items/99999999", &body);

    let missing_npc = http_request(port, "GET", "/observer/api/knowledge/npcs/99999999");
    assert_eq!(missing_npc.status, 404);
    let body: Value = serde_json::from_str(&missing_npc.body).expect("missing npc JSON");
    assert_schema("GET /observer/api/knowledge/npcs/99999999", &body);

    let changes = http_request(port, "GET", "/observer/api/world/changes");
    assert!(changes.status == 204 || changes.status == 200);

    let traversal = http_request(port, "GET", "/observer/%2e%2e/%2e%2e/etc/passwd");
    assert!(traversal.status == 403 || traversal.status == 404);

    server.close();
}

#[test]
fn disabled_bot_population_hides_static_observer_fallbacks() {
    let f = fixture();
    let idle = ObserverLive::default();
    assert_eq!(
        f.shared.bootstrap_json(&idle, NOW)["bots"].as_array().unwrap().len(),
        1,
        "standalone idle observer keeps its static demo merchant"
    );
    let idle_market = f.shared.market_json(&idle, NOW);
    let idle_stores = idle_market["stores"].as_array().unwrap();
    assert_eq!(
        idle_stores.len(),
        2,
        "bot-enabled idle observer keeps both fixed market fallback stores"
    );
    assert!(idle_stores
        .iter()
        .any(|store| store["id"].as_str() == Some("fixed:ObserverTrader")));
    assert!(idle_stores
        .iter()
        .any(|store| store["id"].as_str() == Some("fixed:ObserverBuyer")));
    assert!(!idle_market["items"].as_array().unwrap().is_empty());
    assert_eq!(
        idle_market["transactions"]["recent"].as_array().unwrap().len(),
        1,
        "bot-enabled idle observer keeps its synthetic fixed-market transaction"
    );
    let idle_status = f.shared.status_json(&idle, NOW);
    assert_eq!(
        idle_status["population"]["marketState"]["fixed"]["wts"].as_f64(),
        Some(1.0)
    );
    assert_eq!(
        idle_status["population"]["marketState"]["fixed"]["wtb"].as_f64(),
        Some(1.0)
    );

    let mut live = ObserverLive::default();
    live.bots_enabled = false;
    let bootstrap = f.shared.bootstrap_json(&live, NOW);
    assert!(bootstrap["bots"].as_array().unwrap().is_empty());
    assert_eq!(bootstrap["population"]["total"].as_f64(), Some(0.0));
    let snapshot = f.shared.snapshot_json(&live, NOW);
    assert!(snapshot["bots"].as_array().unwrap().is_empty());
    assert_eq!(snapshot["population"]["merchants"].as_f64(), Some(0.0));
    let changes = f.shared.changes_json(&live, NOW, 0);
    assert!(changes["actors"].as_array().unwrap().is_empty());
    let market = f.shared.market_json(&live, NOW);
    assert!(market["stores"].as_array().unwrap().is_empty());
    assert!(market["items"].as_array().unwrap().is_empty());
    assert!(market["transactions"]["recent"].as_array().unwrap().is_empty());
    assert!(market["transactions"]["byItem"].as_array().unwrap().is_empty());
    let status = f.shared.status_json(&live, NOW);
    for key in ["hot", "cold", "merchants", "services", "parties", "total", "persisted"] {
        assert_eq!(status["population"][key].as_f64(), Some(0.0), "population.{key}");
    }
    assert_eq!(
        status["population"]["marketState"]["fixed"]["wts"].as_f64(),
        Some(0.0)
    );
    assert_eq!(
        status["population"]["marketState"]["fixed"]["wtb"].as_f64(),
        Some(0.0)
    );
}

#[test]
fn idle_observer_skips_publish_until_live_http_request_and_expires() {
    let shared = new_empty_shared();
    shared.attach_publisher();
    assert!(!shared.is_live_active());
    assert!(!shared.should_publish());

    let mut server = ObserverServer::start(Arc::clone(&shared)).expect("start observer");
    let port = server.local_port();

    // Non-live endpoints must never mark the observer active or wake publishing.
    let perf = http_request(port, "GET", "/observer/api/perf");
    assert_eq!(perf.status, 200);
    let kb = http_request(port, "GET", "/observer/api/knowledge/meta");
    assert!(kb.status == 200 || kb.status == 500);
    let missing = http_request(port, "GET", "/observer/api/does-not-exist");
    assert_eq!(missing.status, 404);
    assert!(!shared.is_live_active(), "non-live routes must stay idle");
    assert!(!shared.should_publish(), "non-live routes must not trigger publish");

    // Simulate the game tick publishing on demand when `should_publish()` flips true.
    // `pub_lock` lets the test inspect state immediately after clock advances without
    // racing the background poller; `publishes_bg` increments strictly after `set_live`.
    let pub_shared = Arc::clone(&shared);
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let publishes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let publishes_bg = Arc::clone(&publishes);
    let pub_lock = Arc::new(Mutex::new(()));
    let pub_lock_bg = Arc::clone(&pub_lock);
    let publisher = std::thread::spawn(move || {
        let mut seq = 0u64;
        while !stop_bg.load(std::sync::atomic::Ordering::Acquire) {
            if let Ok(_guard) = pub_lock_bg.try_lock() {
                if pub_shared.should_publish() {
                    seq += 1;
                    let mut live = ObserverLive::default();
                    live.revision = seq;
                    live.runtime = json!({ "native": true, "publishCount": seq });
                    pub_shared.set_live(live);
                    publishes_bg.fetch_add(1, std::sync::atomic::Ordering::Release);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    });

    // First live request wakes the publisher and receives the fresh state.
    let resp = http_request(port, "GET", "/observer/api/world/status");
    assert_eq!(resp.status, 200);
    let body: Value = serde_json::from_str(&resp.body).expect("status json");
    assert_eq!(body["runtime"]["native"], true);
    assert_eq!(body["runtime"]["publishCount"], 1);
    assert!(shared.is_live_active());
    assert!(
        !shared.should_publish(),
        "must throttle within OBSERVER_PUBLISH_INTERVAL right after publish"
    );

    // After publish interval elapses while still within active window -> publishes again.
    {
        let _pause = pub_lock.lock().unwrap();
        shared.advance_mono_ms_for_test(super::OBSERVER_PUBLISH_INTERVAL.as_millis() as u64 + 25);
        assert!(shared.is_live_active());
        assert!(shared.should_publish());
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    while publishes.load(std::sync::atomic::Ordering::Acquire) < 2
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(publishes.load(std::sync::atomic::Ordering::Acquire), 2);
    assert!(!shared.should_publish());

    // After active window expires -> drops cleanly back to idle.
    {
        let _pause = pub_lock.lock().unwrap();
        shared.advance_mono_ms_for_test(super::OBSERVER_ACTIVE_WINDOW.as_millis() as u64 + 100);
        assert!(!shared.is_live_active());
        assert!(!shared.should_publish());
    }
    std::thread::sleep(std::time::Duration::from_millis(25));
    assert_eq!(
        publishes.load(std::sync::atomic::Ordering::Acquire),
        2,
        "expired idle observer must not publish"
    );

    // Reconnecting after idle wakes publishing again and returns fresh revision 3.
    let resp2 = http_request(port, "GET", "/observer/api/world/status");
    assert_eq!(resp2.status, 200);
    let body2: Value = serde_json::from_str(&resp2.body).expect("status json 2");
    assert_eq!(body2["runtime"]["publishCount"], 3);

    stop.store(true, std::sync::atomic::Ordering::Release);
    let _ = publisher.join();
    shared.detach_publisher();
    server.close();
}

#[test]
fn detach_publisher_wakes_waiting_live_request_promptly() {
    let shared = new_empty_shared();
    shared.attach_publisher();
    let waiter_shared = Arc::clone(&shared);
    let start = std::time::Instant::now();
    let waiter = std::thread::spawn(move || {
        let _ = waiter_shared.live_snapshot_for_request();
        start.elapsed()
    });
    std::thread::sleep(std::time::Duration::from_millis(25));
    shared.detach_publisher();
    let elapsed = waiter.join().expect("waiter join");
    assert!(
        elapsed < std::time::Duration::from_millis(250),
        "detach_publisher must wake waiting request promptly, took {elapsed:?}"
    );
    assert!(!shared.is_publisher_attached_for_test());
    assert!(!shared.is_publish_requested_for_test());
    shared.advance_mono_ms_for_test(super::OBSERVER_ACTIVE_WINDOW.as_millis() as u64 + 100);
    assert!(!shared.is_live_active());
    assert!(!shared.should_publish());
}

#[test]
fn member_rows_come_from_the_requested_publication_and_keep_saved_player_clans() {
    use super::bot_row::BotRow;
    let shared = new_empty_shared();
    let row = |id, name: &str, level| BotRow {
        id, name: name.into(), level, class_id: 2, class_name: "Gladiator".into(),
        ..BotRow::default()
    };
    let saved = json!({"id": 2, "members": [{"id": 42, "online": false}]});
    shared.set_live(ObserverLive {
        bot_rows: Arc::new(vec![row(10, "Two", 40), row(12, "Lead", 48)]),
        clans: vec![json!({"id": 1, "leaderId": 12, "members": []}), saved.clone()],
        bot_clan_rows: Arc::new(vec![vec![1, 0]]),
        ..ObserverLive::default()
    });
    let held = shared.http_snapshot();
    let full = shared.live_snapshot();
    shared.set_live(ObserverLive::default());
    assert!(held.clans[0]["members"].as_array().unwrap().is_empty());
    assert!(full.bot_clan_rows.is_empty());
    assert_eq!(full.clans[0]["members"], json!([
        {"id": 12, "name": "Lead", "level": 48, "classId": 2, "className": "Gladiator", "leader": true, "online": true},
        {"id": 10, "name": "Two", "level": 40, "classId": 2, "className": "Gladiator", "leader": false, "online": true}
    ]));
    assert_eq!(full.clans[1], saved);
    assert_eq!(shared.clans_json(&held, 100)["clans"], json!(full.clans));
    assert_eq!(shared.clans_json(&full, 101)["clans"], json!(full.clans));
    assert!(shared.live_snapshot().clans.is_empty());
}
