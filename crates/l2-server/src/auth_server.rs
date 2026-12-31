//! Pure-safe Lineage 2 Chronicle 4 LoginServer (`AuthServer`) over `l2-net-tokio`
//! and `l2-c4-protocol`, decoupled from storage via [`AccountAuth`].

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_c4_protocol::auth::{
    decode_auth_gg_request, decode_auth_login_request, decode_game_login_request,
    decode_server_list_request, encode_auth_gg, encode_game_fail, encode_game_success,
    encode_init_ls, encode_login_fail, encode_login_success, encode_server_list,
};
use l2_c4_protocol::crypto::BlowfishCipher;
use l2_c4_protocol::framing::{frame_packet, unframe_body};
use l2_net_tokio::{NetEvent, TcpServerHandle};
use l2_sim_clock::SimRng;

use crate::rsa_raw::{extract_credentials, is_valid_account_name, AuthKeypair};

const DEFAULT_ADMISSION_TTL: Duration = Duration::from_secs(120);
const MAX_PENDING_ADMISSIONS: usize = 4096;
/// Maximum concurrent open connections accepted by [`AuthServer`].
pub const MAX_AUTH_CONNECTIONS: usize = 4096;

const OPCODE_AUTH_LOGIN: u8 = 0x00;
const OPCODE_GAME_LOGIN: u8 = 0x02;
const OPCODE_SERVER_LIST: u8 = 0x05;
const OPCODE_AUTH_GG: u8 = 0x07;

const LOGIN_FAIL_SYSTEM_ERROR: i32 = 0x01;
const LOGIN_FAIL_ACCOUNT_NOT_FOUND: i32 = 0x02;
const LOGIN_FAIL_WRONG_PASSWORD: i32 = 0x03;
const GAME_FAIL_ACCESS_FAILED: i32 = 0x04;

static RNG_SEED_SEQ: AtomicU64 = AtomicU64::new(1);

/// Result of authenticating `(username, password)` against an [`AccountAuth`] backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthCheckResult {
    Authenticated { canonical_username: String },
    WrongPassword,
    AccountNotFound,
    InvalidUsername,
    InternalError(String),
}

/// Decoupled authentication provider for [`AuthServer`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `AccountAuth`",
    label = "expected a `Send + Sync` authentication provider (`AccountAuth`)",
    note = "Implement `AccountAuth` (e.g. backed by `WorldStore`) or pass a test fake implementing `AccountAuth + Send + Sync`."
)]
pub trait AccountAuth: Send + Sync {
    fn authenticate(&self, username: &str, password: &str, auto_create: bool) -> AuthCheckResult;
}

/// Pending LoginServer -> GameServer handoff ticket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingAdmission {
    pub username: String,
    pub key1: i32,
    pub key2: i32,
    pub server_id: u8,
    pub created_at: Instant,
}

#[derive(Debug)]
struct AdmissionBookInner {
    entries: HashMap<String, PendingAdmission>,
    ttl: Duration,
}

impl AdmissionBookInner {
    fn prune_expired(&mut self, now: Instant) {
        let ttl = self.ttl;
        self.entries
            .retain(|_, entry| now.saturating_duration_since(entry.created_at) < ttl);
    }

    fn evict_oldest_if_full(&mut self, key: &str) {
        if self.entries.contains_key(key) || self.entries.len() < MAX_PENDING_ADMISSIONS {
            return;
        }
        if let Some(oldest_key) = self
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.created_at)
            .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest_key);
        }
    }
}

/// Thread-safe shared admission book connecting [`AuthServer`] to the GameServer.
#[derive(Clone, Debug)]
pub struct SessionAdmissionBook {
    inner: Arc<Mutex<AdmissionBookInner>>,
}

impl Default for SessionAdmissionBook {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionAdmissionBook {
    /// Creates an admission book with the default 120-second ticket TTL.
    pub fn new() -> Self {
        Self::with_ttl(DEFAULT_ADMISSION_TTL)
    }

