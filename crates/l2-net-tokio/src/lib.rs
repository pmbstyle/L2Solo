#![forbid(unsafe_code)]

//! Pure-safe `tokio` async TCP server transport for L2Solo AuthenticationServer and GameServer.
//!
//! Features:
//! - Dedicated multi-threaded `tokio` runtime (`2` worker threads, `TCP_NODELAY`) isolated from JS.
//! - Stateful `l2_c4_protocol::framing::TcpStreamFramer` framing per socket (zero `Buffer.concat`
//!   reallocation churn, exact 2-byte LE unsigned length header `2..=65535`).
//! - Bounded per-connection outbound queue (`OUTBOUND_CHANNEL_CAPACITY = 4096`,
//!   `MAX_QUEUED_BYTES = 16 MiB`) protecting server memory against slow or stalled peers while
//!   absorbing `EnterWorld` visibility bursts cleanly.
//! - Strict FIFO per-connection lifecycle ordering (`Open` -> `Packet`* / `InvalidFrame` /
//!   `PeerEof` -> `Close` once), cancel-safe bounded graceful drain (`GRACEFUL_DRAIN_TIMEOUT`)
//!   covering all pending writes ahead of `end_connection`, and immediate `close_connection` /
//!   `close`.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use l2_c4_protocol::framing::TcpStreamFramer;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// Max queued outbound write commands per connection (absorbs busy-town `EnterWorld` bursts).
pub const OUTBOUND_CHANNEL_CAPACITY: usize = 4096;
/// Max queued outbound bytes per connection before disconnecting a stalled peer.
pub const MAX_QUEUED_BYTES: usize = 16 * 1024 * 1024;
/// Read buffer size per TCP socket read syscall.
const READ_BUF_SIZE: usize = 16 * 1024;
/// Maximum slice per single socket write syscall (matches max L2 frame size and prevents
/// Windows AFD from absorbing an entire multi-MiB buffer into non-paged kernel memory on
/// the first send, bypassing bounded graceful-drain timeouts).
const WRITE_CHUNK_SIZE: usize = 64 * 1024;
/// Upper bound on graceful write-half drain once `end_connection` is requested.
pub const GRACEFUL_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            return;
        }
    }
}

async fn wait_drain_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(dl) => tokio::time::sleep_until(dl).await,
        None => std::future::pending::<()>().await,
    }
}

async fn wait_ending_armed(armed: bool, rx: &mut watch::Receiver<bool>) {
    if armed {
        std::future::pending::<()>().await;
    } else {
        wait_cancelled(rx).await;
    }
}

enum WriteOutcome {
    Done,
    Cancelled,
    TimedOut,
    IoErr(io::Error),
}

/// Cancel-safe write loop that preserves exact written byte offsets if graceful drain becomes
/// armed mid-flight, and enforces a single shared `drain_deadline` across all pending writes.
async fn write_all_cancellable<W: AsyncWrite + Unpin>(
    write_half: &mut W,
    buf: &[u8],
    force_cancel_rx: &mut watch::Receiver<bool>,
    shutdown_rx: &mut watch::Receiver<bool>,
    ending_rx: &mut watch::Receiver<bool>,
    drain_deadline: &mut Option<Instant>,
    drain_timeout: Duration,
) -> WriteOutcome {
    let mut written = 0usize;
    while written < buf.len() {
        if drain_deadline.is_none() && *ending_rx.borrow() {
            *drain_deadline = Some(Instant::now() + drain_timeout);
        }
        let armed = drain_deadline.is_some();
        tokio::select! {
            biased;
            _ = wait_cancelled(force_cancel_rx) => return WriteOutcome::Cancelled,
            _ = wait_cancelled(shutdown_rx) => return WriteOutcome::Cancelled,
            _ = wait_drain_deadline(*drain_deadline) => return WriteOutcome::TimedOut,
            _ = wait_ending_armed(armed, ending_rx) => {
                if drain_deadline.is_none() {
                    *drain_deadline = Some(Instant::now() + drain_timeout);
                }
            }
            res = write_half.write(&buf[written..(written + WRITE_CHUNK_SIZE).min(buf.len())]) => match res {
                Ok(0) => {
                    return WriteOutcome::IoErr(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write whole buffer",
                    ));
                }
                Ok(n) => {
                    written += n;
                }
                Err(err) => return WriteOutcome::IoErr(err),
            },
        }
    }
    WriteOutcome::Done
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetEvent {
    Open {
        conn_id: u64,
        remote_addr: String,
        remote_port: u16,
    },
    Packet {
        conn_id: u64,
        frame: Vec<u8>,
    },
    InvalidFrame {
        conn_id: u64,
        bad_size: u16,
    },
    Error {
        conn_id: u64,
        message: String,
    },
    Close {
        conn_id: u64,
    },
    /// Peer closed its write side (TCP FIN). Emitted in strict FIFO order after all preceding
    /// `Open` and `Packet` events so the consumer can enqueue synchronous replies before ending
    /// the write half.
    PeerEof {
        conn_id: u64,
    },
}

