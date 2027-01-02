//! HTTP server, routing, and static asset delivery for the observer.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};

use super::kb::{ItemListParams, NpcListParams};
use super::ObserverShared;

#[cfg(feature = "bots")]
mod orders;

/// Running observer HTTP server.
pub struct ObserverServer {
    port: u16,
    shutdown: Arc<tokio::sync::Notify>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ObserverServer {
    /// Bind the configured host/port and start the HTTP server on a dedicated
    /// thread. Binding happens synchronously so `local_port()` is immediately
    /// usable (including with `port = 0`).
    pub fn start(shared: Arc<ObserverShared>) -> io::Result<Self> {
        let bind_host = shared.config.hostname.clone();
        let bind_port = shared.config.port;
        let std_listener = std::net::TcpListener::bind((bind_host.as_str(), bind_port))?;
        std_listener.set_nonblocking(true)?;
        let port = std_listener.local_addr()?.port();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(std_listener)?
        };

        let shutdown = Arc::new(tokio::sync::Notify::new());
        let shutdown_thread = Arc::clone(&shutdown);
        let thread = std::thread::Builder::new()
            .name("l2-observer".to_string())
            .spawn(move || {
                let app = Router::new().fallback(handle).with_state(shared);
                let result = runtime.block_on(async move {
                    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
                        .with_graceful_shutdown(async move {
                            shutdown_thread.notified().await;
                        })
                        .await
                });
                if let Err(err) = result {
                    eprintln!("l2-server: observer server failed: {err}");
                }
            })?;

        Ok(Self {
            port,
            shutdown,
            thread: Some(thread),
        })
    }

    /// The actual bound TCP port.
    pub fn local_port(&self) -> u16 {
        self.port
    }

    /// Request graceful shutdown and wait for the serving thread to exit.
    pub fn close(&mut self) {
        self.shutdown.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for ObserverServer {
    fn drop(&mut self) {
        self.close();
    }
}

async fn handle(State(shared): State<Arc<ObserverShared>>, req: Request) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = parse_query(req.uri().query().unwrap_or(""));
    // Follow the game runtime's (optionally accelerated) world clock so observer
    // timestamps and living-world countdowns stay consistent.
    let now = shared.current_epoch_ms();

    #[cfg(feature = "bots")]
    if let Some(route) = orders::route(&path) {
        return orders::handle(&shared, route, req).await;
    }

    if method != Method::GET {
        if path.starts_with("/observer/api/") {
            return empty_response(StatusCode::METHOD_NOT_ALLOWED, Some("GET"));
        }
        if path == "/" || path == "/observer" {
            return redirect_response();
        }
        return text_response(StatusCode::NOT_FOUND, "Not found");
    }

    if path == "/" || path == "/observer" {
        return redirect_response();
    }

    if path.starts_with("/observer/api/") {
        let shared_for_api = Arc::clone(&shared);
        let path_for_api = path.clone();
        let query_for_api = query.clone();
        return match tokio::task::spawn_blocking(move || {
            handle_api(&shared_for_api, &path_for_api, &query_for_api, now)
        })
        .await
        {
            Ok(response) => response,
            Err(_) => error_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                "observer request worker failed",
            ),
        };
    }

    serve_static(&shared, &path)
}

fn redirect_response() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    response
        .headers_mut()
        .insert(header::LOCATION, HeaderValue::from_static("/observer/"));
    response
}

fn empty_response(status: StatusCode, allow: Option<&'static str>) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    if let Some(allow) = allow {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static(allow));
    }
    response
}

