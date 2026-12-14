//! Thin, `worker_threads`-safe Node-API bindings for `l2-net-tokio` async TCP server
//! and `l2-c4-protocol::framing::TcpStreamFramer`.
//!
//! Zero global mutable state, `#![forbid(unsafe_code)]` inherited from `l2-napi`,
//! strict boundary validation (zero panics across FFI), and explicit `close()` cleanup
//! so Node's event loop releases cleanly when a server shuts down.

use std::sync::Arc;

use l2_c4_protocol::framing::TcpStreamFramer;
use l2_net_tokio::{NetEvent, TcpServerHandle};
use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ErrorStrategy, ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive::napi;

/// Max IEEE-754 safe integer (`2^53 - 1`) for JS connection IDs.
const MAX_SAFE_CONN_ID: f64 = 9_007_199_254_740_991.0;

pub const EVENT_OPEN: u32 = 1;
pub const EVENT_PACKET: u32 = 2;
pub const EVENT_INVALID_FRAME: u32 = 3;
pub const EVENT_ERROR: u32 = 4;
pub const EVENT_CLOSE: u32 = 5;
pub const EVENT_EOF: u32 = 6;

type NetCallbackArgs = (u32, f64, String, u32, Buffer);

fn validate_conn_id(conn_id: f64) -> Result<u64> {
    if !conn_id.is_finite() || conn_id < 1.0 || conn_id > MAX_SAFE_CONN_ID || conn_id.fract() != 0.0
    {
        return Err(Error::new(
            Status::InvalidArg,
            "conn_id must be a positive safe integer",
        ));
    }
    Ok(conn_id as u64)
}

fn validate_port(port: f64) -> Result<u16> {
    if !port.is_finite() || port < 0.0 || port > f64::from(u16::MAX) || port.fract() != 0.0 {
        return Err(Error::new(
            Status::InvalidArg,
            format!("port must be an integer in 0..=65535 (got {port})"),
        ));
    }
    Ok(port as u16)
}

#[napi(object)]
pub struct FramerPushResult {
    pub frames: Vec<Buffer>,
    pub invalid_size: Option<u32>,
}

/// Stateful incremental 2-byte LE TCP packet framer backed by `l2-c4-protocol`.
#[napi]
pub struct NativeTcpFramer {
    inner: TcpStreamFramer,
}

#[napi]
impl NativeTcpFramer {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: TcpStreamFramer::new(),
        }
    }

    #[napi]
    pub fn push(&mut self, chunk: Buffer) -> FramerPushResult {
        let mut frames = Vec::new();
        let invalid_size = match self.inner.push_chunk(chunk.as_ref(), &mut frames) {
            Ok(()) => None,
            Err(bad) => Some(u32::from(bad)),
        };
        FramerPushResult {
            frames: frames.into_iter().map(Buffer::from).collect(),
            invalid_size,
        }
    }

    #[napi]
    pub fn pending_bytes(&self) -> u32 {
        self.inner.pending_bytes().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }
}

impl Default for NativeTcpFramer {
    fn default() -> Self {
        Self::new()
    }
}

/// Pure-safe `tokio` async TCP server exposed to Node via `ThreadsafeFunction`.
#[napi]
pub struct NativeTcpServer {
    server: Option<TcpServerHandle>,
    tsfn: Option<ThreadsafeFunction<NetCallbackArgs, ErrorStrategy::Fatal>>,
    local_port: u32,
}

#[napi]
impl NativeTcpServer {
    #[napi(factory)]
    pub fn bind(
        hostname: String,
        port: f64,
        callback: ThreadsafeFunction<NetCallbackArgs, ErrorStrategy::Fatal>,
    ) -> Result<Self> {
        let bind_port = validate_port(port)?;

        let sink_tsfn = callback.clone();
        let sink = Arc::new(move |ev: NetEvent| {
            let args: NetCallbackArgs = match ev {
                NetEvent::Open {
                    conn_id,
                    remote_addr,
                    remote_port,
                } => (
                    EVENT_OPEN,
                    conn_id as f64,
                    remote_addr,
                    u32::from(remote_port),
                    Buffer::from(Vec::new()),
                ),
                NetEvent::Packet { conn_id, frame } => (
                    EVENT_PACKET,
                    conn_id as f64,
                    String::new(),
                    0,
                    Buffer::from(frame),
                ),
                NetEvent::InvalidFrame { conn_id, bad_size } => (
                    EVENT_INVALID_FRAME,
                    conn_id as f64,
                    String::new(),
                    u32::from(bad_size),
                    Buffer::from(Vec::new()),
                ),
                NetEvent::Error { conn_id, message } => (
                    EVENT_ERROR,
                    conn_id as f64,
                    message,
                    0,
                    Buffer::from(Vec::new()),
                ),
                NetEvent::Close { conn_id } => (
                    EVENT_CLOSE,
                    conn_id as f64,
                    String::new(),
                    0,
                    Buffer::from(Vec::new()),
                ),
                NetEvent::PeerEof { conn_id } => (
                    EVENT_EOF,
                    conn_id as f64,
                    String::new(),
                    0,
                    Buffer::from(Vec::new()),
                ),
            };
            let _ = sink_tsfn.call(args, ThreadsafeFunctionCallMode::NonBlocking);
        });

        let handle = TcpServerHandle::bind(&hostname, bind_port, sink).map_err(|err| {
            Error::from_reason(format!("TCP bind {hostname}:{bind_port} failed: {err}"))
        })?;
        let local_port = u32::from(handle.local_port());

        Ok(Self {
            server: Some(handle),
            tsfn: Some(callback),
            local_port,
        })
    }

    #[napi]
    pub fn port(&self) -> u32 {
        self.local_port
    }

    #[napi]
    pub fn connection_count(&self) -> u32 {
        self.server
            .as_ref()
            .map_or(0, TcpServerHandle::connection_count)
            .min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn send(&self, conn_id: f64, data: Buffer) -> Result<bool> {
        let id = validate_conn_id(conn_id)?;
        let Some(server) = self.server.as_ref() else {
            return Ok(false);
        };
        Ok(server.send(id, data.as_ref().to_vec()))
    }

    #[napi]
    pub fn end(&self, conn_id: f64, final_data: Option<Buffer>) -> Result<bool> {
        let id = validate_conn_id(conn_id)?;
        let Some(server) = self.server.as_ref() else {
            return Ok(false);
        };
        let bytes = final_data.map(|b| b.as_ref().to_vec());
        Ok(server.end_connection(id, bytes))
    }

    #[napi]
    pub fn close_connection(&self, conn_id: f64) -> Result<bool> {
        let id = validate_conn_id(conn_id)?;
        let Some(server) = self.server.as_ref() else {
            return Ok(false);
        };
        Ok(server.close_connection(id))
    }

    #[napi]
    pub fn unref(&mut self, env: Env) -> Result<()> {
        if let Some(tsfn) = self.tsfn.as_mut() {
            tsfn.unref(&env)?;
        }
        Ok(())
    }

    #[napi]
    pub fn refer(&mut self, env: Env) -> Result<()> {
        if let Some(tsfn) = self.tsfn.as_mut() {
            tsfn.refer(&env)?;
        }
        Ok(())
    }

    #[napi]
    pub fn close(&mut self, env: Env) {
        if let Some(mut srv) = self.server.take() {
            srv.close();
        }
        if let Some(mut tsfn) = self.tsfn.take() {
            let _ = tsfn.unref(&env);
        }
    }
}