pub type EventSink = Arc<dyn Fn(NetEvent) + Send + Sync + 'static>;

enum WriteCmd {
    Data(Vec<u8>),
    End(Option<Vec<u8>>),
}

struct ConnHandle {
    write_tx: mpsc::Sender<WriteCmd>,
    force_cancel_tx: watch::Sender<bool>,
    read_cancel_tx: watch::Sender<bool>,
    ending_tx: watch::Sender<bool>,
    queued_bytes: Arc<AtomicUsize>,
    ending: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
}

impl ConnHandle {
    fn try_enqueue_data(&self, data: Vec<u8>) -> bool {
        if self.ending.load(Ordering::Acquire) || self.closed.load(Ordering::Acquire) {
            return false;
        }
        if data.is_empty() {
            return true;
        }
        let byte_len = data.len();
        let prev = self.queued_bytes.fetch_add(byte_len, Ordering::AcqRel);
        if prev.saturating_add(byte_len) > MAX_QUEUED_BYTES {
            self.queued_bytes.fetch_sub(byte_len, Ordering::AcqRel);
            self.force_close();
            return false;
        }
        match self.write_tx.try_send(WriteCmd::Data(data)) {
            Ok(()) => true,
            Err(_) => {
                self.queued_bytes.fetch_sub(byte_len, Ordering::AcqRel);
                self.force_close();
                false
            }
        }
    }

    fn try_enqueue_end(&self, final_data: Option<Vec<u8>>) -> bool {
        if self.closed.load(Ordering::Acquire) || self.ending.swap(true, Ordering::AcqRel) {
            return false;
        }
        let byte_len = final_data.as_ref().map_or(0, Vec::len);
        if byte_len > 0 {
            let prev = self.queued_bytes.fetch_add(byte_len, Ordering::AcqRel);
            if prev.saturating_add(byte_len) > MAX_QUEUED_BYTES {
                self.queued_bytes.fetch_sub(byte_len, Ordering::AcqRel);
                self.force_close();
                return false;
            }
        }
        match self.write_tx.try_send(WriteCmd::End(final_data)) {
            Ok(()) => {
                let _ = self.ending_tx.send(true);
                true
            }
            Err(_) => {
                if byte_len > 0 {
                    self.queued_bytes.fetch_sub(byte_len, Ordering::AcqRel);
                }
                self.force_close();
                false
            }
        }
    }

    fn force_close(&self) {
        self.ending.store(true, Ordering::Release);
        self.closed.store(true, Ordering::Release);
        let _ = self.ending_tx.send(true);
        let _ = self.force_cancel_tx.send(true);
        let _ = self.read_cancel_tx.send(true);
    }
}

fn finish_connection_task(
    conn_id: u64,
    remaining_tasks: &AtomicU8,
    connections: &Mutex<HashMap<u64, ConnHandle>>,
    sink: &EventSink,
) {
    if remaining_tasks.fetch_sub(1, Ordering::AcqRel) == 1 {
        if let Ok(mut map) = connections.lock() {
            map.remove(&conn_id);
        }
        (sink)(NetEvent::Close { conn_id });
    }
}

pub struct TcpServerHandle {
    local_port: u16,
    runtime: Option<Runtime>,
    shutdown_tx: watch::Sender<bool>,
    connections: Arc<Mutex<HashMap<u64, ConnHandle>>>,
}

impl TcpServerHandle {
    /// Binds a `tokio` TCP listener on `(hostname, port)` synchronously (returning the exact
    /// OS-assigned port when `port == 0`) and starts the async accept loop.
    pub fn bind(hostname: &str, port: u16, sink: EventSink) -> io::Result<Self> {
        Self::bind_with_drain_timeout(hostname, port, sink, GRACEFUL_DRAIN_TIMEOUT)
    }

    /// Binds a `tokio` TCP listener with a custom graceful-drain timeout for `end_connection`.
    pub fn bind_with_drain_timeout(
        hostname: &str,
        port: u16,
        sink: EventSink,
        drain_timeout: Duration,
    ) -> io::Result<Self> {
        Self::bind_inner(hostname, port, sink, drain_timeout, None)
    }