    /// Creates an admission book with a custom ticket TTL.
    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(AdmissionBookInner {
                entries: HashMap::new(),
                ttl,
            })),
        }
    }

    /// Registers or refreshes a LoginServer -> GameServer admission ticket.
    pub fn register(&self, username: String, key1: i32, key2: i32, server_id: u8) {
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        let now = Instant::now();
        guard.prune_expired(now);
        let key = username.to_ascii_lowercase();
        guard.evict_oldest_if_full(&key);
        guard.entries.insert(
            key,
            PendingAdmission {
                username,
                key1,
                key2,
                server_id,
                created_at: now,
            },
        );
    }

    /// Verifies and consumes a pending admission ticket (or direct zero-key handoff when enabled).
    pub fn verify_and_consume(
        &self,
        username: &str,
        key1: i32,
        key2: i32,
        allow_direct_zero: bool,
    ) -> Result<String, &'static str> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "admission_lock_poisoned")?;
        let now = Instant::now();
        guard.prune_expired(now);

        let key = username.to_ascii_lowercase();
        if let Some(entry) = guard.entries.get(&key) {
            if entry.key1 == key1 && entry.key2 == key2 {
                let canonical = entry.username.clone();
                guard.entries.remove(&key);
                return Ok(canonical);
            }
            return Err("session_key_mismatch");
        }

        if allow_direct_zero && key1 == 0 && key2 == 0 && is_valid_account_name(username) {
            return Ok(username.to_string());
        }

        Err("no_pending_admission")
    }

    /// Returns the number of currently valid (non-expired) pending admissions.
    pub fn pending_count(&self) -> usize {
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        guard.prune_expired(Instant::now());
        guard.entries.len()
    }
}

/// Configuration options for [`AuthServer`].
#[derive(Clone, Debug)]
pub struct AuthServerOptions {
    pub hostname: String,
    pub port: u16,
    pub protocol: i32,
    pub blowfish_key: String,
    pub auto_create: bool,
    pub game_server_id: u8,
    pub advertised_ip: [u8; 4],
    pub game_port: u16,
    pub game_pvp: bool,
    pub game_max_online: i16,
}