fn text_response(status: StatusCode, text: &'static str) -> Response {
    let mut response = Response::new(Body::from(text));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn json_response(status: StatusCode, value: &Value) -> Response {
    let bytes = match serde_json::to_vec(value) {
        Ok(bytes) => bytes,
        Err(_) => b"{\"error\":\"serialization_failed\"}".to_vec(),
    };
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn error_json(status: StatusCode, message: &str) -> Response {
    json_response(status, &json!({"error": message}))
}

fn not_found_json(message: &str) -> Response {
    error_json(StatusCode::NOT_FOUND, message)
}

fn is_live_api_path(path: &str) -> bool {
    matches!(
        path,
        "/observer/api/world/status"
            | "/observer/api/world/bootstrap"
            | "/observer/api/snapshot"
            | "/observer/api/clans"
            | "/observer/api/clans/wars"
            | "/observer/api/clans/social"
            | "/observer/api/sieges"
            | "/observer/api/market"
            | "/observer/api/market/history"
            | "/observer/api/world/changes"
            | "/observer/api/characters/search"
    ) || path.starts_with("/observer/api/actor/")
}

fn handle_api(shared: &Arc<ObserverShared>, path: &str, query: &HashMap<String, String>, now: u64) -> Response {
    #[cfg(feature = "bots")]
    if path == "/observer/api/clan-order-items" {
        return json_response(StatusCode::OK, &shared.order_items(query));
    }
    #[cfg(feature = "bots")]
    if let Some(clan) = path.strip_prefix("/observer/api/clan/")
        .and_then(|s| s.parse::<i64>().ok()).filter(|id| *id > 0)
    {
        let live = shared.live_snapshot_for_request();
        return match shared.clan_panel(clan, &live, now) {
            Ok(Some(detail)) => json_response(StatusCode::OK, &detail),
            Ok(None) => not_found_json("Clan not found"),
            Err(_) => error_json(StatusCode::SERVICE_UNAVAILABLE, "Clan snapshot unavailable"),
        };
    }
    // Only endpoints that project live world state mark the observer active
    // and wake idle snapshot publishing. Knowledge-base, perf, and unknown 404
    // routes must never trigger `build_live` or clone the live projection.
    let live = if is_live_api_path(path) {
        shared.live_snapshot_for_request()
    } else {
        super::ObserverLive::default()
    };
    match path {
        "/observer/api/perf" => json_response(StatusCode::OK, &shared.perf_json(now)),
        "/observer/api/world/status" => json_response(StatusCode::OK, &shared.status_json(&live, now)),
        "/observer/api/world/bootstrap" => json_response(StatusCode::OK, &shared.bootstrap_json(&live, now)),
        "/observer/api/snapshot" => {
            let mut response = json_response(StatusCode::OK, &shared.snapshot_json(&live, now));
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            response.headers_mut().insert(
                HeaderName::from_static("x-observer-revision"),
                HeaderValue::from_str(&live.revision.to_string())
                    .unwrap_or_else(|_| HeaderValue::from_static("0")),
            );
            response
        }
        "/observer/api/clans" => json_response(StatusCode::OK, &shared.clans_json(&live, now)),
        "/observer/api/clans/wars" => json_response(StatusCode::OK, &shared.clan_wars_json(&live, now)),
        "/observer/api/clans/social" => json_response(StatusCode::OK, &shared.clan_social_json(&live)),
        "/observer/api/sieges" => json_response(StatusCode::OK, &shared.sieges_json(&live, now)),
        "/observer/api/market" => json_response(StatusCode::OK, &shared.market_json(&live, now)),
        "/observer/api/market/history" => handle_market_history(shared, &live, query, now),
        "/observer/api/world/changes" => handle_world_changes(shared, &live, query, now),
        "/observer/api/characters/search" => handle_character_search(shared, &live, query),
        "/observer/api/knowledge/meta" => match shared.knowledge.meta_json(&shared.icons) {
            Ok(value) => json_response(StatusCode::OK, &value),
            Err(err) => error_json(StatusCode::INTERNAL_SERVER_ERROR, &err),
        },
        "/observer/api/knowledge/items" => handle_knowledge_items(shared, query),
        "/observer/api/knowledge/npcs" => handle_knowledge_npcs(shared, query),
        _ => {
            if let Some(rest) = path.strip_prefix("/observer/api/knowledge/items/") {
                if let Some(id) = parse_u32_path(rest) {
                    return match shared.knowledge.item_detail_json(&shared.icons, id) {
                        Ok(Some(value)) => json_response(StatusCode::OK, &value),
                        Ok(None) => not_found_json("Item not found"),
                        Err(err) => error_json(StatusCode::INTERNAL_SERVER_ERROR, &err),
                    };
                }
                return text_response(StatusCode::NOT_FOUND, "Not found");
            }
            if let Some(rest) = path.strip_prefix("/observer/api/knowledge/npcs/") {
                if let Some(id) = parse_u32_path(rest) {
                    return match shared.knowledge.npc_detail_json(&shared.icons, id) {
                        Ok(Some(value)) => json_response(StatusCode::OK, &value),
                        Ok(None) => not_found_json("NPC not found"),
                        Err(err) => error_json(StatusCode::INTERNAL_SERVER_ERROR, &err),
                    };
                }
                return text_response(StatusCode::NOT_FOUND, "Not found");
            }
            if let Some(rest) = path.strip_prefix("/observer/api/actor/") {
                return handle_actor(shared, &live, rest, query, now);
            }
            text_response(StatusCode::NOT_FOUND, "Not found")
        }
    }
}

fn parse_u32_path(raw: &str) -> Option<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u32>().ok()
}

fn handle_market_history(
    shared: &Arc<ObserverShared>,
    live: &super::ObserverLive,
    query: &HashMap<String, String>,
    now: u64,
) -> Response {
    let item_id = match query.get("itemId").and_then(|raw| raw.parse::<i64>().ok()) {
        Some(id) if id > 0 && id <= i64::from(u32::MAX) => id as u32,
        _ => return error_json(StatusCode::BAD_REQUEST, "invalid_market_item"),
    };
    let range = query.get("range").map(|s| s.as_str()).unwrap_or("24h");
    let value = shared.market_history_json(live, item_id, range, now);
    json_response(StatusCode::OK, &value)
}

fn handle_world_changes(
    shared: &Arc<ObserverShared>,
    live: &super::ObserverLive,
    query: &HashMap<String, String>,
    now: u64,
) -> Response {
    let since = query
        .get("since")
        .and_then(|raw| raw.parse::<u64>().ok())
        .unwrap_or(0);
    if live.revision == 0 || since == live.revision {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NO_CONTENT;
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        let epoch = shared.epoch_of(live);
        let safe_epoch: String = epoch.chars().filter(|c| c.is_ascii_graphic()).collect();
        response.headers_mut().insert(
            HeaderName::from_static("x-observer-epoch"),
            HeaderValue::from_str(&safe_epoch).unwrap_or_else(|_| HeaderValue::from_static("-")),
        );
        response.headers_mut().insert(
            HeaderName::from_static("x-observer-revision"),
            HeaderValue::from_str(&live.revision.to_string())
                .unwrap_or_else(|_| HeaderValue::from_static("0")),
        );
        return response;
    }
    json_response(StatusCode::OK, &shared.changes_json(live, now, since))
}

fn handle_character_search(
    shared: &Arc<ObserverShared>,
    live: &super::ObserverLive,
    query: &HashMap<String, String>,
) -> Response {
    let q = query.get("q").map(|s| s.as_str()).unwrap_or("");
    let limit = parse_search_limit(query.get("limit"));
    match shared.search_characters_json(live, q, limit) {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(err) => error_json(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

fn parse_search_limit(raw: Option<&String>) -> usize {
    let default = 6usize;
    let Some(raw) = raw else {
        return default;
    };
    let Ok(value) = raw.trim().parse::<f64>() else {
        return default;
    };
    if !value.is_finite() || value == 0.0 {
        return default;
    }
    let floor = value.floor();
    if floor <= 1.0 {
        1
    } else if floor >= 20.0 {
        20
    } else {
        floor as usize
    }
}

fn positive_usize(raw: Option<&String>) -> Option<usize> {
    let raw = raw?;
    let value = raw.trim().parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    let floor = value.floor();
    if floor < 1.0 || floor > 1_000_000.0 {
        return None;
    }
    Some(floor as usize)
}

fn parse_f64(raw: Option<&String>) -> Option<f64> {
    raw?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn handle_knowledge_items(shared: &Arc<ObserverShared>, query: &HashMap<String, String>) -> Response {
    let params = ItemListParams {
        q: query.get("q").cloned().unwrap_or_default(),
        category: query.get("category").cloned().unwrap_or_else(|| "all".to_string()),
        grade: query.get("grade").cloned().unwrap_or_else(|| "all".to_string()),
        page: positive_usize(query.get("page")),
        limit: positive_usize(query.get("limit")),
        exact_first: query
            .get("exactFirst")
            .map(|value| value != "false")
            .unwrap_or(true),
    };
    match shared.knowledge.list_items_json(&shared.icons, &params) {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(err) => error_json(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

fn handle_knowledge_npcs(shared: &Arc<ObserverShared>, query: &HashMap<String, String>) -> Response {
    let known_weaknesses = ["blunt", "holy", "bow", "fire", "water", "wind", "earth", "dark"];
    let weaknesses: Vec<String> = query
        .get("weakness")
        .map(|raw| {
            raw.split(',')
                .map(|entry| entry.trim().to_lowercase())
                .filter(|entry| known_weaknesses.contains(&entry.as_str()))
                .collect()
        })
        .unwrap_or_default();
    let hp_multipliers: Vec<f64> = query
        .get("hpMultiplier")
        .map(|raw| {
            raw.split(',')
                .filter_map(|entry| entry.trim().parse::<f64>().ok())
                .filter(|value| value.is_finite() && *value > 0.0)
                .map(|value| (value * 1e8).round() / 1e8)
                .collect()
        })
        .unwrap_or_default();
    let params = NpcListParams {
        q: query.get("q").cloned().unwrap_or_default(),
        min_level: parse_f64(query.get("minLevel")),
        max_level: parse_f64(query.get("maxLevel")),
        raid: query.get("raid").cloned().unwrap_or_else(|| "all".to_string()),
        weaknesses,
        hp_multipliers,
        page: positive_usize(query.get("page")),
        limit: positive_usize(query.get("limit")),
    };
    match shared.knowledge.list_npcs_json(&shared.icons, &params) {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(err) => error_json(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

fn handle_actor(
    shared: &Arc<ObserverShared>,
    live: &super::ObserverLive,
    rest: &str,
    query: &HashMap<String, String>,
    now: u64,
) -> Response {
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    }
    let kind = parts[0];
    if kind != "player" && kind != "bot" {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    }
    let id = match parts[1].parse::<i64>() {
        Ok(id) if id > 0 => id,
        _ => {
            return if parts.len() == 3 {
                not_found_json("Character not found")
            } else {
                not_found_json("Actor not found")
            };
        }
    };
    if parts.len() == 2 {
        return match shared.actor_detail_json(live, kind, id, now) {
            Ok(Some(value)) => json_response(StatusCode::OK, &value),
            Ok(None) => not_found_json("Actor not found"),
            Err(err) => error_json(StatusCode::INTERNAL_SERVER_ERROR, &err),
        };
    }

    let section = parts[2];
    if !matches!(section, "inventory" | "warehouse" | "skills" | "pvp" | "board") {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    }
    let (offset, limit) = match parse_pagination(query) {
        Ok(values) => values,
        Err(()) => return error_json(StatusCode::BAD_REQUEST, "invalid_profile_collection"),
    };
    match shared.actor_collection_json(live, kind, id, section, offset, limit, now) {
        Ok(Some(value)) => json_response(StatusCode::OK, &value),
        Ok(None) => not_found_json("Character not found"),
        Err(err) => error_json(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

fn parse_pagination(query: &HashMap<String, String>) -> Result<(usize, usize), ()> {
    let offset = match query.get("offset").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(raw) => raw.parse::<i64>().map_err(|_| ())?,
        None => 0,
    };
    let limit = match query.get("limit").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(raw) => raw.parse::<i64>().map_err(|_| ())?,
        None => 100,
    };
    if !(0..=100_000).contains(&offset) || !(1..=100).contains(&limit) {
        return Err(());
    }
    Ok((offset as usize, limit as usize))
}

// ---------------------------------------------------------------------------
// Static file delivery
// ---------------------------------------------------------------------------

fn serve_static(shared: &Arc<ObserverShared>, path: &str) -> Response {
    if path == "/observer/" {
        return serve_file(shared, "index.html", "text/html; charset=utf-8");
    }
    if path == "/observer/autopilot" || path == "/observer/autopilot/" {
        return serve_file(shared, "autopilot.html", "text/html; charset=utf-8");
    }
    if path == "/observer/market" || path == "/observer/market/" {
        return serve_file(shared, "market.html", "text/html; charset=utf-8");
    }
    if path == "/observer/database"
        || path == "/observer/database/"
        || path.starts_with("/observer/database/items")
        || path.starts_with("/observer/database/npcs")
    {
        return serve_file(shared, "knowledge-base.html", "text/html; charset=utf-8");
    }
    if path == "/observer/item-icons/supplemental.json" {
        return serve_item_icon(shared, "supplemental.json");
    }
    if let Some(raw) = path.strip_prefix("/observer/item-icons/") {
        if raw.is_empty() || raw.contains('/') {
            return text_response(StatusCode::NOT_FOUND, "Not found");
        }
        let decoded = match percent_decode(raw, false) {
            Some(value) => value,
            None => return text_response(StatusCode::NOT_FOUND, "Not found"),
        };
        if decoded.contains('/') || decoded.contains('\\') || decoded == "." || decoded == ".." {
            return text_response(StatusCode::NOT_FOUND, "Not found");
        }
        return serve_item_icon(shared, &decoded);
    }
    if is_spa_path(path) {
        return serve_file(shared, "index.html", "text/html; charset=utf-8");
    }
    if let Some(relative) = path.strip_prefix("/observer/") {
        let decoded = match percent_decode(relative, false) {
            Some(value) => value,
            None => return text_response(StatusCode::NOT_FOUND, "Not found"),
        };
        let mut safe = PathBuf::new();
        for component in decoded.split('/') {
            if component.is_empty() || component == "." {
                continue;
            }
            if component == ".."
                || component.contains('\\')
                || component.contains('\0')
            {
                return text_response(StatusCode::FORBIDDEN, "Forbidden");
            }
            safe.push(component);
        }
        if safe.as_os_str().is_empty() {
            return serve_file(shared, "index.html", "text/html; charset=utf-8");
        }
        let Some(relative) = safe.to_str() else {
            return text_response(StatusCode::NOT_FOUND, "Not found");
        };
        let content_type = content_type_for(relative);
        return serve_file(shared, relative, content_type);
    }
    text_response(StatusCode::NOT_FOUND, "Not found")
}

fn is_spa_path(path: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    if matches!(
        trimmed,
        "/observer/world"
            | "/observer/overview"
            | "/observer/characters"
            | "/observer/parties"
            | "/observer/sieges"
            | "/observer/rankings"
    ) {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix("/observer/raid-bosses") {
        return rest.is_empty() || (rest.starts_with('/') && rest[1..].chars().all(|c| c.is_ascii_digit()));
    }
    if let Some(rest) = trimmed.strip_prefix("/observer/clans") {
        if rest.is_empty() {
            return true;
        }
        if let Some(after) = rest.strip_prefix('/') {
            let mut parts = after.split('/');
            let id = parts.next().unwrap_or("");
            let tail = parts.next();
            let more = parts.next();
            if id.chars().all(|c| c.is_ascii_digit())
                && !id.is_empty()
                && more.is_none()
                && (tail.is_none() || tail == Some("map"))
            {
                return true;
            }
        }
    }
    if let Some(rest) = trimmed.strip_prefix("/observer/actors/") {
        let mut parts = rest.split('/');
        let kind = parts.next().unwrap_or("");
        let id = parts.next().unwrap_or("");
        return (kind == "bot" || kind == "player")
            && !id.is_empty()
            && id.chars().all(|c| c.is_ascii_digit())
            && parts.next().is_none();
    }
    if let Some(rest) = trimmed.strip_prefix("/observer/dungeons/") {
        if !rest.is_empty() && !rest.contains('/') {
            return rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        }
    }
    false
}

fn content_type_for(relative: &str) -> &'static str {
    let lower = relative.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "map" => "application/json; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn serve_file(shared: &Arc<ObserverShared>, relative: &str, content_type: &'static str) -> Response {
    let static_dir = &shared.config.static_dir;
    let Some(base) = canonical_dir(static_dir) else {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    };
    let candidate = base.join(relative);
    let Ok(canonical) = std::fs::canonicalize(&candidate) else {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    };
    if !canonical.starts_with(&base) {
        return text_response(StatusCode::FORBIDDEN, "Forbidden");
    }
    let Ok(contents) = std::fs::read(&canonical) else {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    };
    let mut response = Response::new(Body::from(contents));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=0, must-revalidate"));
    response
}

fn serve_item_icon(shared: &Arc<ObserverShared>, file: &str) -> Response {
    let static_dir = &shared.config.static_dir;
    let Some(base) = canonical_dir(static_dir) else {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    };
    let icons_dir = base.join("item-icons");
    let Ok(canonical_icons) = std::fs::canonicalize(&icons_dir) else {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    };
    let candidate = canonical_icons.join(file);
    let Ok(canonical) = std::fs::canonicalize(&candidate) else {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    };
    if !canonical.starts_with(&canonical_icons) {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    }
    let Ok(contents) = std::fs::read(&canonical) else {
        return text_response(StatusCode::NOT_FOUND, "Not found");
    };
    let content_type = content_type_for(file);
    let mut response = Response::new(Body::from(contents));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type),
    );
    response
}

fn canonical_dir(path: &Path) -> Option<PathBuf> {
    let canonical = std::fs::canonicalize(path).ok()?;
    if canonical.is_dir() {
        Some(canonical)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// URL helpers
// ---------------------------------------------------------------------------

fn parse_query(raw: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        let key = percent_decode(key, true).unwrap_or_else(|| key.to_string());
        let value = percent_decode(value, true).unwrap_or_else(|| value.to_string());
        out.entry(key).or_insert(value);
    }
    out
}

fn percent_decode(input: &str, plus_as_space: bool) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let high = hex_value(bytes[index + 1])?;
            let low = hex_value(bytes[index + 2])?;
            out.push((high << 4) | low);
            index += 3;
        } else if byte == b'+' && plus_as_space {
            out.push(b' ');
            index += 1;
        } else {
            out.push(byte);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