    #[cfg(test)]
    fn bind_with_drain_timeout_and_send_buf(
        hostname: &str,
        port: u16,
        sink: EventSink,
        drain_timeout: Duration,
        send_buf_size: u32,
    ) -> io::Result<Self> {
        Self::bind_inner(hostname, port, sink, drain_timeout, Some(send_buf_size))
    }

    fn bind_inner(
        hostname: &str,
        port: u16,
        sink: EventSink,
        drain_timeout: Duration,
        send_buf_size: Option<u32>,
    ) -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("l2-tokio-net")
            .enable_all()
            .build()?;

        let bind_host = if hostname.trim().is_empty() {
            "0.0.0.0"
        } else {
            hostname.trim()
        };

        let listener = runtime.block_on(async {
            if let Some(buf_size) = send_buf_size {
                let ip: std::net::IpAddr = bind_host
                    .parse()
                    .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
                let addr = std::net::SocketAddr::new(ip, port);
                let sock = match addr {
                    std::net::SocketAddr::V4(_) => tokio::net::TcpSocket::new_v4()?,
                    std::net::SocketAddr::V6(_) => tokio::net::TcpSocket::new_v6()?,
                };
                sock.set_send_buffer_size(buf_size)?;
                sock.bind(addr)?;
                sock.listen(128)
            } else {
                TcpListener::bind((bind_host, port)).await
            }
        })?;
        let local_port = listener.local_addr()?.port();

        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let connections: Arc<Mutex<HashMap<u64, ConnHandle>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let next_conn_id = Arc::new(AtomicU64::new(1));

        let accept_conns = Arc::clone(&connections);
        let accept_sink = Arc::clone(&sink);
        let accept_shutdown = shutdown_tx.clone();

        runtime.spawn(async move {
            loop {
                let accepted = tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut shutdown_rx) => break,
                    res = listener.accept() => res,
                };

                if *shutdown_rx.borrow() {
                    break;
                }

                let (stream, peer_addr) = match accepted {
                    Ok(pair) => pair,
                    Err(_) => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        continue;
                    }
                };

                let _ = stream.set_nodelay(true);
                let conn_id = next_conn_id.fetch_add(1, Ordering::Relaxed);
                let remote_addr = peer_addr.ip().to_string();
                let remote_port = peer_addr.port();

                let (mut read_half, mut write_half) = stream.into_split();
                let (write_tx, mut write_rx) = mpsc::channel::<WriteCmd>(OUTBOUND_CHANNEL_CAPACITY);
                let (force_cancel_tx, mut force_cancel_rx_write) = watch::channel(false);
                let mut force_cancel_rx_read = force_cancel_tx.subscribe();
                let (read_cancel_tx, mut read_cancel_rx) = watch::channel(false);
                let (ending_tx, mut ending_rx_write) = watch::channel(false);
                let queued_bytes = Arc::new(AtomicUsize::new(0));
                let ending_flag = Arc::new(AtomicBool::new(false));
                let closed_flag = Arc::new(AtomicBool::new(false));
                let remaining_tasks = Arc::new(AtomicU8::new(2));

                let handle = ConnHandle {
                    write_tx,
                    force_cancel_tx: force_cancel_tx.clone(),
                    read_cancel_tx: read_cancel_tx.clone(),
                    ending_tx,
                    queued_bytes: Arc::clone(&queued_bytes),
                    ending: Arc::clone(&ending_flag),
                    closed: Arc::clone(&closed_flag),
                };

                // 1. Register connection BEFORE emitting Open so synchronous send/end/close
                //    inside the JS Open callback always finds the connection handle.
                if let Ok(mut map) = accept_conns.lock() {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    map.insert(conn_id, handle);
                }

                // 2. Emit Open strictly BEFORE spawning reader or writer tasks so Open always
                //    precedes any Packet, InvalidFrame, PeerEof, Error, or Close on the FIFO sink.
                (accept_sink)(NetEvent::Open {
                    conn_id,
                    remote_addr,
                    remote_port,
                });