impl Default for AuthServerOptions {
    fn default() -> Self {
        Self {
            hostname: "127.0.0.1".to_string(),
            port: 2106,
            protocol: 0x0000_C621,
            blowfish_key: "_;5.]94-31==-%xT!^[$".to_string(),
            auto_create: true,
            game_server_id: 1,
            advertised_ip: [127, 0, 0, 1],
            game_port: 7777,
            game_pvp: true,
            game_max_online: 200,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuthConnPhase {
    Init,
    Authenticated,
    ServerSelected,
}

struct AuthConnState {
    session_id: i32,
    authenticated_user: Option<String>,
    key1: i32,
    key2: i32,
    state: AuthConnPhase,
}

struct AuthRuntime {
    opts: AuthServerOptions,
    auth: Arc<dyn AccountAuth>,
    admissions: SessionAdmissionBook,
    keypair: AuthKeypair,
    blowfish: BlowfishCipher,
    rng: Mutex<SimRng>,
    conns: Mutex<HashMap<u64, AuthConnState>>,
    tcp: Mutex<Option<TcpServerHandle>>,
}

enum OutboundAction {
    Send(Vec<u8>),
    SendAndEnd(Vec<u8>),
    End,
}

fn next_non_zero_i31(rng: &Mutex<SimRng>) -> i32 {
    let raw = match rng.lock() {
        Ok(mut guard) => guard.next_u64(),
        Err(_) => RNG_SEED_SEQ.fetch_add(1, Ordering::Relaxed),
    };
    ((raw % (i32::MAX as u64)) as i32).max(1)
}

fn make_rng() -> SimRng {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x517c_c1b7_2722_0a95);
    let seq = RNG_SEED_SEQ.fetch_add(1, Ordering::Relaxed);
    SimRng::from_seed(nanos ^ seq.rotate_left(17))
}

fn pack_encrypted(cipher: &BlowfishCipher, mut payload: Vec<u8>) -> Option<Vec<u8>> {
    cipher.encipher_l2_in_place(&mut payload).ok()?;
    frame_packet(&payload)
}

impl AuthRuntime {
    fn handle_event(&self, event: NetEvent) {
        match event {
            NetEvent::Open { conn_id, .. } => {
                let session_id = next_non_zero_i31(&self.rng);
                let accepted = {
                    let Ok(mut conns) = self.conns.lock() else {
                        self.dispatch_action(conn_id, OutboundAction::End);
                        return;
                    };
                    if conns.len() >= MAX_AUTH_CONNECTIONS {
                        false
                    } else {
                        conns.insert(
                            conn_id,
                            AuthConnState {
                                session_id,
                                authenticated_user: None,
                                key1: 0,
                                key2: 0,
                                state: AuthConnPhase::Init,
                            },
                        );
                        true
                    }
                };
                if !accepted {
                    self.dispatch_action(conn_id, OutboundAction::End);
                    return;
                }
                let payload = encode_init_ls(
                    session_id,
                    self.opts.protocol,
                    &self.keypair.scrambled_modulus,
                );
                if let Some(framed) = frame_packet(&payload) {
                    self.dispatch_action(conn_id, OutboundAction::Send(framed));
                } else {
                    if let Ok(mut conns) = self.conns.lock() {
                        conns.remove(&conn_id);
                    }
                    self.dispatch_action(conn_id, OutboundAction::End);
                }
            }
            NetEvent::Packet { conn_id, frame } => {
                let action = self.handle_packet(conn_id, &frame);
                self.dispatch_action(conn_id, action);
            }
            NetEvent::PeerEof { conn_id } => {
                if let Ok(mut conns) = self.conns.lock() {
                    conns.remove(&conn_id);
                }
                self.dispatch_action(conn_id, OutboundAction::End);
            }
            NetEvent::InvalidFrame { conn_id, .. }
            | NetEvent::Error { conn_id, .. }
            | NetEvent::Close { conn_id } => {
                if let Ok(mut conns) = self.conns.lock() {
                    conns.remove(&conn_id);
                }
            }
        }
    }

    fn dispatch_action(&self, conn_id: u64, action: OutboundAction) {
        let Ok(guard) = self.tcp.lock() else {
            return;
        };
        let Some(handle) = guard.as_ref() else {
            return;
        };
        match action {
            OutboundAction::Send(bytes) => {
                let _ = handle.send(conn_id, bytes);
            }
            OutboundAction::SendAndEnd(bytes) => {
                let _ = handle.end_connection(conn_id, Some(bytes));
            }
            OutboundAction::End => {
                let _ = handle.end_connection(conn_id, None);
            }
        }
    }

    fn fail_login(&self, code: i32) -> OutboundAction {
        match pack_encrypted(&self.blowfish, encode_login_fail(code)) {
            Some(bytes) => OutboundAction::SendAndEnd(bytes),
            None => OutboundAction::End,
        }
    }

    fn fail_game(&self, code: i32) -> OutboundAction {
        match pack_encrypted(&self.blowfish, encode_game_fail(code)) {
            Some(bytes) => OutboundAction::SendAndEnd(bytes),
            None => OutboundAction::End,
        }
    }

    fn handle_packet(&self, conn_id: u64, frame: &[u8]) -> OutboundAction {
        if self
            .conns
            .lock()
            .map(|conns| !conns.contains_key(&conn_id))
            .unwrap_or(true)
        {
            return OutboundAction::End;
        }
        let action = self.handle_packet_inner(conn_id, frame);
        if matches!(action, OutboundAction::End | OutboundAction::SendAndEnd(_)) {
            if let Ok(mut conns) = self.conns.lock() {
                conns.remove(&conn_id);
            }
        }
        action
    }

    fn handle_packet_inner(&self, conn_id: u64, frame: &[u8]) -> OutboundAction {
        let Ok(body) = unframe_body(frame) else {
            return OutboundAction::End;
        };
        let mut decrypted = body.to_vec();
        if self.blowfish.decipher_l2_in_place(&mut decrypted).is_err() {
            return OutboundAction::End;
        }
        let Some(&opcode) = decrypted.first() else {
            return OutboundAction::End;
        };

        match opcode {
            OPCODE_AUTH_GG => self.on_auth_gg(conn_id, &decrypted),
            OPCODE_AUTH_LOGIN => self.on_auth_login(conn_id, &decrypted),
            OPCODE_SERVER_LIST => self.on_server_list(conn_id, &decrypted),
            OPCODE_GAME_LOGIN => self.on_game_login(conn_id, &decrypted),
            _ => OutboundAction::End,
        }
    }

    fn on_auth_gg(&self, conn_id: u64, body: &[u8]) -> OutboundAction {
        let Ok(req) = decode_auth_gg_request(body) else {
            return OutboundAction::End;
        };
        let session_id = {
            let Ok(mut conns) = self.conns.lock() else {
                return OutboundAction::End;
            };
            let Some(conn) = conns.get(&conn_id) else {
                return OutboundAction::End;
            };
            if conn.state != AuthConnPhase::Init || req.session_id != conn.session_id {
                conns.remove(&conn_id);
                drop(conns);
                return self.fail_login(LOGIN_FAIL_SYSTEM_ERROR);
            }
            conn.session_id
        };
        match pack_encrypted(&self.blowfish, encode_auth_gg(session_id)) {
            Some(bytes) => OutboundAction::Send(bytes),
            None => OutboundAction::End,
        }
    }

    fn on_auth_login(&self, conn_id: u64, body: &[u8]) -> OutboundAction {
        let Ok(req) = decode_auth_login_request(body) else {
            return OutboundAction::End;
        };
        {
            let Ok(mut conns) = self.conns.lock() else {
                return OutboundAction::End;
            };
            let Some(conn) = conns.get(&conn_id) else {
                return OutboundAction::End;
            };
            if conn.state != AuthConnPhase::Init || req.session_id != conn.session_id {
                conns.remove(&conn_id);
                drop(conns);
                return self.fail_login(LOGIN_FAIL_SYSTEM_ERROR);
            }
        }

        let plaintext = self.keypair.decrypt_raw(&req.rsa_block);
        let Some((username, password)) = extract_credentials(&plaintext) else {
            return self.fail_login(LOGIN_FAIL_SYSTEM_ERROR);
        };

        match self
            .auth
            .authenticate(&username, &password, self.opts.auto_create)
        {
            AuthCheckResult::Authenticated { canonical_username } => {
                let key1 = next_non_zero_i31(&self.rng);
                let key2 = next_non_zero_i31(&self.rng);
                {
                    let Ok(mut conns) = self.conns.lock() else {
                        return OutboundAction::End;
                    };
                    let Some(conn) = conns.get_mut(&conn_id) else {
                        return OutboundAction::End;
                    };
                    if conn.state != AuthConnPhase::Init || req.session_id != conn.session_id {
                        conns.remove(&conn_id);
                        drop(conns);
                        return self.fail_login(LOGIN_FAIL_SYSTEM_ERROR);
                    }
                    conn.authenticated_user = Some(canonical_username);
                    conn.key1 = key1;
                    conn.key2 = key2;
                    conn.state = AuthConnPhase::Authenticated;
                }
                match pack_encrypted(&self.blowfish, encode_login_success(key1, key2)) {
                    Some(bytes) => OutboundAction::Send(bytes),
                    None => OutboundAction::End,
                }
            }
            AuthCheckResult::WrongPassword => self.fail_login(LOGIN_FAIL_WRONG_PASSWORD),
            AuthCheckResult::AccountNotFound => self.fail_login(LOGIN_FAIL_ACCOUNT_NOT_FOUND),
            AuthCheckResult::InvalidUsername | AuthCheckResult::InternalError(_) => {
                self.fail_login(LOGIN_FAIL_SYSTEM_ERROR)
            }
        }
    }

    fn on_server_list(&self, conn_id: u64, body: &[u8]) -> OutboundAction {
        let Ok(req) = decode_server_list_request(body) else {
            return OutboundAction::End;
        };
        {
            let Ok(mut conns) = self.conns.lock() else {
                return OutboundAction::End;
            };
            let Some(conn) = conns.get(&conn_id) else {
                return OutboundAction::End;
            };
            let authorized = conn.state == AuthConnPhase::Authenticated
                && conn.authenticated_user.is_some()
                && req.key1 == conn.key1
                && req.key2 == conn.key2;
            if !authorized {
                conns.remove(&conn_id);
                drop(conns);
                return self.fail_login(LOGIN_FAIL_SYSTEM_ERROR);
            }
        }

        let payload = encode_server_list(
            self.opts.game_server_id,
            self.opts.advertised_ip,
            i32::from(self.opts.game_port),
            u8::from(self.opts.game_pvp),
            self.opts.game_max_online,
        );
        match pack_encrypted(&self.blowfish, payload) {
            Some(bytes) => OutboundAction::Send(bytes),
            None => OutboundAction::End,
        }
    }

    fn on_game_login(&self, conn_id: u64, body: &[u8]) -> OutboundAction {
        let Ok(req) = decode_game_login_request(body) else {
            return OutboundAction::End;
        };
        let admission_pair = {
            let Ok(mut conns) = self.conns.lock() else {
                return OutboundAction::End;
            };
            let Some(conn) = conns.get_mut(&conn_id) else {
                return OutboundAction::End;
            };
            let keys_ok = conn.state == AuthConnPhase::Authenticated
                && req.key1 == conn.key1
                && req.key2 == conn.key2
                && req.server_id == self.opts.game_server_id;
            if !keys_ok {
                conns.remove(&conn_id);
                None
            } else if let Some(user) = conn.authenticated_user.clone() {
                conn.state = AuthConnPhase::ServerSelected;
                Some((user, conn.key1, conn.key2))
            } else {
                conns.remove(&conn_id);
                None
            }
        };

        let Some((username, key1, key2)) = admission_pair else {
            return self.fail_game(GAME_FAIL_ACCESS_FAILED);
        };

        self.admissions
            .register(username, key1, key2, req.server_id);
        match pack_encrypted(&self.blowfish, encode_game_success(key1, key2, req.server_id)) {
            Some(bytes) => OutboundAction::Send(bytes),
            None => OutboundAction::End,
        }
    }
}

/// Async TCP Lineage 2 C4 AuthenticationServer.
pub struct AuthServer {
    runtime: Arc<AuthRuntime>,
    local_port: u16,
}

impl AuthServer {
    /// Starts listening for L2 C4 LoginServer connections on `opts.hostname:opts.port`.
    pub fn start(
        opts: AuthServerOptions,
        auth: Arc<dyn AccountAuth>,
        admissions: SessionAdmissionBook,
    ) -> io::Result<Self> {
        let blowfish_raw = format!("{}\0", opts.blowfish_key);
        let blowfish = BlowfishCipher::new(blowfish_raw.as_bytes())
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))?;
        let keypair = AuthKeypair::default_c4_keypair();
        let runtime = Arc::new(AuthRuntime {
            opts: opts.clone(),
            auth,
            admissions,
            keypair,
            blowfish,
            rng: Mutex::new(make_rng()),
            conns: Mutex::new(HashMap::new()),
            tcp: Mutex::new(None),
        });

        let sink_rt = Arc::clone(&runtime);
        let sink = Arc::new(move |ev: NetEvent| {
            sink_rt.handle_event(ev);
        });

        // Hold `tcp` mutex across `bind` so early `NetEvent::Open` events wait until stored.
        let mut tcp_guard = runtime
            .tcp
            .lock()
            .map_err(|_| io::Error::other("auth server tcp slot lock poisoned"))?;
        let handle = TcpServerHandle::bind(&opts.hostname, opts.port, sink)?;
        let local_port = handle.local_port();
        *tcp_guard = Some(handle);
        drop(tcp_guard);

        Ok(Self {
            runtime,
            local_port,
        })
    }

