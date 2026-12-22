//! `/observer/api/perf` snapshot validation and isolated HTTP/1.1 perf probe.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::server_harness::ServerHarness;

/// Extracted tick/bot metrics from `/observer/api/perf`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfMetrics {
    pub tick_count: Option<i64>,
    pub avg_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub bots_count: Option<i64>,
    pub slow_ticks: Option<i64>,
    pub tick_hz: Option<i64>,
    pub bots_enabled: Option<bool>,
}

/// Result of validating a `/observer/api/perf` JSON snapshot.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PerfValidation {
    pub ok: bool,
    pub errors: Vec<String>,
    pub metrics: Option<PerfMetrics>,
}

/// Live perf probe outcome reported under Pillar 3.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LivePerfResult {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub errors: Vec<String>,
    pub metrics: Option<PerfMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observe_ms: Option<u64>,
}

fn as_strict_i64(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
}

fn as_finite_f64(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

/// Validates a `/observer/api/perf` snapshot from a 0-bot server.
pub fn validate_perf_snapshot(snapshot: &Value) -> PerfValidation {
    let Some(obj) = snapshot.as_object() else {
        return PerfValidation {
            ok: false,
            errors: vec!["perf snapshot must be an object".to_string()],
            metrics: None,
        };
    };
    let Some(subsystems) = obj.get("subsystems").and_then(Value::as_object) else {
        return PerfValidation {
            ok: false,
            errors: vec!["perf snapshot missing subsystems object".to_string()],
            metrics: None,
        };
    };

    let mut errors = Vec::new();
    match obj.get("botsEnabled").and_then(Value::as_bool) {
        Some(false) => {}
        Some(true) => {
            errors.push("botsEnabled must be boolean false in Layer 1 probe, got true".to_string());
        }
        None => {
            let got = obj
                .get("botsEnabled")
                .map_or_else(|| "undefined".to_string(), ToString::to_string);
            errors.push(format!(
                "botsEnabled must be boolean false in Layer 1 probe, got {got}"
            ));
        }
    }

    let bots = subsystems.get("bots").and_then(Value::as_object);
    let bots_count = bots.and_then(|b| b.get("count")).and_then(as_strict_i64);
    match bots_count {
        None => errors.push("subsystems.bots.count must be an integer".to_string()),
        Some(0) => {}
        Some(n) => errors.push(format!(
            "subsystems.bots.count must be 0 in Layer 1 probe, got {n}"
        )),
    }

    let tick_total = subsystems.get("tick_total").and_then(Value::as_object);
    let tick_count = tick_total
        .and_then(|t| t.get("count"))
        .and_then(as_strict_i64);
    match tick_count {
        None => errors.push("subsystems.tick_total.count must be an integer".to_string()),
        Some(n) if n <= 0 => {
            errors.push(format!("subsystems.tick_total.count must be > 0, got {n}"));
        }
        Some(_) => {}
    }

    for field in ["avg_ms", "p95_ms", "max_ms"] {
        let val = tick_total.and_then(|t| t.get(field));
        let num = val.and_then(as_finite_f64);
        match num {
            Some(n) if n >= 0.0 => {}
            _ => {
                let got = val.map_or_else(|| "undefined".to_string(), ToString::to_string);
                errors.push(format!(
                    "subsystems.tick_total.{field} must be a finite non-negative number, got {got}"
                ));
            }
        }
    }

    let metrics = PerfMetrics {
        tick_count,
        avg_ms: tick_total.and_then(|t| t.get("avg_ms")).and_then(as_finite_f64),
        p95_ms: tick_total.and_then(|t| t.get("p95_ms")).and_then(as_finite_f64),
        max_ms: tick_total.and_then(|t| t.get("max_ms")).and_then(as_finite_f64),
        bots_count,
        slow_ticks: obj.get("slowTicks").and_then(as_strict_i64),
        tick_hz: obj.get("tickHz").and_then(as_strict_i64),
        bots_enabled: obj.get("botsEnabled").and_then(Value::as_bool),
    };

    PerfValidation {
        ok: errors.is_empty(),
        errors,
        metrics: Some(metrics),
    }
}

const MAX_HTTP_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn decode_chunked_body(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let Some(rel_crlf) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Err("Malformed chunked response: missing chunk size CRLF".to_string());
        };
        let size_line = std::str::from_utf8(&raw[pos..pos + rel_crlf])
            .map_err(|e| format!("Invalid UTF-8 chunk size: {e}"))?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        if size_hex.is_empty() || size_hex.starts_with('+') || !size_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("Invalid chunk size '{size_hex}'"));
        }
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|e| format!("Invalid chunk size '{size_hex}': {e}"))?;
        pos = pos
            .checked_add(rel_crlf)
            .and_then(|p| p.checked_add(2))
            .ok_or_else(|| "Chunk offset overflow".to_string())?;
        if size == 0 {
            if raw.get(pos..pos.saturating_add(2)) != Some(b"\r\n") {
                return Err("Malformed chunked response: missing final CRLF terminator".to_string());
            }
            break;
        }
        let end = pos
            .checked_add(size)
            .ok_or_else(|| "Chunk size overflow".to_string())?;
        if end > raw.len() {
            return Err("Truncated chunked response body".to_string());
        }
        out.extend_from_slice(&raw[pos..end]);
        pos = end;
        let next_pos = pos
            .checked_add(2)
            .ok_or_else(|| "Chunk offset overflow".to_string())?;
        if raw.get(pos..next_pos) != Some(b"\r\n") {
            return Err("Malformed chunked response: missing trailing CRLF".to_string());
        }
        pos = next_pos;
    }
    Ok(out)
}