                // 3. Spawn writer task (drains queued Data/End writes sequentially with bounded
                //    graceful drain once `end_connection` is invoked).
                let w_queued = Arc::clone(&queued_bytes);
                let w_ending = Arc::clone(&ending_flag);
                let w_closed = Arc::clone(&closed_flag);
                let w_force_cancel = force_cancel_tx.clone();
                let w_read_cancel = read_cancel_tx.clone();
                let w_conns = Arc::clone(&accept_conns);
                let w_sink = Arc::clone(&accept_sink);
                let w_remaining = Arc::clone(&remaining_tasks);
                let mut w_shutdown = accept_shutdown.subscribe();
                tokio::spawn(async move {
                    let mut drain_deadline: Option<Instant> = None;

                    loop {
                        if drain_deadline.is_none() && *ending_rx_write.borrow() {
                            drain_deadline = Some(Instant::now() + drain_timeout);
                        }
                        let armed = drain_deadline.is_some();
                        let cmd = tokio::select! {
                            biased;
                            _ = wait_cancelled(&mut force_cancel_rx_write) => break,
                            _ = wait_cancelled(&mut w_shutdown) => break,
                            _ = wait_drain_deadline(drain_deadline) => {
                                w_ending.store(true, Ordering::Release);
                                if !w_closed.swap(true, Ordering::AcqRel) {
                                    (w_sink)(NetEvent::Error {
                                        conn_id,
                                        message: "graceful drain timed out".to_string(),
                                    });
                                }
                                let _ = w_force_cancel.send(true);
                                let _ = w_read_cancel.send(true);
                                break;
                            }
                            _ = wait_ending_armed(armed, &mut ending_rx_write) => {
                                if drain_deadline.is_none() {
                                    drain_deadline = Some(Instant::now() + drain_timeout);
                                }
                                continue;
                            }
                            maybe_cmd = write_rx.recv() => match maybe_cmd {
                                Some(c) => c,
                                None => break,
                            }
                        };

                        match cmd {
                            WriteCmd::Data(buf) => {
                                let len = buf.len();
                                let outcome = write_all_cancellable(
                                    &mut write_half,
                                    &buf,
                                    &mut force_cancel_rx_write,
                                    &mut w_shutdown,
                                    &mut ending_rx_write,
                                    &mut drain_deadline,
                                    drain_timeout,
                                )
                                .await;
                                w_queued.fetch_sub(len, Ordering::AcqRel);
                                match outcome {
                                    WriteOutcome::Done => {}
                                    WriteOutcome::Cancelled => break,
                                    WriteOutcome::TimedOut => {
                                        w_ending.store(true, Ordering::Release);
                                        if !w_closed.swap(true, Ordering::AcqRel) {
                                            (w_sink)(NetEvent::Error {
                                                conn_id,
                                                message: "graceful drain timed out".to_string(),
                                            });
                                        }
                                        let _ = w_force_cancel.send(true);
                                        let _ = w_read_cancel.send(true);
                                        break;
                                    }
                                    WriteOutcome::IoErr(err) => {
                                        w_ending.store(true, Ordering::Release);
                                        if !w_closed.swap(true, Ordering::AcqRel) {
                                            (w_sink)(NetEvent::Error {
                                                conn_id,
                                                message: err.to_string(),
                                            });
                                        }
                                        let _ = w_force_cancel.send(true);
                                        let _ = w_read_cancel.send(true);
                                        break;
                                    }
                                }
                            }
                            WriteCmd::End(opt_buf) => {
                                if drain_deadline.is_none() {
                                    drain_deadline = Some(Instant::now() + drain_timeout);
                                }
                                if let Some(buf) = opt_buf {
                                    let len = buf.len();
                                    let outcome = write_all_cancellable(
                                        &mut write_half,
                                        &buf,
                                        &mut force_cancel_rx_write,
                                        &mut w_shutdown,
                                        &mut ending_rx_write,
                                        &mut drain_deadline,
                                        drain_timeout,
                                    )
                                    .await;
                                    w_queued.fetch_sub(len, Ordering::AcqRel);
                                    match outcome {
                                        WriteOutcome::Done => {}
                                        WriteOutcome::Cancelled => break,
                                        WriteOutcome::TimedOut => {
                                            if !w_closed.swap(true, Ordering::AcqRel) {
                                                (w_sink)(NetEvent::Error {
                                                    conn_id,
                                                    message: "graceful drain timed out".to_string(),
                                                });
                                            }
                                            let _ = w_force_cancel.send(true);
                                            let _ = w_read_cancel.send(true);
                                            break;
                                        }
                                        WriteOutcome::IoErr(err) => {
                                            if !w_closed.swap(true, Ordering::AcqRel) {
                                                (w_sink)(NetEvent::Error {
                                                    conn_id,
                                                    message: err.to_string(),
                                                });
                                            }
                                            let _ = w_force_cancel.send(true);
                                            let _ = w_read_cancel.send(true);
                                            break;
                                        }
                                    }
                                }
                                tokio::select! {
                                    biased;
                                    _ = wait_cancelled(&mut force_cancel_rx_write) => {}
                                    _ = wait_cancelled(&mut w_shutdown) => {}
                                    _ = wait_drain_deadline(drain_deadline) => {
                                        if !w_closed.swap(true, Ordering::AcqRel) {
                                            (w_sink)(NetEvent::Error {
                                                conn_id,
                                                message: "graceful drain timed out".to_string(),
                                            });
                                        }
                                        let _ = w_force_cancel.send(true);
                                    }
                                    _ = async {
                                        let _ = write_half.flush().await;
                                        let _ = write_half.shutdown().await;
                                    } => {
                                        w_closed.store(true, Ordering::Release);
                                    }
                                }
                                let _ = w_read_cancel.send(true);
                                break;
                            }
                        }
                    }

                    finish_connection_task(conn_id, &w_remaining, &w_conns, &w_sink);
                });