    /// Returns the bound TCP port (resolving OS-assigned ephemeral port when `port == 0`).
    pub fn local_port(&self) -> u16 {
        self.local_port
    }

    /// Returns the number of currently active TCP connections.
    pub fn connection_count(&self) -> usize {
        self.runtime
            .tcp
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(TcpServerHandle::connection_count))
            .unwrap_or(0)
    }

    /// Closes all active connections and shuts down the underlying TCP listener runtime.
    pub fn close(&mut self) {
        let handle = self.runtime.tcp.lock().ok().and_then(|mut g| g.take());
        if let Some(mut h) = handle {
            h.close();
        }
        if let Ok(mut conns) = self.runtime.conns.lock() {
            conns.clear();
        }
    }
}

impl Drop for AuthServer {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use l2_c4_protocol::wire::{PacketReader, PacketWriter};

    use crate::rsa_raw::{
        unscramble_modulus, LOGIN_PASSWORD_OFFSET, LOGIN_USERNAME_OFFSET, RSA_MODULUS_BYTES,
    };

    struct MockAccountAuth {
        expected_user: String,
        expected_pass: String,
    }

    impl AccountAuth for MockAccountAuth {
        fn authenticate(
            &self,
            username: &str,
            password: &str,
            _auto_create: bool,
        ) -> AuthCheckResult {
            if !username.eq_ignore_ascii_case(&self.expected_user) {
                return AuthCheckResult::AccountNotFound;
            }
            if password != self.expected_pass {
                return AuthCheckResult::WrongPassword;
            }
            AuthCheckResult::Authenticated {
                canonical_username: self.expected_user.clone(),
            }
        }
    }