/// Parses a complete raw HTTP/1.1 response supporting `Content-Length`, chunked transfer, and EOF.
pub fn parse_http_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let Some(header_end) = find_header_end(raw) else {
        return Err("HTTP response missing header terminator".to_string());
    };
    let head = std::str::from_utf8(&raw[..header_end])
        .map_err(|e| format!("HTTP response headers are not valid UTF-8: {e}"))?;
    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "HTTP response missing status line".to_string())?;
    let mut parts = status_line.split_whitespace();
    let _version = parts.next();
    let code_str = parts
        .next()
        .ok_or_else(|| format!("Malformed HTTP status line: {status_line}"))?;
    let status_code = code_str
        .parse::<u16>()
        .map_err(|e| format!("Invalid HTTP status code '{code_str}': {e}"))?;

    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let lower_name = name.trim().to_ascii_lowercase();
        let val = value.trim();
        if lower_name == "content-length" {
            let parsed = val
                .parse::<usize>()
                .map_err(|e| format!("Invalid Content-Length '{val}': {e}"))?;
            content_length = Some(parsed);
        } else if lower_name == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked")
        {
            is_chunked = true;
        }
    }

    let body_raw = &raw[header_end + 4..];
    if is_chunked {
        let decoded = decode_chunked_body(body_raw)?;
        Ok((status_code, decoded))
    } else if let Some(len) = content_length {
        if body_raw.len() < len {
            return Err(format!(
                "Truncated HTTP body: expected {len} bytes, got {}",
                body_raw.len()
            ));
        }
        Ok((status_code, body_raw[..len].to_vec()))
    } else {
        Ok((status_code, body_raw.to_vec()))
    }
}

/// Executes a minimal HTTP/1.1 GET against `127.0.0.1:<port><path>` using pure `std::net`.
pub fn http_get_local(port: u16, path: &str, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("Failed to connect to {addr}: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Failed to send HTTP GET {path}: {e}"))?;
    let _ = stream.flush();

    let mut raw = Vec::new();
    let mut limited = stream.take((MAX_HTTP_RESPONSE_BYTES as u64) + 1);
    limited
        .read_to_end(&mut raw)
        .map_err(|e| format!("Failed to read HTTP response for {path}: {e}"))?;
    if raw.len() > MAX_HTTP_RESPONSE_BYTES {
        return Err(format!(
            "HTTP response for {path} exceeded {MAX_HTTP_RESPONSE_BYTES} bytes"
        ));
    }
    parse_http_response(&raw)
}

/// Spawns an isolated 0-bot server, observes for `observe_ms`, fetches `/observer/api/perf`, and validates it.
pub fn run_isolated_perf_probe(
    repo_root: &Path,
    binary_path: &Path,
    observe_ms: u64,
) -> LivePerfResult {
    let env = crate::checker::current_env_map();
    run_isolated_perf_probe_with_options(
        repo_root,
        binary_path,
        None,
        observe_ms,
        &env,
    )
}

/// Spawns an isolated 0-bot server with explicit `data_dir` and `env`, observes for `observe_ms`,
/// fetches `/observer/api/perf`, and validates it.
pub fn run_isolated_perf_probe_with_options(
    repo_root: &Path,
    binary_path: &Path,
    data_dir: Option<&Path>,
    observe_ms: u64,
    env: &std::collections::HashMap<String, String>,
) -> LivePerfResult {
    let opts = crate::server_harness::HarnessOptions {
        data_dir: data_dir.map(Path::to_path_buf),
        ..crate::server_harness::HarnessOptions::default()
    };
    let mut harness = match ServerHarness::spawn_custom(
        repo_root,
        binary_path,
        opts,
        Duration::from_secs(30),
        env,
    ) {
        Ok(h) => h,
        Err(err) => {
            return LivePerfResult {
                status: "FAIL".to_string(),
                reason: None,
                errors: vec![err],
                metrics: None,
                observe_ms: None,
            };
        }
    };

    thread::sleep(Duration::from_millis(observe_ms));
    let observer_port = harness.observer_port();
    let fetch_res = http_get_local(observer_port, "/observer/api/perf", Duration::from_secs(5));
    let log_tail = harness.log_tail();
    harness.shutdown();

    let (status_code, body) = match fetch_res {
        Ok(pair) => pair,
        Err(err) => {
            let msg = if log_tail.is_empty() {
                err
            } else {
                format!("{err} (server log tail: {log_tail})")
            };
            return LivePerfResult {
                status: "FAIL".to_string(),
                reason: None,
                errors: vec![msg],
                metrics: None,
                observe_ms: Some(observe_ms),
            };
        }
    };

    if !(200..300).contains(&status_code) {
        return LivePerfResult {
            status: "FAIL".to_string(),
            reason: None,
            errors: vec![format!(
                "GET /observer/api/perf returned HTTP {status_code}"
            )],
            metrics: None,
            observe_ms: Some(observe_ms),
        };
    }

    let payload = match serde_json::from_slice::<Value>(&body) {
        Ok(v) => v,
        Err(err) => {
            return LivePerfResult {
                status: "FAIL".to_string(),
                reason: None,
                errors: vec![format!("Invalid JSON from /observer/api/perf: {err}")],
                metrics: None,
                observe_ms: Some(observe_ms),
            };
        }
    };

    let validation = validate_perf_snapshot(&payload);
    LivePerfResult {
        status: if validation.ok { "PASS" } else { "FAIL" }.to_string(),
        reason: None,
        errors: validation.errors,
        metrics: validation.metrics,
        observe_ms: Some(observe_ms),
    }
}