                // 4. Spawn reader task (reads chunks, splits L2 2-byte LE frames, emits FIFO
                //    PeerEof on clean TCP FIN without racing ahead of queued Open/Packet events).
                let r_conns = Arc::clone(&accept_conns);
                let r_sink = Arc::clone(&accept_sink);
                let r_ending = Arc::clone(&ending_flag);
                let r_closed = Arc::clone(&closed_flag);
                let r_remaining = Arc::clone(&remaining_tasks);
                let r_force_cancel = force_cancel_tx;
                let r_read_cancel = read_cancel_tx;
                let mut r_shutdown = accept_shutdown.subscribe();

                tokio::spawn(async move {
                    let mut framer = TcpStreamFramer::new();
                    let mut frames: Vec<Vec<u8>> = Vec::new();
                    let mut buf = vec![0u8; READ_BUF_SIZE];

                    loop {
                        if r_closed.load(Ordering::Acquire) {
                            break;
                        }
                        let read_res = tokio::select! {
                            biased;
                            _ = wait_cancelled(&mut force_cancel_rx_read) => break,
                            _ = wait_cancelled(&mut read_cancel_rx) => break,
                            _ = wait_cancelled(&mut r_shutdown) => break,
                            res = read_half.read(&mut buf) => res,
                        };

                        match read_res {
                            Ok(0) => {
                                if !r_closed.load(Ordering::Acquire) {
                                    (r_sink)(NetEvent::PeerEof { conn_id });
                                }
                                break;
                            }
                            Ok(n) => {
                                if r_ending.load(Ordering::Acquire)
                                    || r_closed.load(Ordering::Acquire)
                                {
                                    continue;
                                }
                                frames.clear();
                                let push_res = framer.push_chunk(&buf[..n], &mut frames);
                                for frame in frames.drain(..) {
                                    if r_ending.load(Ordering::Acquire)
                                        || r_closed.load(Ordering::Acquire)
                                    {
                                        break;
                                    }
                                    (r_sink)(NetEvent::Packet { conn_id, frame });
                                }
                                if let Err(bad_size) = push_res {
                                    if !r_ending.load(Ordering::Acquire)
                                        && !r_closed.load(Ordering::Acquire)
                                    {
                                        r_ending.store(true, Ordering::Release);
                                        r_closed.store(true, Ordering::Release);
                                        let _ = r_force_cancel.send(true);
                                        let _ = r_read_cancel.send(true);
                                        (r_sink)(NetEvent::InvalidFrame { conn_id, bad_size });
                                    }
                                    break;
                                }
                            }
                            Err(err) => {
                                r_ending.store(true, Ordering::Release);
                                if !r_closed.swap(true, Ordering::AcqRel) {
                                    (r_sink)(NetEvent::Error {
                                        conn_id,
                                        message: err.to_string(),
                                    });
                                }
                                let _ = r_force_cancel.send(true);
                                let _ = r_read_cancel.send(true);
                                break;
                            }
                        }
                    }

                    finish_connection_task(conn_id, &r_remaining, &r_conns, &r_sink);
                });
            }
        });

        Ok(Self {
            local_port,
            runtime: Some(runtime),
            shutdown_tx,
            connections,
        })
    }

    pub fn local_port(&self) -> u16 {
        self.local_port
    }

    pub fn connection_count(&self) -> usize {
        self.connections.lock().map(|m| m.len()).unwrap_or(0)
    }

    pub fn send(&self, conn_id: u64, data: Vec<u8>) -> bool {
        let guard = match self.connections.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        let Some(handle) = guard.get(&conn_id) else {
            return false;
        };
        handle.try_enqueue_data(data)
    }

    pub fn end_connection(&self, conn_id: u64, final_data: Option<Vec<u8>>) -> bool {
        let guard = match self.connections.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        let Some(handle) = guard.get(&conn_id) else {
            return false;
        };
        handle.try_enqueue_end(final_data)
    }

    pub fn close_connection(&self, conn_id: u64) -> bool {
        let handle = match self.connections.lock() {
            Ok(mut map) => map.remove(&conn_id),
            Err(_) => None,
        };
        if let Some(h) = handle {
            h.force_close();
            true
        } else {
            false
        }
    }

    pub fn close(&mut self) {
        let _ = self.shutdown_tx.send(true);
        if let Ok(mut map) = self.connections.lock() {
            for (_, h) in map.drain() {
                h.force_close();
            }
        }
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_timeout(Duration::from_millis(500));
        }
    }
}