    fn read_frame(stream: &mut TcpStream) -> Vec<u8> {
        let mut len_buf = [0u8; 2];
        stream.read_exact(&mut len_buf).unwrap();
        let total = u16::from_le_bytes(len_buf) as usize;
        assert!(total >= 2);
        let mut body = vec![0u8; total - 2];
        stream.read_exact(&mut body).unwrap();
        body
    }

    fn send_encrypted(stream: &mut TcpStream, cipher: &BlowfishCipher, mut body: Vec<u8>) {
        cipher.encipher_l2_in_place(&mut body).unwrap();
        let framed = frame_packet(&body).unwrap();
        stream.write_all(&framed).unwrap();
    }

    fn recv_decrypted(stream: &mut TcpStream, cipher: &BlowfishCipher) -> Vec<u8> {
        let mut body = read_frame(stream);
        cipher.decipher_l2_in_place(&mut body).unwrap();
        body
    }

    #[test]
    fn admission_book_consumes_once_rejects_replay_wrong_keys_and_allows_direct_zero() {
        let book = SessionAdmissionBook::new();
        book.register("Headless_1".to_string(), 111, 222, 1);
        assert_eq!(book.pending_count(), 1);

        assert_eq!(
            book.verify_and_consume("headless_1", 999, 222, false),
            Err("session_key_mismatch")
        );
        assert_eq!(book.pending_count(), 1);

        assert_eq!(
            book.verify_and_consume("headless_1", 111, 222, false),
            Ok("Headless_1".to_string())
        );
        assert_eq!(book.pending_count(), 0);

        // Replay must be rejected.
        assert_eq!(
            book.verify_and_consume("headless_1", 111, 222, false),
            Err("no_pending_admission")
        );

        // Direct zero-key handoff when enabled.
        assert_eq!(
            book.verify_and_consume("headless_1", 0, 0, true),
            Ok("headless_1".to_string())
        );
        assert_eq!(
            book.verify_and_consume("bad-name", 0, 0, true),
            Err("no_pending_admission")
        );
    }

