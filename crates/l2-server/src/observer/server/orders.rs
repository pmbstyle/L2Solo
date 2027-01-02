//! Local Observer controls for the native clan executor.
use super::*;
use crate::observer::orders::Request as Command;
use crate::persistence::bot_clans::tasks::Change;
use axum::extract::ConnectInfo;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

pub(super) struct Route {
    clan: i64,
    id: Option<i64>,
    change: Option<Change>,
}
fn positive(part: &str) -> Option<i64> {
    part.parse().ok().filter(|v| *v > 0)
}
pub(super) fn route(path: &str) -> Option<Route> {
    let mut parts = path.strip_prefix("/observer/api/clan/")?.split('/');
    let clan = positive(parts.next()?)?;
    let (id, change) = match (parts.next()?, parts.next(), parts.next()) {
        ("craft-preview", None, None) => (None, None),
        ("orders", None, None) => (None, Some(Change::Create)),
        ("orders", Some(id), verb) => (
            Some(positive(id)?),
            Some(match verb {
                None => Change::Edit,
                Some("pause") => Change::Pause,
                Some("resume") => Change::Resume,
                Some("cancel") => Change::Cancel,
                Some("replan") => Change::Replan,
                _ => return None,
            }),
        ),
        _ => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(Route { clan, id, change })
}

fn local(req: &Request) -> bool {
    let Some(ConnectInfo(peer)) = req.extensions().get::<ConnectInfo<SocketAddr>>() else {
        return false;
    };
    let h = req.headers();
    if !peer.ip().is_loopback()
        || [
            "forwarded",
            "x-forwarded-for",
            "x-forwarded-host",
            "x-real-ip",
        ]
        .iter()
        .any(|name| h.contains_key(*name))
    {
        return false;
    }
    let Some(host) = h.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(authority) = host.parse::<axum::http::uri::Authority>() else {
        return false;
    };
    let name = authority.host().trim_matches(['[', ']']);
    if !name.eq_ignore_ascii_case("localhost")
        && !name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    {
        return false;
    }
    if let Some(origin) = h.get(header::ORIGIN)
        && origin.to_str().ok().and_then(|s| s.strip_prefix("http://")) != Some(host)
    {
        return false;
    }
    h.get("sec-fetch-site")
        .is_none_or(|v| v == "same-origin" || v == "none")
}

pub(super) async fn handle(shared: &ObserverShared, route: Route, req: Request) -> Response {
    let edit = route.change == Some(Change::Edit);
    if req.method() != if edit { Method::PATCH } else { Method::POST } {
        return empty_response(
            StatusCode::METHOD_NOT_ALLOWED,
            Some(if edit { "PATCH" } else { "POST" }),
        );
    }
    if !local(&req) {
        return error_json(StatusCode::FORBIDDEN, "Local Observer control required");
    }
    if !req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
    {
        return error_json(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Expected application/json",
        );
    }
    if !shared
        .publisher_attached
        .load(std::sync::atomic::Ordering::Acquire)
        || !shared.perf.read().is_ok_and(|v| v.1)
    {
        return error_json(StatusCode::SERVICE_UNAVAILABLE, "Bot population is offline");
    }
    let bytes = match tokio::time::timeout(
        Duration::from_secs(4),
        axum::body::to_bytes(req.into_body(), 32768),
    )
    .await
    {
        Ok(Ok(body)) => body,
        Ok(Err(_)) => {
            return error_json(
                StatusCode::PAYLOAD_TOO_LARGE,
                "Order body exceeds 32768 bytes",
            );
        }
        Err(_) => return error_json(StatusCode::REQUEST_TIMEOUT, "Request timed out"),
    };
    let Ok(body @ Value::Object(_)) = serde_json::from_slice::<Value>(&bytes) else {
        return error_json(StatusCode::BAD_REQUEST, "Expected JSON object");
    };
    let Some(reply) = shared.orders.submit(Command {
        clan: route.clan,
        id: route.id,
        change: route.change,
        body,
    }) else {
        return error_json(
            StatusCode::TOO_MANY_REQUESTS,
            "The clan order queue is full",
        );
    };
    let Ok(Ok(result)) = tokio::time::timeout(Duration::from_secs(5), reply).await else {
        return error_json(
            StatusCode::SERVICE_UNAVAILABLE,
            "Refresh the clan to check the order",
        );
    };
    let status = if result["ok"] == true {
        StatusCode::OK
    } else {
        match result["code"].as_str() {
            Some("target_not_player_managed" | "clan_order_revision_conflict") => {
                StatusCode::CONFLICT
            }
            Some("clan_order_not_active") => StatusCode::NOT_FOUND,
            Some("clan_order_busy") => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::BAD_REQUEST,
        }
    };
    json_response(status, &result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(ip: &str, host: &str) -> Request {
        let mut r = Request::builder()
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        r.extensions_mut()
            .insert(ConnectInfo(ip.parse::<SocketAddr>().unwrap()));
        r
    }
    #[test]
    fn clan_commands_accept_local_same_origin_json_clients_only() {
        let mut r = request("127.0.0.1:53000", "127.0.0.1:8088");
        assert!(local(&r));
        r.headers_mut()
            .insert(header::ORIGIN, "http://127.0.0.1:8088".parse().unwrap());
        assert!(local(&r));
        r.headers_mut()
            .insert(header::ORIGIN, "http://127.0.0.1:8090".parse().unwrap());
        assert!(!local(&r));
        assert!(local(&request("[::1]:45000", "[::1]:8088")));
        assert!(!local(&request("192.0.2.3:49000", "localhost")));
        assert!(!local(&request("127.0.0.1:44000", "elsewhere.test")));
        let mut r = request("127.0.0.1:47000", "localhost");
        r.headers_mut()
            .insert("x-forwarded-for", "192.0.2.3".parse().unwrap());
        assert!(!local(&r));
        assert!(
            route("/observer/api/clan/1/orders/2/pause").unwrap().change == Some(Change::Pause)
        );
        assert!(route("/observer/api/clan/1/orders/2/edit").is_none());
        assert!(route("/observer/api/clan/3/orders/4/resume/5").is_none());
    }
}