impl Drop for TcpServerHandle {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn make_frame(payload: &[u8]) -> Vec<u8> {
        let len = (payload.len() + 2) as u16;
        let mut out = Vec::with_capacity(len as usize);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn tokio_server_handles_split_coalesced_large_invalid_and_end() {
        let events: Arc<Mutex<Vec<NetEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let ev_sink = Arc::clone(&events);
        let mut server = TcpServerHandle::bind(
            "127.0.0.1",
            0,
            Arc::new(move |ev| {
                ev_sink.lock().unwrap().push(ev);
            }),
        )
        .unwrap();
        let port = server.local_port();
        assert!(port > 0);

        // Client 1: split + coalesced + 40,000 B frame + graceful end_connection.
        let mut c1 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c1.set_nodelay(true).unwrap();
        let f1 = make_frame(&[0x01, 0xaa, 0xbb]);
        let f2 = make_frame(&vec![0x38; 40_000]);
        let mut combined = Vec::new();
        combined.extend_from_slice(&f1);
        combined.extend_from_slice(&f2);
        c1.write_all(&combined[..3]).unwrap();
        std::thread::sleep(Duration::from_millis(15));
        c1.write_all(&combined[3..]).unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let conn1_id = loop {
            let list = events.lock().unwrap();
            let pkts: Vec<_> = list
                .iter()
                .filter_map(|e| match e {
                    NetEvent::Packet { conn_id, frame } => Some((*conn_id, frame.len())),
                    _ => None,
                })
                .collect();
            if pkts.len() == 2 {
                assert_eq!(pkts[0].1, f1.len());
                assert_eq!(pkts[1].1, f2.len());
                break pkts[0].0;
            }
            drop(list);
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for frames"
            );
            std::thread::sleep(Duration::from_millis(10));
        };

        // Queued write + graceful end with trailing bytes must arrive intact in order.
        assert!(server.send(conn1_id, b"prefix:".to_vec()));
        assert!(server.end_connection(conn1_id, Some(b"player-admitted".to_vec())));
        // Subsequent sends after end_connection must be rejected cleanly.
        assert!(!server.send(conn1_id, b"ignored".to_vec()));

        let mut reply = Vec::new();
        c1.read_to_end(&mut reply).unwrap();
        assert_eq!(reply, b"prefix:player-admitted");