    #[test]
    fn full_c4_login_handshake_admits_client_and_blocks_replay() {
        let opts = AuthServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            game_server_id: 2,
            advertised_ip: [127, 0, 0, 1],
            game_port: 7777,
            game_pvp: true,
            game_max_online: 300,
            ..Default::default()
        };
        let blowfish_raw = format!("{}\0", opts.blowfish_key);
        let cipher = BlowfishCipher::new(blowfish_raw.as_bytes()).unwrap();
        let auth = Arc::new(MockAccountAuth {
            expected_user: "headless_1".to_string(),
            expected_pass: "secret_pw".to_string(),
        });
        let admissions = SessionAdmissionBook::new();

        let mut server = AuthServer::start(opts, auth, admissions.clone()).unwrap();
        let port = server.local_port();
        assert!(port > 0);

        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client.set_nodelay(true).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();

        // 1. Receive InitLS (unencrypted) and unscramble RSA modulus.
        let init_body = read_frame(&mut client);
        assert_eq!(init_body[0], 0x00);
        let mut r = PacketReader::new(&init_body);
        let session_id = r.read_d().unwrap();
        let protocol = r.read_d().unwrap();
        assert_eq!(protocol, 0x0000_C621);
        let scrambled_slice = r.read_b(RSA_MODULUS_BYTES).unwrap();
        let mut scrambled = [0u8; RSA_MODULUS_BYTES];
        scrambled.copy_from_slice(scrambled_slice);
        let unscrambled = unscramble_modulus(&scrambled);

        let client_kp = AuthKeypair {
            modulus: unscrambled,
            ..AuthKeypair::default_c4_keypair()
        };
        assert_eq!(client_kp.modulus, AuthKeypair::default_c4_keypair().modulus);

        // 2. Send 0x07 AuthGG -> receive 0x0b AuthGG reply.
        let mut gg = PacketWriter::new(0x07);
        gg.write_d(session_id)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        send_encrypted(&mut client, &cipher, gg.finish(true));
        let gg_resp = recv_decrypted(&mut client, &cipher);
        assert_eq!(gg_resp[0], 0x0b);
        let mut gg_r = PacketReader::new(&gg_resp);
        assert_eq!(gg_r.read_d().unwrap(), session_id);

        // 3. Encrypt credentials with raw RSA and send 0x00 AuthLogin -> receive 0x03 LoginOk.
        let mut block = [0u8; RSA_MODULUS_BYTES];
        block[LOGIN_USERNAME_OFFSET..LOGIN_USERNAME_OFFSET + 10].copy_from_slice(b"headless_1");
        block[LOGIN_PASSWORD_OFFSET..LOGIN_PASSWORD_OFFSET + 9].copy_from_slice(b"secret_pw");
        let encrypted_block = client_kp.encrypt_raw(&block);

        let mut login = PacketWriter::with_capacity(0x00, 144);
        login.write_b(&encrypted_block).write_d(session_id);
        send_encrypted(&mut client, &cipher, login.finish(true));

        let login_resp = recv_decrypted(&mut client, &cipher);
        assert_eq!(login_resp[0], 0x03);
        let mut lr = PacketReader::new(&login_resp);
        let key1 = lr.read_d().unwrap();
        let key2 = lr.read_d().unwrap();
        assert_ne!(key1, 0);
        assert_ne!(key2, 0);

        // 4. Send 0x05 ServerList -> receive 0x04 ServerList.
        let mut sl_req = PacketWriter::new(0x05);
        sl_req.write_d(key1).write_d(key2);
        send_encrypted(&mut client, &cipher, sl_req.finish(true));

        let sl_resp = recv_decrypted(&mut client, &cipher);
        assert_eq!(sl_resp[0], 0x04);
        let mut sl_r = PacketReader::new(&sl_resp);
        assert_eq!(sl_r.read_c().unwrap(), 1); // server count
        assert_eq!(sl_r.read_c().unwrap(), 0); // last server
        assert_eq!(sl_r.read_c().unwrap(), 2); // game_server_id
        assert_eq!(sl_r.read_b(4).unwrap(), &[127, 0, 0, 1]);
        assert_eq!(sl_r.read_d().unwrap(), 7777);

        // 5. Send 0x02 GameLogin -> receive 0x07 PlayOk.
        let mut gl_req = PacketWriter::new(0x02);
        gl_req.write_d(key1).write_d(key2).write_c(2);
        send_encrypted(&mut client, &cipher, gl_req.finish(true));

        let gl_resp = recv_decrypted(&mut client, &cipher);
        assert_eq!(gl_resp[0], 0x07);
        let mut gl_r = PacketReader::new(&gl_resp);
        assert_eq!(gl_r.read_d().unwrap(), key1);
        assert_eq!(gl_r.read_d().unwrap(), key2);
        assert_eq!(gl_r.read_c().unwrap(), 2);

        // 6. Verify admission ticket works once and rejects wrong keys + replay.
        assert_eq!(
            admissions.verify_and_consume("headless_1", key1.wrapping_add(1), key2, false),
            Err("session_key_mismatch")
        );
        assert_eq!(
            admissions.verify_and_consume("headless_1", key1, key2, false),
            Ok("headless_1".to_string())
        );
        assert_eq!(
            admissions.verify_and_consume("headless_1", key1, key2, false),
            Err("no_pending_admission")
        );

        drop(client);
        server.close();
        assert_eq!(server.connection_count(), 0);
    }

    #[test]
    fn auth_server_rejects_wrong_password_and_invalid_blowfish_key() {
        let bad_opts = AuthServerOptions {
            blowfish_key: String::new(), // format!("{}\0", "") is 1 byte, try > 56 bytes
            ..Default::default()
        };
        let mut too_long = bad_opts;
        too_long.blowfish_key = "x".repeat(60);
        let auth = Arc::new(MockAccountAuth {
            expected_user: "headless_1".to_string(),
            expected_pass: "secret_pw".to_string(),
        });
        let err = AuthServer::start(too_long, auth.clone(), SessionAdmissionBook::new())
            .err()
            .unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        let opts = AuthServerOptions {
            port: 0,
            ..Default::default()
        };
        let blowfish_raw = format!("{}\0", opts.blowfish_key);
        let cipher = BlowfishCipher::new(blowfish_raw.as_bytes()).unwrap();
        let admissions = SessionAdmissionBook::new();
        let mut server = AuthServer::start(opts, auth, admissions.clone()).unwrap();

        let mut client = TcpStream::connect(("127.0.0.1", server.local_port())).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();

        let init_body = read_frame(&mut client);
        let mut r = PacketReader::new(&init_body);
        let session_id = r.read_d().unwrap();

        let kp = AuthKeypair::default_c4_keypair();
        let mut block = [0u8; RSA_MODULUS_BYTES];
        block[LOGIN_USERNAME_OFFSET..LOGIN_USERNAME_OFFSET + 10].copy_from_slice(b"headless_1");
        block[LOGIN_PASSWORD_OFFSET..LOGIN_PASSWORD_OFFSET + 5].copy_from_slice(b"wrong");
        let encrypted_block = kp.encrypt_raw(&block);

        let mut login = PacketWriter::with_capacity(0x00, 144);
        login.write_b(&encrypted_block).write_d(session_id);
        send_encrypted(&mut client, &cipher, login.finish(true));

        let resp = recv_decrypted(&mut client, &cipher);
        assert_eq!(resp[0], 0x01); // LoginFail
        let mut lr = PacketReader::new(&resp);
        assert_eq!(i32::from(lr.read_c().unwrap()), LOGIN_FAIL_WRONG_PASSWORD);
        assert_eq!(admissions.pending_count(), 0);

        server.close();
    }

    struct CountingAuth {
        expected_user: String,
        expected_pass: String,
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl AccountAuth for CountingAuth {
        fn authenticate(
            &self,
            username: &str,
            password: &str,
            _auto_create: bool,
        ) -> AuthCheckResult {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if !username.eq_ignore_ascii_case(&self.expected_user) {
                return AuthCheckResult::AccountNotFound;
            }
            if password != self.expected_pass {
                return AuthCheckResult::WrongPassword;
            }
            AuthCheckResult::Authenticated {
                canonical_username: self.expected_user.clone(),
            }
        }
    }

    fn build_encrypted_auth_login_frame(
        cipher: &BlowfishCipher,
        kp: &AuthKeypair,
        username: &str,
        password: &str,
        session_id: i32,
    ) -> Vec<u8> {
        let mut block = [0u8; RSA_MODULUS_BYTES];
        block[LOGIN_USERNAME_OFFSET..LOGIN_USERNAME_OFFSET + username.len()]
            .copy_from_slice(username.as_bytes());
        block[LOGIN_PASSWORD_OFFSET..LOGIN_PASSWORD_OFFSET + password.len()]
            .copy_from_slice(password.as_bytes());
        let encrypted_block = kp.encrypt_raw(&block);
        let mut login = PacketWriter::with_capacity(0x00, 144);
        login.write_b(&encrypted_block).write_d(session_id);
        let mut body = login.finish(true);
        cipher.encipher_l2_in_place(&mut body).unwrap();
        frame_packet(&body).unwrap()
    }

    #[test]
    fn auth_login_mismatched_session_id_fails_and_removes_connection_without_admitting() {
        let opts = AuthServerOptions {
            port: 0,
            ..Default::default()
        };
        assert_eq!(opts.blowfish_key, "_;5.]94-31==-%xT!^[$");
        let blowfish_raw = format!("{}\0", opts.blowfish_key);
        let cipher = BlowfishCipher::new(blowfish_raw.as_bytes()).unwrap();
        let auth_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let auth = Arc::new(CountingAuth {
            expected_user: "headless_1".to_string(),
            expected_pass: "secret_pw".to_string(),
            calls: Arc::clone(&auth_calls),
        });
        let admissions = SessionAdmissionBook::new();
        let mut server = AuthServer::start(opts, auth, admissions.clone()).unwrap();

        let mut client = TcpStream::connect(("127.0.0.1", server.local_port())).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();

        let init_body = read_frame(&mut client);
        let mut r = PacketReader::new(&init_body);
        let session_id = r.read_d().unwrap();

        let kp = AuthKeypair::default_c4_keypair();
        let framed = build_encrypted_auth_login_frame(
            &cipher,
            &kp,
            "headless_1",
            "secret_pw",
            session_id.wrapping_add(1),
        );
        client.write_all(&framed).unwrap();

        let resp = recv_decrypted(&mut client, &cipher);
        assert_eq!(resp[0], 0x01);
        let mut lr = PacketReader::new(&resp);
        assert_eq!(lr.read_d().unwrap(), LOGIN_FAIL_SYSTEM_ERROR);

        let mut eof_buf = [0u8; 8];
        assert_eq!(client.read(&mut eof_buf).unwrap(), 0);
        assert_eq!(auth_calls.load(Ordering::SeqCst), 0);
        assert_eq!(admissions.pending_count(), 0);
        assert!(server.runtime.conns.lock().unwrap().is_empty());

        server.close();
    }

    #[test]
    fn pipelined_second_frame_after_failed_auth_is_ignored_cleanly() {
        let opts = AuthServerOptions {
            port: 0,
            ..Default::default()
        };
        let blowfish_raw = format!("{}\0", opts.blowfish_key);
        let cipher = BlowfishCipher::new(blowfish_raw.as_bytes()).unwrap();
        let auth_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let auth = Arc::new(CountingAuth {
            expected_user: "headless_1".to_string(),
            expected_pass: "secret_pw".to_string(),
            calls: Arc::clone(&auth_calls),
        });
        let admissions = SessionAdmissionBook::new();
        let mut server = AuthServer::start(opts, auth, admissions.clone()).unwrap();

        let mut client = TcpStream::connect(("127.0.0.1", server.local_port())).unwrap();
        client.set_nodelay(true).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();

        let init_body = read_frame(&mut client);
        let mut r = PacketReader::new(&init_body);
        let session_id = r.read_d().unwrap();

        let kp = AuthKeypair::default_c4_keypair();
        let mut pipelined =
            build_encrypted_auth_login_frame(&cipher, &kp, "headless_1", "wrong", session_id);
        let second =
            build_encrypted_auth_login_frame(&cipher, &kp, "headless_1", "secret_pw", session_id);
        pipelined.extend_from_slice(&second);
        client.write_all(&pipelined).unwrap();

        let resp = recv_decrypted(&mut client, &cipher);
        assert_eq!(resp[0], 0x01);
        let mut lr = PacketReader::new(&resp);
        assert_eq!(lr.read_d().unwrap(), LOGIN_FAIL_WRONG_PASSWORD);

        let mut eof_buf = [0u8; 8];
        assert_eq!(client.read(&mut eof_buf).unwrap(), 0);
        assert_eq!(auth_calls.load(Ordering::SeqCst), 1);
        assert_eq!(admissions.pending_count(), 0);
        assert!(server.runtime.conns.lock().unwrap().is_empty());

        server.close();
    }

    #[test]
    fn open_rejects_excess_connections_beyond_max_auth_connections() {
        let auth = Arc::new(MockAccountAuth {
            expected_user: "headless_1".to_string(),
            expected_pass: "secret_pw".to_string(),
        });
        let opts = AuthServerOptions {
            port: 0,
            ..Default::default()
        };
        let mut server = AuthServer::start(opts, auth, SessionAdmissionBook::new()).unwrap();
        {
            let mut conns = server.runtime.conns.lock().unwrap();
            for id in 1..=(MAX_AUTH_CONNECTIONS as u64) {
                conns.insert(
                    id,
                    AuthConnState {
                        session_id: 1,
                        authenticated_user: None,
                        key1: 0,
                        key2: 0,
                        state: AuthConnPhase::Init,
                    },
                );
            }
        }
        let excess_id = MAX_AUTH_CONNECTIONS as u64 + 1;
        server.runtime.handle_event(NetEvent::Open {
            conn_id: excess_id,
            remote_addr: "127.0.0.1".to_string(),
            remote_port: 40000,
        });
        let conns = server.runtime.conns.lock().unwrap();
        assert_eq!(conns.len(), MAX_AUTH_CONNECTIONS);
        assert!(!conns.contains_key(&excess_id));
        drop(conns);
        server.close();
    }
}