        // Client 2: valid frame immediately followed by invalid size (< 2) in one write.
        let mut c2 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut coalesced_bad = make_frame(&[0x09, 0x42]);
        coalesced_bad.extend_from_slice(&[0x01, 0x00, 0xff]);
        c2.write_all(&coalesced_bad).unwrap();
        let deadline2 = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let list = events.lock().unwrap();
            let saw_bad = list
                .iter()
                .any(|e| matches!(e, NetEvent::InvalidFrame { bad_size: 1, .. }));
            let saw_valid_before_bad = list
                .iter()
                .any(|e| matches!(e, NetEvent::Packet { frame, .. } if frame == &make_frame(&[0x09, 0x42])));
            if saw_bad && saw_valid_before_bad {
                break;
            }
            drop(list);
            assert!(
                std::time::Instant::now() < deadline2,
                "timed out waiting for valid+InvalidFrame"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        // Verify strict Open -> Close-once lifecycle on conn1.
        let deadline3 = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let list = events.lock().unwrap();
            let closes = list
                .iter()
                .filter(|e| matches!(e, NetEvent::Close { conn_id } if *conn_id == conn1_id))
                .count();
            if closes >= 1 {
                assert_eq!(closes, 1, "Close must be emitted exactly once");
                break;
            }
            drop(list);
            assert!(
                std::time::Instant::now() < deadline3,
                "timed out waiting for Close"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        server.close();
        assert_eq!(server.connection_count(), 0);
    }

    #[test]
    fn tokio_server_handles_50_concurrent_clients_half_close_and_drain_timeout() {
        let open_count = Arc::new(AtomicUsize::new(0));
        let pkt_count = Arc::new(AtomicUsize::new(0));
        let close_count = Arc::new(AtomicUsize::new(0));
        let (eof_tx, eof_rx) = std::sync::mpsc::channel::<u64>();

        let o = Arc::clone(&open_count);
        let p = Arc::clone(&pkt_count);
        let c = Arc::clone(&close_count);
        let mut server = TcpServerHandle::bind(
            "127.0.0.1",
            0,
            Arc::new(move |ev| match ev {
                NetEvent::Open { .. } => {
                    o.fetch_add(1, Ordering::Relaxed);
                }
                NetEvent::Packet { .. } => {
                    p.fetch_add(1, Ordering::Relaxed);
                }
                NetEvent::PeerEof { conn_id } => {
                    let _ = eof_tx.send(conn_id);
                }
                NetEvent::Close { .. } => {
                    c.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            }),
        )
        .unwrap();
        let port = server.local_port();

        let mut threads = Vec::new();
        for idx in 0..50u8 {
            threads.push(std::thread::spawn(move || {
                let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
                stream.set_nodelay(true).unwrap();
                let frame = make_frame(&[idx, 0x11, 0x22, 0x33]);
                stream.write_all(&frame).unwrap();
                // Half-close write side immediately; server must still be able to reply before ending.
                stream.shutdown(std::net::Shutdown::Write).unwrap();
                let mut reply = Vec::new();
                stream.read_to_end(&mut reply).unwrap();
                assert_eq!(reply, b"half-close-ok");
            }));
        }

        // Handle each PeerEof in order: write reply + end_connection.
        let mut eofs_handled = 0usize;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while eofs_handled < 50 {
            let cid = eof_rx
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .expect("expected PeerEof for all 50 half-closed clients");
            assert!(server.send(cid, b"half-close-".to_vec()));
            assert!(server.end_connection(cid, Some(b"ok".to_vec())));
            eofs_handled += 1;
        }

        for t in threads {
            t.join().unwrap();
        }

        let deadline_close = std::time::Instant::now() + Duration::from_secs(5);
        while close_count.load(Ordering::Relaxed) < 50 {
            assert!(std::time::Instant::now() < deadline_close);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(open_count.load(Ordering::Relaxed), 50);
        assert_eq!(pkt_count.load(Ordering::Relaxed), 50);
        assert_eq!(close_count.load(Ordering::Relaxed), 50);
        assert_eq!(server.connection_count(), 0);

        // Stalled client below MAX_QUEUED_BYTES must still time out and emit Error + Close
        // when end_connection is called while a large WriteCmd::Data is mid-flight.
        let stalled_id = Arc::new(AtomicU64::new(0));
        let stalled_closed = Arc::new(AtomicBool::new(false));
        let stalled_err = Arc::new(AtomicBool::new(false));
        let sid = Arc::clone(&stalled_id);
        let sc = Arc::clone(&stalled_closed);
        let se = Arc::clone(&stalled_err);
        let mut drain_server = TcpServerHandle::bind_with_drain_timeout_and_send_buf(
            "127.0.0.1",
            0,
            Arc::new(move |ev| match ev {
                NetEvent::Open { conn_id, .. } => sid.store(conn_id, Ordering::Release),
                NetEvent::Error { message, .. } if message.contains("graceful drain timed out") => {
                    se.store(true, Ordering::Release);
                }
                NetEvent::Close { .. } => sc.store(true, Ordering::Release),
                _ => {}
            }),
            Duration::from_millis(200),
            4096,
        )
        .unwrap();
        let drain_addr: std::net::SocketAddr =
            format!("127.0.0.1:{}", drain_server.local_port()).parse().unwrap();
        let _stalled_client = drain_server
            .runtime
            .as_ref()
            .unwrap()
            .block_on(async {
                let sock = tokio::net::TcpSocket::new_v4()?;
                sock.set_recv_buffer_size(4096)?;
                sock.connect(drain_addr).await
            })
            .unwrap();
        let deadline_open = std::time::Instant::now() + Duration::from_secs(3);
        while stalled_id.load(Ordering::Acquire) == 0 {
            assert!(std::time::Instant::now() < deadline_open);
            std::thread::sleep(Duration::from_millis(5));
        }
        let cid = stalled_id.load(Ordering::Acquire);
        // Queue 8 MiB (< 16 MiB MAX_QUEUED_BYTES), exceeding bounded loopback TCP send/recv buffers
        // on both Linux and Windows so the stalled peer deterministically hits drain_timeout.
        assert!(drain_server.send(cid, vec![0x5Au8; 8 * 1024 * 1024]));
        assert!(drain_server.end_connection(cid, Some(b"tail".to_vec())));
        let deadline_drain = std::time::Instant::now() + Duration::from_secs(3);
        while !stalled_closed.load(Ordering::Acquire) {
            assert!(
                std::time::Instant::now() < deadline_drain,
                "stalled Data write during end_connection must hit drain_timeout and emit Close"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(stalled_err.load(Ordering::Acquire));
        assert_eq!(drain_server.connection_count(), 0);
        drop(_stalled_client);

        // Stalled client exceeding MAX_QUEUED_BYTES triggers immediate backpressure disconnect.
        let bp_id = Arc::new(AtomicU64::new(0));
        let bid = Arc::clone(&bp_id);
        let mut bp_server = TcpServerHandle::bind(
            "127.0.0.1",
            0,
            Arc::new(move |ev| {
                if let NetEvent::Open { conn_id, .. } = ev {
                    bid.store(conn_id, Ordering::Release);
                }
            }),
        )
        .unwrap();
        let _bp_client = TcpStream::connect(("127.0.0.1", bp_server.local_port())).unwrap();
        let deadline_bp = std::time::Instant::now() + Duration::from_secs(3);
        while bp_id.load(Ordering::Acquire) == 0 {
            assert!(std::time::Instant::now() < deadline_bp);
            std::thread::sleep(Duration::from_millis(5));
        }
        let bp_cid = bp_id.load(Ordering::Acquire);
        let chunk = vec![0x5Au8; 1024 * 1024];
        let mut rejected = false;
        for _ in 0..64 {
            if !bp_server.send(bp_cid, chunk.clone()) {
                rejected = true;
                break;
            }
        }
        assert!(
            rejected,
            "backpressure must disconnect stalled peer before OOM"
        );

        bp_server.close();
        drain_server.close();
        server.close();
    }

    #[test]
    fn write_all_cancellable_enforces_drain_timeout_and_completes_on_ready_writer() {
        use std::pin::Pin;
        use std::task::{Context, Poll};

        struct StalledWriter {
            accept_first: usize,
            written: Vec<u8>,
        }

        impl AsyncWrite for StalledWriter {
            fn poll_write(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                buf: &[u8],
            ) -> Poll<io::Result<usize>> {
                if self.accept_first > 0 && !buf.is_empty() {
                    let take = self.accept_first.min(buf.len());
                    self.accept_first -= take;
                    self.written.extend_from_slice(&buf[..take]);
                    return Poll::Ready(Ok(take));
                }
                Poll::Pending
            }

            fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
                Poll::Ready(Ok(()))
            }

            fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
                Poll::Ready(Ok(()))
            }
        }

        let rt = Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let (_fc_tx, mut fc_rx) = watch::channel(false);
            let (_sd_tx, mut sd_rx) = watch::channel(false);
            let (end_tx, mut end_rx) = watch::channel(false);

            // Stalled peer after partial progress: arming ending_rx enforces drain_timeout.
            let mut stalled = StalledWriter {
                accept_first: 4,
                written: Vec::new(),
            };
            let mut deadline = None;
            let end_tx_arm = end_tx.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let _ = end_tx_arm.send(true);
            });
            let outcome = write_all_cancellable(
                &mut stalled,
                b"abcdefgh",
                &mut fc_rx,
                &mut sd_rx,
                &mut end_rx,
                &mut deadline,
                Duration::from_millis(60),
            )
            .await;
            assert!(matches!(outcome, WriteOutcome::TimedOut));
            assert_eq!(stalled.written, b"abcd");

            // Positive control: a writer that drains all bytes completes cleanly with Done.
            let mut ready = Vec::new();
            let (_fc2_tx, mut fc2_rx) = watch::channel(false);
            let (_sd2_tx, mut sd2_rx) = watch::channel(false);
            let (_end2_tx, mut end2_rx) = watch::channel(true);
            let mut deadline2 = None;
            let ok = write_all_cancellable(
                &mut ready,
                b"abcdefgh",
                &mut fc2_rx,
                &mut sd2_rx,
                &mut end2_rx,
                &mut deadline2,
                Duration::from_millis(200),
            )
            .await;
            assert!(matches!(ok, WriteOutcome::Done));
            assert_eq!(ready, b"abcdefgh");
        });
    }
}
