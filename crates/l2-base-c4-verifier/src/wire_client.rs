//! Typed Lineage 2 Chronicle 4 LoginServer + GameServer wire client built on `std::net`
//! and `l2-c4-protocol` (`#![forbid(unsafe_code)]`, zero extra crypto crates).

use std::cmp::Ordering;
use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use l2_c4_protocol::crypto::{BlowfishCipher, C4XorCipher};
use l2_c4_protocol::framing::{frame_packet, unframe_body, TcpStreamFramer};
use l2_c4_protocol::wire::{PacketReader, PacketWriter, WireError};

/// Standard Lineage 2 Chronicle 4 LoginServer (`InitLS`) protocol version.
pub const LOGIN_PROTOCOL_VERSION: i32 = 0x0000_C621;
/// Standard Lineage 2 Chronicle 4 GameServer (`ProtocolVersion`) protocol version.
pub const GAME_PROTOCOL_VERSION: i32 = 656;
/// Default LoginServer Blowfish key (without trailing NUL).
pub const DEFAULT_BLOWFISH_KEY: &str = "_;5.]94-31==-%xT!^[$";
/// Fixed 1024-bit RSA modulus byte length.
pub const RSA_MODULUS_BYTES: usize = 128;
/// Standard RSA public exponent (`65537`).
pub const RSA_PUBLIC_EXPONENT: u32 = 65_537;

const LOGIN_USERNAME_OFFSET: usize = 0x62;
const LOGIN_PASSWORD_OFFSET: usize = 0x70;
const MAX_LOGIN_USERNAME_LEN: usize = 14;
const MAX_LOGIN_PASSWORD_LEN: usize = 16;

/// Error returned by typed C4 server packet decoders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Wire(WireError),
    EmptyFrame,
    UnexpectedOpcode { expected: u8, actual: Option<u8> },
    InvalidCount { field: &'static str, count: i64 },
    InvalidLength { expected: usize, actual: usize },
    InvalidField { field: &'static str, value: i64 },
    InvalidPadding,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wire(err) => write!(f, "{err}"),
            Self::EmptyFrame => write!(f, "empty packet frame (missing opcode byte)"),
            Self::UnexpectedOpcode { expected, actual } => {
                write!(f, "expected opcode 0x{expected:02x}, got {actual:?}")
            }
            Self::InvalidCount { field, count } => {
                write!(f, "invalid count {count} for field '{field}'")
            }
            Self::InvalidLength { expected, actual } => {
                write!(f, "expected packet length {expected}, got {actual}")
            }
            Self::InvalidField { field, value } => {
                write!(f, "invalid value {value} for field '{field}'")
            }
            Self::InvalidPadding => write!(f, "trailing padding bytes must be zero"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<WireError> for DecodeError {
    fn from(value: WireError) -> Self {
        Self::Wire(value)
    }
}

fn begin_decode(buf: &[u8], expected_opcode: u8) -> Result<PacketReader<'_>, DecodeError> {
    let Some(&actual) = buf.first() else {
        return Err(DecodeError::EmptyFrame);
    };
    if actual != expected_opcode {
        return Err(DecodeError::UnexpectedOpcode {
            expected: expected_opcode,
            actual: Some(actual),
        });
    }
    Ok(PacketReader::new(buf))
}

fn checked_count(
    raw: i32,
    field: &'static str,
    remaining_bytes: usize,
    min_entry_bytes: usize,
) -> Result<usize, DecodeError> {
    if raw < 0 {
        return Err(DecodeError::InvalidCount {
            field,
            count: i64::from(raw),
        });
    }
    let count = raw as usize;
    let max_possible = remaining_bytes.checked_div(min_entry_bytes).unwrap_or(0);
    if count > max_possible {
        return Err(DecodeError::InvalidCount {
            field,
            count: i64::from(raw),
        });
    }
    Ok(count)
}

/// Minimal little-endian `u32`-limb unsigned bigint for raw 1024-bit RSA public-key encryption.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct BigUint {
    limbs: Vec<u32>,
}

impl Ord for BigUint {
    fn cmp(&self, other: &Self) -> Ordering {
        match self.limbs.len().cmp(&other.limbs.len()) {
            Ordering::Equal => {
                for (&a, &b) in self.limbs.iter().rev().zip(other.limbs.iter().rev()) {
                    match a.cmp(&b) {
                        Ordering::Equal => continue,
                        non_eq => return non_eq,
                    }
                }
                Ordering::Equal
            }
            non_eq => non_eq,
        }
    }
}

impl PartialOrd for BigUint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl BigUint {
    fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    fn from_u32(v: u32) -> Self {
        if v == 0 {
            Self::zero()
        } else {
            Self { limbs: vec![v] }
        }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    fn bit_len(&self) -> usize {
        match self.limbs.last() {
            Some(&top) => (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
            None => 0,
        }
    }

    fn bit(&self, idx: usize) -> bool {
        let limb_idx = idx / 32;
        let bit_offset = idx % 32;
        self.limbs
            .get(limb_idx)
            .is_some_and(|&limb| ((limb >> bit_offset) & 1) != 0)
    }

    fn shl1_with_bit(&mut self, low_bit: bool) {
        let mut carry = u32::from(low_bit);
        for limb in &mut self.limbs {
            let next_carry = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = next_carry;
        }
        if carry != 0 {
            self.limbs.push(carry);
        }
    }

    fn sub_assign(&mut self, other: &Self) {
        let mut borrow = 0i64;
        for (i, limb) in self.limbs.iter_mut().enumerate() {
            let rhs = i64::from(other.limbs.get(i).copied().unwrap_or(0));
            let diff = i64::from(*limb) - rhs - borrow;
            if diff < 0 {
                *limb = (diff + (1i64 << 32)) as u32;
                borrow = 1;
            } else {
                *limb = diff as u32;
                borrow = 0;
            }
        }
        self.trim();
    }

    fn from_be_bytes(bytes: &[u8]) -> Self {
        let mut limbs = Vec::with_capacity(bytes.len().div_ceil(4));
        for chunk in bytes.rchunks(4) {
            let mut word = 0u32;
            for &b in chunk {
                word = (word << 8) | u32::from(b);
            }
            limbs.push(word);
        }
        let mut out = Self { limbs };
        out.trim();
        out
    }

    fn to_be_bytes_padded(&self, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        let mut pos = len;
        for &limb in &self.limbs {
            for shift in [0u32, 8, 16, 24] {
                if pos == 0 {
                    return out;
                }
                pos -= 1;
                out[pos] = ((limb >> shift) & 0xff) as u8;
            }
        }
        out
    }

    fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut out = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in other.limbs.iter().enumerate() {
                let prod = u64::from(a) * u64::from(b) + u64::from(out[i + j]) + carry;
                out[i + j] = prod as u32;
                carry = prod >> 32;
            }
            out[i + other.limbs.len()] = carry as u32;
        }
        let mut res = Self { limbs: out };
        res.trim();
        res
    }

    fn div_rem(&self, divisor: &Self) -> Option<(Self, Self)> {
        if divisor.is_zero() {
            return None;
        }
        if self < divisor {
            return Some((Self::zero(), self.clone()));
        }
        let total_bits = self.bit_len();
        let mut q_limbs = vec![0u32; self.limbs.len()];
        let mut rem = Self {
            limbs: Vec::with_capacity(divisor.limbs.len() + 1),
        };
        for bit_idx in (0..total_bits).rev() {
            rem.shl1_with_bit(self.bit(bit_idx));
            if &rem >= divisor {
                rem.sub_assign(divisor);
                q_limbs[bit_idx / 32] |= 1u32 << (bit_idx % 32);
            }
        }
        let mut quotient = Self { limbs: q_limbs };
        quotient.trim();
        rem.trim();
        Some((quotient, rem))
    }

    fn mod_pow(base: &Self, exp: &Self, modulus: &Self) -> Option<Self> {
        if modulus.is_zero() {
            return None;
        }
        if modulus == &Self::from_u32(1) {
            return Some(Self::zero());
        }
        let mut result = Self::from_u32(1);
        let (_, mut cur) = base.div_rem(modulus)?;
        let exp_bits = exp.bit_len();
        for bit_idx in 0..exp_bits {
            if exp.bit(bit_idx) {
                let (_, rem) = result.mul(&cur).div_rem(modulus)?;
                result = rem;
            }
            if bit_idx + 1 < exp_bits {
                let (_, rem) = cur.mul(&cur).div_rem(modulus)?;
                cur = rem;
            }
        }
        Some(result)
    }
}

/// Applies the 4-step L2 C4 RSA modulus scrambler (used in tests and reference checks).
pub fn scramble_rsa_modulus(modulus: &[u8; RSA_MODULUS_BYTES]) -> [u8; RSA_MODULUS_BYTES] {
    let mut m = *modulus;
    for i in 0..4 {
        m.swap(i, 0x4d + i);
    }
    for i in 0..0x40 {
        m[i] ^= m[0x40 + i];
    }
    for i in 0..0x04 {
        m[0x0d + i] ^= m[0x34 + i];
    }
    for i in 0..0x40 {
        m[0x40 + i] ^= m[i];
    }
    m
}

/// Exact inverse of [`scramble_rsa_modulus`], restoring the raw 128-byte RSA modulus from `InitLS`.
pub fn unscramble_rsa_modulus(scrambled: &[u8; RSA_MODULUS_BYTES]) -> [u8; RSA_MODULUS_BYTES] {
    let mut m = *scrambled;
    for i in 0..0x40 {
        m[0x40 + i] ^= m[i];
    }
    for i in 0..0x04 {
        m[0x0d + i] ^= m[0x34 + i];
    }
    for i in 0..0x40 {
        m[i] ^= m[0x40 + i];
    }
    for i in 0..4 {
        m.swap(i, 0x4d + i);
    }
    m
}

/// Computes raw RSA modular exponentiation `block^exp mod modulus` (zero padding).
pub fn rsa_mod_pow_raw(
    block: &[u8; RSA_MODULUS_BYTES],
    exp: &[u8],
    modulus: &[u8; RSA_MODULUS_BYTES],
) -> Result<[u8; RSA_MODULUS_BYTES], String> {
    let m = BigUint::from_be_bytes(block);
    let e = BigUint::from_be_bytes(exp);
    let n = BigUint::from_be_bytes(modulus);
    let res =
        BigUint::mod_pow(&m, &e, &n).ok_or_else(|| "RSA modulus must be non-zero".to_string())?;
    let bytes = res.to_be_bytes_padded(RSA_MODULUS_BYTES);
    let mut out = [0u8; RSA_MODULUS_BYTES];
    out.copy_from_slice(&bytes[..RSA_MODULUS_BYTES]);
    Ok(out)
}

/// Builds and raw-RSA-encrypts a 128-byte L2 C4 `AuthLogin` credential block (`e = 65537`).
pub fn rsa_encrypt_login_block(
    modulus: &[u8; RSA_MODULUS_BYTES],
    username: &str,
    password: &str,
) -> Result<[u8; RSA_MODULUS_BYTES], String> {
    if username.is_empty() || username.len() > MAX_LOGIN_USERNAME_LEN {
        return Err(format!(
            "Account name length {} out of valid range 1..={MAX_LOGIN_USERNAME_LEN}",
            username.len()
        ));
    }
    if password.len() > MAX_LOGIN_PASSWORD_LEN {
        return Err(format!(
            "Password length {} exceeds max {MAX_LOGIN_PASSWORD_LEN}",
            password.len()
        ));
    }
    let mut block = [0u8; RSA_MODULUS_BYTES];
    let ub = username.as_bytes();
    let pb = password.as_bytes();
    block[LOGIN_USERNAME_OFFSET..LOGIN_USERNAME_OFFSET + ub.len()].copy_from_slice(ub);
    block[LOGIN_PASSWORD_OFFSET..LOGIN_PASSWORD_OFFSET + pb.len()].copy_from_slice(pb);
    rsa_mod_pow_raw(&block, &RSA_PUBLIC_EXPONENT.to_be_bytes(), modulus)
}

/// Session admission ticket returned by the L2 C4 LoginServer handshake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginTicket {
    pub key1: i32,
    pub key2: i32,
    pub server_id: u8,
    pub game_ip: [u8; 4],
    pub game_port: u16,
}

fn read_frame_exact(stream: &mut TcpStream) -> Result<Vec<u8>, String> {
    let mut len_buf = [0u8; 2];
    stream
        .read_exact(&mut len_buf)
        .map_err(|e| format!("Failed reading L2 frame length: {e}"))?;
    let total = u16::from_le_bytes(len_buf) as usize;
    if total < 2 {
        return Err(format!("Invalid L2 frame length: {total}"));
    }
    let mut body = vec![0u8; total - 2];
    stream
        .read_exact(&mut body)
        .map_err(|e| format!("Failed reading L2 frame body ({} bytes): {e}", total - 2))?;
    Ok(body)
}

fn blowfish_send(
    stream: &mut TcpStream,
    cipher: &BlowfishCipher,
    mut body: Vec<u8>,
) -> Result<(), String> {
    cipher
        .encipher_l2_in_place(&mut body)
        .map_err(|e| format!("Blowfish encrypt failed: {e}"))?;
    let framed =
        frame_packet(&body).ok_or_else(|| "Auth packet exceeded frame limit".to_string())?;
    stream
        .write_all(&framed)
        .map_err(|e| format!("Auth socket write failed: {e}"))?;
    stream
        .flush()
        .map_err(|e| format!("Auth socket flush failed: {e}"))
}

fn blowfish_recv(stream: &mut TcpStream, cipher: &BlowfishCipher) -> Result<Vec<u8>, String> {
    let mut body = read_frame_exact(stream)?;
    cipher
        .decipher_l2_in_place(&mut body)
        .map_err(|e| format!("Blowfish decrypt failed: {e}"))?;
    Ok(body)
}

fn connect_wire_tcp(
    host: &str,
    port: u16,
    is_auth: bool,
    label: &str,
    timeout: Duration,
) -> Result<TcpStream, String> {
    let (eff_host, eff_port) = if host == "127.0.0.1" {
        if let Some(ep) = crate::server_harness::active_external_endpoints() {
            if is_auth {
                (ep.auth_host, ep.auth_port)
            } else {
                (ep.game_host, ep.game_port)
            }
        } else {
            (host.to_string(), port)
        }
    } else {
        (host.to_string(), port)
    };
    let addrs: Vec<SocketAddr> = if let Ok(ip) = eff_host.parse::<std::net::IpAddr>() {
        vec![SocketAddr::new(ip, eff_port)]
    } else {
        std::net::ToSocketAddrs::to_socket_addrs(&(eff_host.as_str(), eff_port))
            .map_err(|e| format!("Failed resolving {label} address {eff_host}:{eff_port}: {e}"))?
            .collect()
    };
    if addrs.is_empty() {
        return Err(format!(
            "Address {eff_host}:{eff_port} for {label} resolved to no socket addresses"
        ));
    }
    let mut last_err = None;
    for addr in &addrs {
        match TcpStream::connect_timeout(addr, timeout) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_err = Some((*addr, e)),
        }
    }
    match last_err {
        Some((addr, err)) => Err(format!(
            "Failed connecting to {label} {eff_host}:{eff_port} (tried {} addr(s), last {addr}): {err}",
            addrs.len()
        )),
        None => Err(format!(
            "Address {eff_host}:{eff_port} for {label} resolved to no socket addresses"
        )),
    }
}

/// Performs the full L2 C4 LoginServer handshake (`InitLS -> AuthGG -> AuthLogin -> ServerList -> GameLogin`).
pub fn authenticate_login_server(
    host: &str,
    auth_port: u16,
    username: &str,
    password: &str,
    blowfish_key: &str,
    timeout: Duration,
) -> Result<LoginTicket, String> {
    let mut stream = connect_wire_tcp(host, auth_port, true, "AuthServer", timeout)?;
    stream
        .set_nodelay(true)
        .map_err(|e| format!("Failed setting TCP_NODELAY on AuthServer socket: {e}"))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| format!("Failed setting read timeout on AuthServer socket: {e}"))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| format!("Failed setting write timeout on AuthServer socket: {e}"))?;

    let raw_key = format!("{blowfish_key}\0");
    let cipher =
        BlowfishCipher::new(raw_key.as_bytes()).map_err(|e| format!("Invalid Blowfish key: {e}"))?;

    // 1. Plaintext InitLS (0x00)
    let init_ls = read_frame_exact(&mut stream)?;
    if init_ls.first().copied() != Some(0x00) {
        return Err(format!(
            "Expected InitLS (0x00), got {:?}",
            init_ls.first()
        ));
    }
    let mut r = PacketReader::new(&init_ls);
    let session_id = r.read_d().map_err(|e| format!("InitLS session_id: {e}"))?;
    let protocol = r.read_d().map_err(|e| format!("InitLS protocol: {e}"))?;
    if protocol != LOGIN_PROTOCOL_VERSION {
        return Err(format!(
            "Unexpected LoginServer protocol version: expected 0x{LOGIN_PROTOCOL_VERSION:08x}, got 0x{protocol:08x}"
        ));
    }
    let scrambled_slice = r
        .read_b(RSA_MODULUS_BYTES)
        .map_err(|e| format!("InitLS modulus: {e}"))?;
    let mut scrambled = [0u8; RSA_MODULUS_BYTES];
    scrambled.copy_from_slice(scrambled_slice);
    let modulus = unscramble_rsa_modulus(&scrambled);

    // 2. AuthGG (0x07 -> 0x0b)
    let mut gg = PacketWriter::new(0x07);
    gg.write_d(session_id)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0);
    blowfish_send(&mut stream, &cipher, gg.finish(true))?;
    let gg_resp = blowfish_recv(&mut stream, &cipher)?;
    if gg_resp.first().copied() != Some(0x0b) {
        return Err(format!(
            "Expected AuthGG reply (0x0b), got {:?}",
            gg_resp.first()
        ));
    }

    // 3. AuthLogin (0x00 -> 0x03 LoginOk / 0x01 LoginFail)
    let encrypted_block = rsa_encrypt_login_block(&modulus, username, password)?;
    let mut login = PacketWriter::with_capacity(0x00, 144);
    login.write_b(&encrypted_block).write_d(session_id);
    blowfish_send(&mut stream, &cipher, login.finish(true))?;
    let login_resp = blowfish_recv(&mut stream, &cipher)?;
    match login_resp.first().copied() {
        Some(0x03) => {}
        Some(0x01) => {
            let code = PacketReader::new(&login_resp)
                .read_c()
                .map(i32::from)
                .unwrap_or(-1);
            return Err(format!(
                "LoginServer rejected AuthLogin with LoginFail code {code}"
            ));
        }
        other => return Err(format!("Unexpected AuthLogin response opcode: {other:?}")),
    }
    let mut lr = PacketReader::new(&login_resp);
    let key1 = lr.read_d().map_err(|e| format!("LoginOk key1: {e}"))?;
    let key2 = lr.read_d().map_err(|e| format!("LoginOk key2: {e}"))?;

    // 4. ServerList (0x05 -> 0x04)
    let mut sl_req = PacketWriter::new(0x05);
    sl_req.write_d(key1).write_d(key2);
    blowfish_send(&mut stream, &cipher, sl_req.finish(true))?;
    let sl_resp = blowfish_recv(&mut stream, &cipher)?;
    if sl_resp.first().copied() != Some(0x04) {
        return Err(format!(
            "Expected ServerList (0x04), got {:?}",
            sl_resp.first()
        ));
    }
    let mut sr = PacketReader::new(&sl_resp);
    let count = sr.read_c().map_err(|e| format!("ServerList count: {e}"))?;
    let _last_server = sr.read_c().map_err(|e| format!("ServerList last: {e}"))?;
    if count == 0 {
        return Err("LoginServer returned empty ServerList".to_string());
    }
    let server_id = sr
        .read_c()
        .map_err(|e| format!("ServerList server_id: {e}"))?;
    let ip_slice = sr.read_b(4).map_err(|e| format!("ServerList ip: {e}"))?;
    let game_ip = [ip_slice[0], ip_slice[1], ip_slice[2], ip_slice[3]];
    let game_port_i32 = sr.read_d().map_err(|e| format!("ServerList port: {e}"))?;
    let game_port = u16::try_from(game_port_i32)
        .map_err(|_| format!("Invalid game port in ServerList: {game_port_i32}"))?;

    // 5. GameLogin (0x02 -> 0x07 PlayOk / 0x06 PlayFail)
    let mut gl_req = PacketWriter::new(0x02);
    gl_req.write_d(key1).write_d(key2).write_c(server_id);
    blowfish_send(&mut stream, &cipher, gl_req.finish(true))?;
    let gl_resp = blowfish_recv(&mut stream, &cipher)?;
    match gl_resp.first().copied() {
        Some(0x07) => Ok(LoginTicket {
            key1,
            key2,
            server_id,
            game_ip,
            game_port,
        }),
        Some(0x06) => {
            let code = PacketReader::new(&gl_resp)
                .read_c()
                .map(i32::from)
                .unwrap_or(-1);
            Err(format!(
                "LoginServer rejected GameLogin with PlayFail code {code}"
            ))
        }
        other => Err(format!(
            "Unexpected GameLogin response opcode: {other:?}"
        )),
    }
}

/// Recorded GameServer packet with monotonic sequence number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedPacket {
    pub seq: u64,
    pub opcode: Option<u8>,
    pub body: Vec<u8>,
}

/// Reusable typed L2 C4 GameServer TCP client with monotonic packet log.
pub struct C4WireClient {
    stream: TcpStream,
    framer: TcpStreamFramer,
    cipher: C4XorCipher,
    packet_log: Vec<LoggedPacket>,
    poll_cursor: usize,
    next_seq: u64,
    actor_id: Option<i32>,
    actor_name: Option<String>,
    actor_loc: (i32, i32, i32),
}

impl C4WireClient {
    /// Authenticates via LoginServer and completes GameServer `ProtocolVersion` + `CipherInit` + `AuthLogin`.
    pub fn authenticate(
        host: &str,
        auth_port: u16,
        game_port_override: Option<u16>,
        username: &str,
        password: &str,
        timeout: Duration,
    ) -> Result<Self, String> {
        let ticket = authenticate_login_server(
            host,
            auth_port,
            username,
            password,
            DEFAULT_BLOWFISH_KEY,
            timeout,
        )?;
        let game_port = game_port_override.unwrap_or(ticket.game_port);
        let mut client = Self::connect_game_server(host, game_port, timeout)?;
        client.game_auth_login(username, ticket.key1, ticket.key2)?;
        Ok(client)
    }

    /// Connects directly to a GameServer configured with `allowDirectZeroAuth = true`,
    /// completing `ProtocolVersion` + `CipherInit` + `AuthLogin(username, 0, 0)` and returning `CharSelectInfo`.
    pub fn connect_direct_zero_auth(
        host: &str,
        game_port: u16,
        username: &str,
        timeout: Duration,
    ) -> Result<(Self, CharSelectInfo), String> {
        let mut client = Self::connect_game_server(host, game_port, timeout)?;
        let since = client.next_seq();
        client.game_auth_login(username, 0, 0)?;
        let info = client.wait_char_select(since, timeout)?;
        Ok((client, info))
    }

    /// Connects to a GameServer and performs `ProtocolVersion (0x00)` + `CipherInit (0x00)`.
    pub fn connect_game_server(
        host: &str,
        game_port: u16,
        timeout: Duration,
    ) -> Result<Self, String> {
        let mut stream = connect_wire_tcp(host, game_port, false, "GameServer", timeout)?;
        stream
            .set_nodelay(true)
            .map_err(|e| format!("Failed setting TCP_NODELAY on GameServer socket: {e}"))?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|e| format!("Failed setting read timeout on GameServer socket: {e}"))?;
        stream
            .set_write_timeout(Some(timeout))
            .map_err(|e| format!("Failed setting write timeout on GameServer socket: {e}"))?;

        let mut pv = PacketWriter::new(0x00);
        pv.write_d(GAME_PROTOCOL_VERSION);
        let pv_framed = frame_packet(&pv.finish(true))
            .ok_or_else(|| "ProtocolVersion exceeded frame limit".to_string())?;
        stream
            .write_all(&pv_framed)
            .map_err(|e| format!("Failed sending ProtocolVersion: {e}"))?;
        stream
            .flush()
            .map_err(|e| format!("Failed flushing ProtocolVersion: {e}"))?;

        let init_body = read_frame_exact(&mut stream)?;
        if init_body.first().copied() != Some(0x00) || init_body.len() < 10 {
            return Err(format!(
                "Expected CipherInit (0x00, >=10B), got opcode={:?} len={}",
                init_body.first(),
                init_body.len()
            ));
        }
        let mut xor_key = [0u8; 8];
        xor_key.copy_from_slice(&init_body[2..10]);
        let mut cipher = C4XorCipher::new(xor_key);
        if xor_key != [0u8; 8] {
            cipher.enable();
        }

        Ok(Self {
            stream,
            framer: TcpStreamFramer::new(),
            cipher,
            packet_log: Vec::new(),
            poll_cursor: 0,
            next_seq: 0,
            actor_id: None,
            actor_name: None,
            actor_loc: (0, 0, 0),
        })
    }

    pub fn actor_id(&self) -> Option<i32> {
        self.actor_id
    }

    pub fn actor_name(&self) -> Option<&str> {
        self.actor_name.as_deref()
    }

    pub fn actor_loc(&self) -> (i32, i32, i32) {
        self.actor_loc
    }

    /// Sends GameServer `AuthLogin (0x08)` (`Sddddd`: username, play_key2, play_key1, login_key1, login_key2, language).
    pub fn game_auth_login(&mut self, username: &str, key1: i32, key2: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x08);
        w.write_s(username)
            .write_d(key2)
            .write_d(key1)
            .write_d(key1)
            .write_d(key2)
            .write_d(0);
        self.send_packet(w)
    }

    /// Sends a raw unframed packet body (encrypting via XOR if enabled).
    /// Checks frame size BEFORE encrypting so an oversize packet never desyncs the XOR cipher.
    pub fn send_raw(&mut self, body: &[u8]) -> Result<(), String> {
        if !l2_c4_protocol::framing::fits_frame(body) {
            return Err("Packet exceeded L2 frame limit".to_string());
        }
        let mut payload = body.to_vec();
        if self.cipher.is_enabled() {
            self.cipher.encrypt_in_place(&mut payload);
        }
        let framed =
            frame_packet(&payload).ok_or_else(|| "Packet exceeded L2 frame limit".to_string())?;
        self.stream
            .write_all(&framed)
            .map_err(|e| format!("GameServer write failed: {e}"))?;
        self.stream
            .flush()
            .map_err(|e| format!("GameServer flush failed: {e}"))
    }

    /// Finalizes a `PacketWriter` with C4 checksum padding and sends it.
    pub fn send_packet(&mut self, writer: PacketWriter) -> Result<(), String> {
        self.send_raw(&writer.finish(true))
    }

    /// Next sequence number that will be assigned to the next received packet.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Read-only view of all packets received so far on this connection.
    pub fn packet_log(&self) -> &[LoggedPacket] {
        &self.packet_log
    }

    /// Returns the next buffered or incoming packet within `timeout`, preserving coalesced frames in order.
    pub fn poll_packet(&mut self, timeout: Duration) -> Result<Option<LoggedPacket>, String> {
        if self.poll_cursor < self.packet_log.len() {
            let pkt = self.packet_log[self.poll_cursor].clone();
            self.poll_cursor += 1;
            return Ok(Some(pkt));
        }

        let deadline = Instant::now().checked_add(timeout);
        let mut frames = Vec::new();
        let mut buf = [0u8; 4096];

        loop {
            if self.framer.pending_bytes() >= 2 {
                self.framer
                    .push_chunk(&[], &mut frames)
                    .map_err(|sz| format!("Invalid GameServer frame size: {sz}"))?;
                if !frames.is_empty() {
                    break;
                }
            }
            let remaining = match deadline {
                Some(d) => d.saturating_duration_since(Instant::now()),
                None => timeout,
            };
            if remaining.is_zero() {
                return Ok(None);
            }
            self.stream
                .set_read_timeout(Some(remaining))
                .map_err(|e| format!("Failed setting read timeout: {e}"))?;
            match self.stream.read(&mut buf) {
                Ok(0) => return Err("GameServer closed TCP connection (EOF)".to_string()),
                Ok(n) => {
                    self.framer
                        .push_chunk(&buf[..n], &mut frames)
                        .map_err(|sz| format!("Invalid GameServer frame size: {sz}"))?;
                    if !frames.is_empty() {
                        break;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                    return Ok(None);
                }
                Err(e) => return Err(format!("GameServer read error: {e}")),
            }
        }

        for frame in frames {
            let raw_body = unframe_body(&frame).map_err(|e| format!("Unframe error: {e}"))?;
            let mut body = raw_body.to_vec();
            if self.cipher.is_enabled() {
                self.cipher.decrypt_in_place(&mut body);
            }
            let logged = LoggedPacket {
                seq: self.next_seq,
                opcode: body.first().copied(),
                body,
            };
            self.track_actor_state(&logged);
            self.next_seq += 1;
            self.packet_log.push(logged);
        }

        if self.poll_cursor < self.packet_log.len() {
            let pkt = self.packet_log[self.poll_cursor].clone();
            self.poll_cursor += 1;
            Ok(Some(pkt))
        } else {
            Ok(None)
        }
    }

    /// Waits until a packet with `seq >= since_seq` satisfies `predicate`, or times out.
    pub fn wait_packet<F>(
        &mut self,
        since_seq: u64,
        timeout: Duration,
        predicate: F,
    ) -> Result<LoggedPacket, String>
    where
        F: Fn(&LoggedPacket) -> bool,
    {
        if let Some(found) = self
            .packet_log
            .iter()
            .find(|p| p.seq >= since_seq && predicate(p))
            .cloned()
        {
            return Ok(found);
        }

        let deadline = Instant::now().checked_add(timeout);
        loop {
            let remaining = match deadline {
                Some(d) => d.saturating_duration_since(Instant::now()),
                None => timeout,
            };
            if remaining.is_zero() {
                return Err(format!(
                    "Timed out waiting for matching packet (since_seq={since_seq}, total_logged={})",
                    self.packet_log.len()
                ));
            }
            let Some(pkt) = self.poll_packet(remaining)? else {
                continue;
            };
            if pkt.seq >= since_seq && predicate(&pkt) {
                return Ok(pkt);
            }
        }
    }

    /// Waits for `CharSelectInfo (0x13)` from the lobby and decodes it.
    pub fn wait_char_select(
        &mut self,
        since_seq: u64,
        timeout: Duration,
    ) -> Result<CharSelectInfo, String> {
        let pkt = self.wait_packet(since_seq, timeout, |p| p.opcode == Some(0x13))?;
        decode_char_select_info(&pkt.body)
            .map_err(|e| format!("Decode CharSelectInfo failed: {e}"))
    }

    /// Sends `CreateNewChar (0x0b)` and awaits `CharCreateOk (0x19)` + refreshed `CharSelectInfo (0x13)`.
    #[allow(clippy::too_many_arguments)]
    pub fn create_char(
        &mut self,
        name: &str,
        race: i32,
        sex: i32,
        class_id: i32,
        hair: i32,
        hair_color: i32,
        face: i32,
        timeout: Duration,
    ) -> Result<CharSelectInfo, String> {
        let since = self.next_seq();
        let mut w = PacketWriter::new(0x0b);
        w.write_s(name)
            .write_d(race)
            .write_d(sex)
            .write_d(class_id)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(hair)
            .write_d(hair_color)
            .write_d(face);
        self.send_packet(w)?;
        let resp =
            self.wait_packet(since, timeout, |p| matches!(p.opcode, Some(0x19 | 0x1a)))?;
        if resp.opcode == Some(0x1a) {
            let code = PacketReader::new(&resp.body).read_d().unwrap_or(-1);
            return Err(format!("CharCreateFail returned code {code}"));
        }
        self.wait_char_select(resp.seq + 1, timeout)
    }

    /// Sends `CreateNewChar (0x0b)` and asserts it fails with `CharCreateFail (0x1a)`,
    /// returning the server error code.
    #[allow(clippy::too_many_arguments)]
    pub fn create_char_expect_fail(
        &mut self,
        name: &str,
        race: i32,
        sex: i32,
        class_id: i32,
        hair: i32,
        hair_color: i32,
        face: i32,
        timeout: Duration,
    ) -> Result<i32, String> {
        let since = self.next_seq();
        let mut w = PacketWriter::new(0x0b);
        w.write_s(name)
            .write_d(race)
            .write_d(sex)
            .write_d(class_id)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(hair)
            .write_d(hair_color)
            .write_d(face);
        self.send_packet(w)?;
        let resp =
            self.wait_packet(since, timeout, |p| matches!(p.opcode, Some(0x19 | 0x1a)))?;
        if resp.opcode == Some(0x19) {
            return Err(format!(
                "Expected CharCreateFail (0x1a) for '{name}' (race={race}, class={class_id}), but CharCreateOk (0x19) succeeded"
            ));
        }
        PacketReader::new(&resp.body)
            .read_d()
            .map_err(|e| format!("Malformed CharCreateFail (0x1a) payload: {e}"))
    }

    /// Sends `CharDelete (0x0c)` and strictly awaits `CharDeleteOk (0x23)` followed by
    /// a refreshed `CharSelectInfo (0x13)`.
    pub fn delete_char(&mut self, slot: i32, timeout: Duration) -> Result<CharSelectInfo, String> {
        let since = self.next_seq();
        let mut w = PacketWriter::new(0x0c);
        w.write_d(slot);
        self.send_packet(w)?;
        let ok_pkt = self.wait_packet(since, timeout, |p| p.opcode == Some(0x23))
            .map_err(|e| format!("CharDelete (0x0c) slot={slot} missing CharDeleteOk (0x23): {e}"))?;
        self.wait_char_select(ok_pkt.seq.saturating_add(1), timeout)
    }

    /// Sends `RequestRestart (0x46)` from in-world and strictly awaits `RestartResponse (0x5f)`
    /// (`ok == 1`) followed by a refreshed `CharSelectInfo (0x13)`.
    pub fn restart_to_lobby(&mut self, timeout: Duration) -> Result<CharSelectInfo, String> {
        let since = self.next_seq();
        self.send_packet(PacketWriter::new(0x46))?;
        let resp = self.wait_packet(since, timeout, |p| p.opcode == Some(0x5f))
            .map_err(|e| format!("RequestRestart (0x46) missing RestartResponse (0x5f): {e}"))?;
        let ok_flag = PacketReader::new(&resp.body)
            .read_d()
            .map_err(|e| format!("Malformed RestartResponse (0x5f): {e}"))?;
        if ok_flag != 1 {
            return Err(format!("RestartResponse (0x5f) rejected restart with code {ok_flag}"));
        }
        self.actor_id = None;
        self.actor_name = None;
        self.actor_loc = (0, 0, 0);
        self.wait_char_select(resp.seq.saturating_add(1), timeout)
    }

    fn track_actor_state(&mut self, pkt: &LoggedPacket) {
        match pkt.opcode {
            Some(0x04) => {
                if let Ok(ui) = decode_user_info_header(&pkt.body) {
                    if self.actor_id.is_none() || self.actor_id == ui.object_id {
                        self.actor_loc = (ui.x, ui.y, ui.z);
                        if ui.object_id.is_some() {
                            self.actor_id = ui.object_id;
                        }
                        if ui.name.is_some() {
                            self.actor_name = ui.name;
                        }
                    }
                }
            }
            Some(0x28) => {
                if let Ok(tp) = decode_teleport_to_location(&pkt.body) {
                    if self.actor_id == Some(tp.target_id) {
                        self.actor_loc = (tp.x, tp.y, tp.z);
                    }
                }
            }
            _ => {}
        }
    }

    /// Returns all packets received with `seq >= since_seq`.
    pub fn packets_from(&self, since_seq: u64) -> impl Iterator<Item = &LoggedPacket> {
        self.packet_log.iter().filter(move |p| p.seq >= since_seq)
    }

    /// Drains any already-queued incoming packets until `duration` elapses (ignoring timeouts).
    pub fn pump(&mut self, duration: Duration) {
        let deadline = Instant::now() + duration;
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let remaining = deadline - now;
            match self.poll_packet(remaining) {
                Ok(Some(_)) => continue,
                Ok(None) | Err(_) => break,
            }
        }
    }

    /// Sends `CharSelected (0x0d)`, awaits `0x15`, then sends `EnterWorld (0x03)` and awaits `UserInfo (0x04)`.
    pub fn enter_world(&mut self, slot: i32, timeout: Duration) -> Result<UserInfoPacket, String> {
        self.enter_world_wait_items(slot, false, timeout)
    }

    /// Same as `enter_world`, optionally also waiting for `ItemsList (0x1b)`.
    pub fn enter_world_wait_items(
        &mut self,
        slot: i32,
        wait_items: bool,
        timeout: Duration,
    ) -> Result<UserInfoPacket, String> {
        let since = self.next_seq();
        let mut sel = PacketWriter::new(0x0d);
        sel.write_d(slot);
        self.send_packet(sel)?;
        let _ = self.wait_packet(since, timeout, |p| p.opcode == Some(0x15))?;

        self.actor_id = None;
        self.actor_name = None;
        self.actor_loc = (0, 0, 0);
        let ew_since = self.next_seq();
        self.send_packet(PacketWriter::new(0x03))?;
        let ui_pkt = self.wait_packet(ew_since, timeout, |p| p.opcode == Some(0x04))?;
        if wait_items {
            let _ = self.wait_packet(ew_since, timeout, |p| p.opcode == Some(0x1b))?;
        }
        decode_user_info(&ui_pkt.body).map_err(|e| format!("Decode UserInfo failed: {e}"))
    }

    /// Sends `Say2 (0x38)` chat message.
    pub fn say(&mut self, text: &str, kind: i32, target: Option<&str>) -> Result<(), String> {
        let mut w = PacketWriter::new(0x38);
        w.write_s(text).write_d(kind);
        if kind == 2 {
            w.write_s(target.unwrap_or(""));
        }
        self.send_packet(w)
    }

    /// Sends `RequestBypassToServer (0x21)`.
    pub fn bypass(&mut self, command: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x21);
        w.write_s(command);
        self.send_packet(w)
    }

    /// Sends `UseItem (0x14)`.
    pub fn use_item(&mut self, object_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x14);
        w.write_d(object_id).write_d(0);
        self.send_packet(w)
    }

    /// Sends `RequestEnchantItem (0x58)`.
    pub fn enchant_item(&mut self, target_object_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x58);
        w.write_d(target_object_id);
        self.send_packet(w)
    }

    /// Sends `RequestMagicSkillUse (0x2f)`.
    pub fn skill_use(&mut self, skill_id: i32, ctrl: bool, shift: bool) -> Result<(), String> {
        let mut w = PacketWriter::new(0x2f);
        w.write_d(skill_id)
            .write_d(i32::from(ctrl))
            .write_c(u8::from(shift));
        self.send_packet(w)
    }

    /// Sends `MoveBackwardToLocation (0x01)`.
    pub fn walk(
        &mut self,
        to_x: i32,
        to_y: i32,
        to_z: i32,
        from_x: i32,
        from_y: i32,
        from_z: i32,
    ) -> Result<(), String> {
        let mut w = PacketWriter::new(0x01);
        w.write_d(to_x)
            .write_d(to_y)
            .write_d(to_z)
            .write_d(from_x)
            .write_d(from_y)
            .write_d(from_z)
            .write_d(1);
        self.send_packet(w)
    }

    /// Sends `ValidatePosition (0x48)`.
    pub fn validate_position(
        &mut self,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        vehicle_id: i32,
    ) -> Result<(), String> {
        let mut w = PacketWriter::new(0x48);
        w.write_d(loc_x)
            .write_d(loc_y)
            .write_d(loc_z)
            .write_d(head)
            .write_d(vehicle_id);
        self.send_packet(w)
    }

    /// Sends `Action (0x04)`.
    pub fn action(
        &mut self,
        object_id: i32,
        x: i32,
        y: i32,
        z: i32,
        shift: bool,
    ) -> Result<(), String> {
        let mut w = PacketWriter::new(0x04);
        w.write_d(object_id)
            .write_d(x)
            .write_d(y)
            .write_d(z)
            .write_c(u8::from(shift));
        self.send_packet(w)
    }

    /// Sends `AttackRequest (0x0a)`.
    pub fn attack(
        &mut self,
        object_id: i32,
        x: i32,
        y: i32,
        z: i32,
        shift: bool,
    ) -> Result<(), String> {
        let mut w = PacketWriter::new(0x0a);
        w.write_d(object_id)
            .write_d(x)
            .write_d(y)
            .write_d(z)
            .write_c(u8::from(shift));
        self.send_packet(w)
    }

    /// Sends `RequestRestartPoint (0x6d)`.
    pub fn restart_point(&mut self, point_type: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x6d);
        w.write_d(point_type);
        self.send_packet(w)
    }

    /// Sends `RequestJoinParty (0x29)`.
    pub fn ask_for_team_up(&mut self, name: &str, distribution: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x29);
        w.write_s(name).write_d(distribution);
        self.send_packet(w)
    }

    /// Sends `RequestAnswerJoinParty (0x2a)`.
    pub fn answer_for_team_up(&mut self, answer: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x2a);
        w.write_d(answer);
        self.send_packet(w)
    }

    /// Sends `RequestWithDrawalParty (0x2b)`.
    pub fn dismiss_party(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x2b))
    }

    /// Sends `RequestOustPartyMember (0x2c)`.
    pub fn oust_party_member(&mut self, name: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x2c);
        w.write_s(name);
        self.send_packet(w)
    }

    /// Sends `RequestDismissParty (0x2d)`.
    pub fn request_dismiss_party(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x2d))
    }

    /// Sends `TradeRequest (0x15)`.
    pub fn trade_request(&mut self, target_object_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x15);
        w.write_d(target_object_id);
        self.send_packet(w)
    }

    /// Sends `AnswerTradeRequest (0x44)`.
    pub fn answer_trade_request(&mut self, response: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x44);
        w.write_d(response);
        self.send_packet(w)
    }

    /// Sends `AddTradeItem (0x16)`.
    pub fn add_trade_item(&mut self, object_id: i32, count: i32, trade_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x16);
        w.write_d(trade_id).write_d(object_id).write_d(count);
        self.send_packet(w)
    }

    /// Sends `TradeDone (0x17)`.
    pub fn trade_done(&mut self, response: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x17);
        w.write_d(response);
        self.send_packet(w)
    }

    /// Sends `TrashItem` / `RequestDestroyItem` (`0x59`).
    pub fn trash_item(&mut self, object_id: i32, count: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x59);
        w.write_d(object_id).write_d(count);
        self.send_packet(w)
    }

    /// Sends `RequestSkillList` (`0x3f`), triggering `ExStorageMaxCount` + `SkillsList`.
    pub fn request_skill_list(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x3f))
    }

    /// Sends `RequestSkillCoolTime` (`0x9d`), triggering `SkillCoolTime` (`0xc1`).
    pub fn request_skill_cool_time(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x9d))
    }

    /// Sends `DropItem (0x12)`.
    pub fn drop_item(
        &mut self,
        object_id: i32,
        count: i32,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
    ) -> Result<(), String> {
        let mut w = PacketWriter::new(0x12);
        w.write_d(object_id)
            .write_d(count)
            .write_d(loc_x)
            .write_d(loc_y)
            .write_d(loc_z);
        self.send_packet(w)
    }

    /// Sends `SetPrivateStoreListSell (0x74)`.
    /// Each row is `(object_id, count, price)`.
    pub fn set_private_store_list_sell(
        &mut self,
        package_sale: bool,
        rows: &[(i32, i32, i32)],
    ) -> Result<(), String> {
        let count = i32::try_from(rows.len())
            .map_err(|_| format!("private store sell row count overflow: {}", rows.len()))?;
        let mut w = PacketWriter::new(0x74);
        w.write_d(i32::from(package_sale)).write_d(count);
        for &(oid, qty, price) in rows {
            w.write_d(oid).write_d(qty).write_d(price);
        }
        self.send_packet(w)
    }

    /// Sends `SetPrivateStoreMsgSell (0x77)`.
    pub fn set_private_store_msg_sell(&mut self, title: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x77);
        w.write_s(title);
        self.send_packet(w)
    }

    /// Sends `RequestPrivateStoreManageBuy (0x90)`.
    pub fn private_store_manage_buy(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x90))
    }

    /// Sends `SetPrivateStoreListBuy (0x91)`.
    /// Each row is `(self_id, enchant, qty, price)`.
    pub fn set_private_store_list_buy(
        &mut self,
        rows: &[(i32, i16, i32, i32)],
    ) -> Result<(), String> {
        let count = i32::try_from(rows.len())
            .map_err(|_| format!("private store buy list row count overflow: {}", rows.len()))?;
        let mut w = PacketWriter::new(0x91);
        w.write_d(count);
        for &(self_id, enchant, qty, price) in rows {
            w.write_d(self_id)
                .write_h(enchant)
                .write_h(0)
                .write_d(qty)
                .write_d(price);
        }
        self.send_packet(w)
    }

    /// Sends `RequestPrivateStoreQuitBuy (0x93)`.
    pub fn private_store_quit_buy(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x93))
    }

    /// Sends `SetPrivateStoreMsgBuy (0x94)`.
    pub fn set_private_store_msg_buy(&mut self, title: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x94);
        w.write_s(title);
        self.send_packet(w)
    }

    /// Sends `RequestPrivateStoreSell (0x96)`.
    /// Each row is `(object_id, self_id, qty, price)`.
    pub fn private_store_sell(
        &mut self,
        merchant_id: i32,
        rows: &[(i32, i32, i32, i32)],
    ) -> Result<(), String> {
        let count = i32::try_from(rows.len())
            .map_err(|_| format!("private store sell row count overflow: {}", rows.len()))?;
        let mut w = PacketWriter::new(0x96);
        w.write_d(merchant_id).write_d(count);
        for &(object_id, self_id, qty, price) in rows {
            w.write_d(object_id)
                .write_d(self_id)
                .write_h(0)
                .write_h(0)
                .write_d(qty)
                .write_d(price);
        }
        self.send_packet(w)
    }

    /// Sends `RequestPrivateStoreBuy (0x79)`.
    /// Each row is `(object_id, amount, price)`.
    pub fn private_store_buy(
        &mut self,
        merchant_id: i32,
        rows: &[(i32, i32, i32)],
    ) -> Result<(), String> {
        let count = i32::try_from(rows.len())
            .map_err(|_| format!("private store buy row count overflow: {}", rows.len()))?;
        let mut w = PacketWriter::new(0x79);
        w.write_d(merchant_id).write_d(count);
        for &(oid, amount, price) in rows {
            w.write_d(oid).write_d(amount).write_d(price);
        }
        self.send_packet(w)
    }

    /// Sends `ClanWarDeclare (0x4d)` without 8-byte block padding or checksum to match server's exact-length `decode_clan_war_name`.
    pub fn clan_war_declare(&mut self, target_clan_name: &str) -> Result<(), String> {
        self.send_raw(&encode_clan_war_declare_raw(target_clan_name))
    }

    /// Sends `ClanWarWithdraw (0x4f)` without 8-byte block padding or checksum.
    pub fn clan_war_withdraw(&mut self, target_clan_name: &str) -> Result<(), String> {
        let mut raw = encode_clan_war_declare_raw(target_clan_name);
        if let Some(op) = raw.first_mut() {
            *op = 0x4f;
        }
        self.send_raw(&raw)
    }

    /// Sends `QuestList (0x63)`.
    pub fn quest_list(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x63))
    }

    /// Sends `QuestAbort (0x64)`.
    pub fn quest_abort(&mut self, quest_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x64);
        w.write_d(quest_id);
        self.send_packet(w)
    }

    /// Sends `MultiSellChoose (0xa7)`.
    pub fn multisell_choose(&mut self, list_id: i32, entry_id: i32, amount: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xa7);
        w.write_d(list_id).write_d(entry_id).write_d(amount);
        self.send_packet(w)
    }

    /// Sends `RequestAcquireSkillInfo (0x6b)`.
    pub fn acquire_skill_info(&mut self, skill_id: i32, level: i32, skill_type: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x6b);
        w.write_d(skill_id).write_d(level).write_d(skill_type);
        self.send_packet(w)
    }

    /// Sends `RequestAcquireSkill (0x6c)`.
    pub fn acquire_skill(&mut self, skill_id: i32, level: i32, skill_type: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x6c);
        w.write_d(skill_id).write_d(level).write_d(skill_type);
        self.send_packet(w)
    }

    /// Sends `RequestSsqStatus (0xc7)` for pages `1..=4`.
    pub fn request_ssq_status(&mut self, page: u8) -> Result<(), String> {
        let mut w = PacketWriter::new(0xc7);
        w.write_c(page);
        self.send_packet(w)
    }

    /// Sends `PetRename (0x89)`.
    pub fn pet_rename(&mut self, name: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x89);
        w.write_s(name);
        self.send_packet(w)
    }

    /// Sends `PetUseItem (0x8a)`.
    pub fn pet_use_item(&mut self, object_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x8a);
        w.write_d(object_id);
        self.send_packet(w)
    }

    /// Sends `PetDepositItem (0x8b)`.
    pub fn pet_deposit_item(&mut self, object_id: i32, amount: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x8b);
        w.write_d(object_id).write_d(amount);
        self.send_packet(w)
    }

    /// Sends `PetWithdrawItem (0x8c)`.
    pub fn pet_withdraw_item(&mut self, object_id: i32, amount: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x8c);
        w.write_d(object_id).write_d(amount).write_d(0);
        self.send_packet(w)
    }

    /// Sends `ExtendedAutoSoulShot` (`0xd0`, sub `0x05`).
    pub fn auto_soulshot(&mut self, item_id: i32, enabled: bool) -> Result<(), String> {
        let mut w = PacketWriter::new(0xd0);
        w.write_h(5).write_d(item_id).write_d(i32::from(enabled));
        self.send_packet(w)
    }

    /// Sends `RequestExEnchantSkillInfo` (`0xd0`, sub `0x06`).
    pub fn ex_enchant_skill_info(&mut self, skill_id: i32, skill_level: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xd0);
        w.write_h(6).write_d(skill_id).write_d(skill_level);
        self.send_packet(w)
    }

    /// Sends `RequestExEnchantSkill` (`0xd0`, sub `0x07`).
    pub fn ex_enchant_skill(&mut self, skill_id: i32, skill_level: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xd0);
        w.write_h(7).write_d(skill_id).write_d(skill_level);
        self.send_packet(w)
    }

    /// Sends `ActionUse (0x45)`.
    pub fn action_use(&mut self, action_id: i32, ctrl: bool, shift: bool) -> Result<(), String> {
        let mut w = PacketWriter::new(0x45);
        w.write_d(action_id)
            .write_d(i32::from(ctrl))
            .write_c(u8::from(shift));
        self.send_packet(w)
    }

    /// Sends `SocialAction (0x1b)`.
    pub fn social_action(&mut self, action_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x1b);
        w.write_d(action_id);
        self.send_packet(w)
    }

    /// Sends `ChangeWaitType (0x1d)` (`0`=sit, `1`=stand).
    pub fn change_wait_type(&mut self, wait_type: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x1d);
        w.write_d(wait_type);
        self.send_packet(w)
    }

    /// Sends `RequestFriendInvite (0x5e)`.
    pub fn friend_invite(&mut self, name: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x5e);
        w.write_s(name);
        self.send_packet(w)
    }

    /// Sends `RequestAnswerFriendInvite (0x5f)`.
    pub fn answer_friend_invite(&mut self, response: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x5f);
        w.write_d(response);
        self.send_packet(w)
    }

    /// Sends `RequestFriendList (0x60)`.
    pub fn request_friend_list(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x60))
    }

    /// Sends `RequestFriendDel (0x61)`.
    pub fn friend_del(&mut self, name: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x61);
        w.write_s(name);
        self.send_packet(w)
    }

    /// Sends `RequestBlock (0xa0)`.
    pub fn request_block(&mut self, kind: i32, name: Option<&str>) -> Result<(), String> {
        let mut w = PacketWriter::new(0xa0);
        w.write_d(kind);
        if let Some(n) = name {
            w.write_s(n);
        }
        self.send_packet(w)
    }


    /// Sends `RequestAddShortCut (0x33)`.
    pub fn add_shortcut(&mut self, kind: i32, slot: i32, id: i32, unknown: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x33);
        w.write_d(kind).write_d(slot).write_d(id).write_d(unknown);
        self.send_packet(w)
    }

    /// Sends `RequestDeleteShortCut (0x35)`.
    pub fn remove_shortcut(&mut self, slot: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x35);
        w.write_d(slot);
        self.send_packet(w)
    }

    /// Sends `RequestMakeMacro (0xc1)`.
    pub fn macro_make(
        &mut self,
        id: i32,
        name: &str,
        descr: &str,
        acronym: &str,
        icon: u8,
        commands: &[(u8, u8, i32, u8, &str)],
    ) -> Result<(), String> {
        let count = u8::try_from(commands.len())
            .map_err(|_| format!("macro command count exceeds u8: {}", commands.len()))?;
        let mut w = PacketWriter::new(0xc1);
        w.write_d(id)
            .write_s(name)
            .write_s(descr)
            .write_s(acronym)
            .write_c(icon)
            .write_c(count);
        for &(entry, cmd_type, d1, d2, cmd) in commands {
            w.write_c(entry)
                .write_c(cmd_type)
                .write_d(d1)
                .write_c(d2)
                .write_s(cmd);
        }
        self.send_packet(w)
    }

    /// Sends `RequestDeleteMacro (0xc2)`.
    pub fn macro_delete(&mut self, macro_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xc2);
        w.write_d(macro_id);
        self.send_packet(w)
    }

    /// Sends `RequestShowBoard (0x57)`.
    pub fn request_show_board(&mut self) -> Result<(), String> {
        let mut w = PacketWriter::new(0x57);
        w.write_d(0);
        self.send_packet(w)
    }

    /// Sends `RequestPetition (0x7f)`.
    pub fn request_petition(&mut self, content: &str, kind: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x7f);
        w.write_s(content).write_d(kind);
        self.send_packet(w)
    }

    /// Sends `RequestPetitionCancel (0x80)`.
    pub fn request_petition_cancel(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x80))
    }

    /// Sends `RequestGMList (0x81)`.
    pub fn request_gm_list(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x81))
    }

    /// Sends `Recommend (0xb9)`.
    pub fn recommend(&mut self, target_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xb9);
        w.write_d(target_id);
        self.send_packet(w)
    }

    /// Sends `MoveToLocation (0x01)`.
    pub fn move_to(
        &mut self,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        src_x: i32,
        src_y: i32,
        src_z: i32,
    ) -> Result<(), String> {
        let mut w = PacketWriter::new(0x01);
        w.write_d(dst_x)
            .write_d(dst_y)
            .write_d(dst_z)
            .write_d(src_x)
            .write_d(src_y)
            .write_d(src_z)
            .write_d(1);
        self.send_packet(w)
    }

    /// Sends `StopMove (0x36)`.
    pub fn stop_move(&mut self, x: i32, y: i32, z: i32, head: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x36);
        w.write_d(x).write_d(y).write_d(z).write_d(head);
        self.send_packet(w)
    }

    /// Sends `RequestJoinPledge (0x24)`.
    pub fn request_join_pledge(&mut self, target_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x24);
        w.write_d(target_id);
        self.send_packet(w)
    }

    /// Sends `RequestAnswerJoinPledge (0x25)`.
    pub fn request_answer_join_pledge(&mut self, answer: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x25);
        w.write_d(answer);
        self.send_packet(w)
    }

    /// Sends `RequestPledgePower (0xc0)`.
    pub fn pledge_power(&mut self, member_id: i32, action: i32, privileges: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xc0);
        w.write_d(member_id).write_d(action);
        if action == 3 {
            w.write_d(privileges);
        }
        self.send_packet(w)
    }

    /// Sends `RequestWithdrawalPledge (0x26)`.
    pub fn request_withdrawal_pledge(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x26))
    }

    /// Sends `RequestJoinAlly (0x82)`.
    pub fn request_join_ally(&mut self, target_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x82);
        w.write_d(target_id);
        self.send_packet(w)
    }

    /// Sends `RequestAnswerJoinAlly (0x83)`.
    pub fn request_answer_join_ally(&mut self, answer: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x83);
        w.write_d(answer);
        self.send_packet(w)
    }

    /// Sends `RequestWithdrawalAlly (0x84)`.
    pub fn request_withdrawal_ally(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x84))
    }

    /// Sends `RequestOustAlly (0x85)`.
    pub fn request_oust_ally(&mut self, clan_name: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x85);
        w.write_s(clan_name);
        self.send_packet(w)
    }

    /// Sends `RequestDismissAlly (0x86)`.
    pub fn request_dismiss_ally(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x86))
    }

    /// Sends `RequestSetAllyCrest (0x87)`.
    pub fn request_set_ally_crest(&mut self, data: &[u8]) -> Result<(), String> {
        let len_i32 = i32::try_from(data.len())
            .map_err(|_| format!("ally crest length overflow: {}", data.len()))?;
        let mut w = PacketWriter::with_capacity(0x87, 8 + data.len());
        w.write_d(len_i32).write_b(data);
        self.send_packet(w)
    }

    /// Sends `RequestAllyCrest (0x88)`.
    pub fn request_ally_crest(&mut self, crest_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x88);
        w.write_d(crest_id);
        self.send_packet(w)
    }

    /// Sends `RequestAllyInfo (0x8e)`.
    pub fn request_ally_info(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0x8e))
    }

    /// Sends `RestartPoint (0x6d)`.
    pub fn request_restart_point(&mut self, location: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x6d);
        w.write_d(location);
        self.send_packet(w)
    }

    /// Sends `RequestOustPledgeMember (0x27)`.
    pub fn request_oust_pledge_member(&mut self, name: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0x27);
        w.write_s(name);
        self.send_packet(w)
    }

    /// Sends `RequestSetPledgeCrest (0x53)`.
    pub fn request_set_pledge_crest(&mut self, data: &[u8]) -> Result<(), String> {
        let len_i32 = i32::try_from(data.len())
            .map_err(|_| format!("crest length overflow: {}", data.len()))?;
        let mut w = PacketWriter::with_capacity(0x53, 8 + data.len());
        w.write_d(len_i32).write_b(data);
        self.send_packet(w)
    }

    /// Sends `ChangePartyLeader` (`0xd0:0x0004`, `ReplyHandOverPartyMaster`).
    pub fn change_party_leader(&mut self, name: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0xd0);
        w.write_h(0x0004).write_s(name);
        self.send_packet(w)
    }

    /// Sends `DlgAnswer (0xc5)` in response to `ConfirmDlg (0xed)`.
    pub fn confirm_dlg_answer(
        &mut self,
        message_id: i32,
        answer: i32,
        _requester_id: i32,
    ) -> Result<(), String> {
        let mut w = PacketWriter::new(0xc5);
        w.write_d(message_id).write_d(answer);
        self.send_packet(w)
    }

    /// Sends `HennaList (0xba)`.
    pub fn henna_list(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0xba))
    }

    /// Sends `HennaItemInfo (0xbb)`.
    pub fn henna_item_info(&mut self, symbol_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xbb);
        w.write_d(symbol_id);
        self.send_packet(w)
    }

    /// Sends `HennaEquip (0xbc)`.
    pub fn henna_equip(&mut self, symbol_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xbc);
        w.write_d(symbol_id);
        self.send_packet(w)
    }

    /// Sends `HennaRemoveList (0xbd)`.
    pub fn henna_remove_list(&mut self) -> Result<(), String> {
        self.send_packet(PacketWriter::new(0xbd))
    }

    /// Sends `HennaItemRemoveInfo (0xbe)`.
    pub fn henna_item_remove_info(&mut self, symbol_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xbe);
        w.write_d(symbol_id);
        self.send_packet(w)
    }

    /// Sends `HennaRemove (0xbf)`.
    pub fn henna_remove(&mut self, symbol_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xbf);
        w.write_d(symbol_id);
        self.send_packet(w)
    }

    /// Sends `WarehouseDeposit (0x31)` exact-length frame (`5 + count * 8`).
    pub fn warehouse_deposit_items(&mut self, pairs: &[(i32, i32)]) -> Result<(), String> {
        let count = i32::try_from(pairs.len())
            .map_err(|_| format!("warehouse deposit count overflow: {}", pairs.len()))?;
        let mut raw = Vec::with_capacity(5 + pairs.len() * 8);
        raw.push(0x31);
        raw.extend_from_slice(&count.to_le_bytes());
        for &(oid, amount) in pairs {
            raw.extend_from_slice(&oid.to_le_bytes());
            raw.extend_from_slice(&amount.to_le_bytes());
        }
        self.send_raw(&raw)
    }

    /// Sends `WarehouseWithdraw (0x32)` exact-length frame (`5 + count * 8`).
    pub fn warehouse_withdraw_items(&mut self, pairs: &[(i32, i32)]) -> Result<(), String> {
        let count = i32::try_from(pairs.len())
            .map_err(|_| format!("warehouse withdraw count overflow: {}", pairs.len()))?;
        let mut raw = Vec::with_capacity(5 + pairs.len() * 8);
        raw.push(0x32);
        raw.extend_from_slice(&count.to_le_bytes());
        for &(oid, amount) in pairs {
            raw.extend_from_slice(&oid.to_le_bytes());
            raw.extend_from_slice(&amount.to_le_bytes());
        }
        self.send_raw(&raw)
    }

    /// Sends C4 `RequestPackageSendableItemList (0x9e)`.
    pub fn request_package_sendable_item_list(&mut self, target_char_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x9e);
        w.write_d(target_char_id);
        self.send_packet(w)
    }

    /// Sends C4 `RequestPackageSend (0x9f)` exact-length frame (`9 + count * 8`).
    pub fn request_package_send(
        &mut self,
        target_char_id: i32,
        pairs: &[(i32, i32)],
    ) -> Result<(), String> {
        let count = i32::try_from(pairs.len())
            .map_err(|_| format!("package send count overflow: {}", pairs.len()))?;
        let mut raw = Vec::with_capacity(9 + pairs.len() * 8);
        raw.push(0x9f);
        raw.extend_from_slice(&target_char_id.to_le_bytes());
        raw.extend_from_slice(&count.to_le_bytes());
        for &(oid, amount) in pairs {
            raw.extend_from_slice(&oid.to_le_bytes());
            raw.extend_from_slice(&amount.to_le_bytes());
        }
        self.send_raw(&raw)
    }

    /// Sends `DestCancel (0x37)`.
    pub fn target_cancel(&mut self) -> Result<(), String> {
        let mut w = PacketWriter::new(0x37);
        w.write_h(0);
        self.send_packet(w)
    }

    /// Sends `RecipeBookOpen (0xac)` (`0` = dwarven, `1` = common).
    pub fn recipe_book_open(&mut self, book_type: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xac);
        w.write_d(book_type);
        self.send_packet(w)
    }

    /// Sends `RecipeItemMakeInfo (0xae)`.
    pub fn recipe_item_make_info(&mut self, recipe_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xae);
        w.write_d(recipe_id);
        self.send_packet(w)
    }

    /// Sends `RecipeItemMakeSelf (0xaf)`.
    pub fn recipe_item_make_self(&mut self, recipe_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xaf);
        w.write_d(recipe_id);
        self.send_packet(w)
    }

    /// Sends `RequestRecipeShopManageList (0xb0)`.
    pub fn recipe_shop_manage_list(&mut self) -> Result<(), String> {
        self.send_raw(&[0xb0])
    }

    /// Sends `RequestRecipeShopMessageSet (0xb1)`.
    pub fn recipe_shop_message_set(&mut self, title: &str) -> Result<(), String> {
        let mut w = PacketWriter::new(0xb1);
        w.write_s(title);
        self.send_packet(w)
    }

    /// Sends `RequestRecipeShopListSet (0xb2)` with exact unpadded `5 + count * 8` C4 client framing.
    pub fn recipe_shop_list_set(&mut self, entries: &[(i32, i32)]) -> Result<(), String> {
        let count = i32::try_from(entries.len()).map_err(|_| "too many manufacture entries")?;
        let mut raw = Vec::with_capacity(5 + entries.len() * 8);
        raw.push(0xb2);
        raw.extend_from_slice(&count.to_le_bytes());
        for &(recipe_id, price) in entries {
            raw.extend_from_slice(&recipe_id.to_le_bytes());
            raw.extend_from_slice(&price.to_le_bytes());
        }
        self.send_raw(&raw)
    }

    /// Sends `RequestRecipeShopManageQuit (0xb3)`.
    pub fn recipe_shop_manage_quit(&mut self) -> Result<(), String> {
        self.send_raw(&[0xb3])
    }

    /// Sends `RequestRecipeShopManageCancel (0xb4)`.
    pub fn recipe_shop_manage_cancel(&mut self) -> Result<(), String> {
        self.send_raw(&[0xb4])
    }

    /// Sends `RequestRecipeShopMakeInfo (0xb5)`.
    pub fn recipe_shop_make_info(&mut self, crafter_id: i32, recipe_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xb5);
        w.write_d(crafter_id).write_d(recipe_id);
        self.send_packet(w)
    }

    /// Sends `RequestRecipeShopMakeItem (0xb6)`.
    pub fn recipe_shop_make_item(
        &mut self,
        crafter_id: i32,
        recipe_id: i32,
        unknown: i32,
    ) -> Result<(), String> {
        let mut w = PacketWriter::new(0xb6);
        w.write_d(crafter_id).write_d(recipe_id).write_d(unknown);
        self.send_packet(w)
    }

    /// Sends `RequestRecipeShopSellList (0xb7)` (`d(crafter_id)`).
    pub fn recipe_shop_manage_prev(&mut self, crafter_id: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xb7);
        w.write_d(crafter_id);
        self.send_packet(w)
    }

    /// Sends `CrystallizeItem (0x72)`.
    pub fn crystallize_item(&mut self, object_id: i32, count: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x72);
        w.write_d(object_id).write_d(count);
        self.send_packet(w)
    }

    /// Best-effort graceful `Logout (0x09)` and socket close.
    pub fn logout_graceful(&mut self, timeout: Duration) {
        if self.actor_id.is_some() {
            let since = self.next_seq();
            if self.send_packet(PacketWriter::new(0x09)).is_ok() {
                let _ = self.wait_packet(since, timeout, |p| p.opcode == Some(0x7e));
            }
        }
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    /// Sends `Logout (0x09)`, waits strictly for `LogoutSuccess (0x7e)`, and closes the TCP connection.
    pub fn logout_and_close_ack(mut self, timeout: Duration) -> Result<(), String> {
        let since = self.next_seq();
        self.send_packet(PacketWriter::new(0x09))?;
        let ack = self.wait_packet(since, timeout, |p| p.opcode == Some(0x7e));
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        ack.map(|_| ())
            .map_err(|e| format!("missing LogoutSuccess (0x7e) ack before DB read: {e}"))
    }

    /// Sends `Logout (0x09)` and closes the TCP connection gracefully.
    pub fn logout_and_close(mut self, timeout: Duration) -> Result<(), String> {
        let since = self.next_seq();
        self.send_packet(PacketWriter::new(0x09))?;
        let _ = self.wait_packet(since, timeout, |p| p.opcode == Some(0x7e));
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        Ok(())
    }

    /// Shuts down the TCP socket immediately without sending `Logout`.
    pub fn close_now(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

// --- Typed C4 Server Packet Decoders (all validate opcode & wire counts) ---

#[derive(Clone, Debug, PartialEq)]
pub struct CharSelectEntry {
    pub name: String,
    pub char_id: i32,
    pub username: String,
    pub sex: i32,
    pub race: i32,
    pub class_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub hp: f64,
    pub mp: f64,
    pub sp: i32,
    pub exp: i32,
    pub level: i32,
    pub karma: i32,
    pub max_hp: f64,
    pub max_mp: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CharSelectInfo {
    pub chars: Vec<CharSelectEntry>,
}

pub fn decode_char_select_info(buf: &[u8]) -> Result<CharSelectInfo, DecodeError> {
    let mut r = begin_decode(buf, 0x13)?;
    let count = checked_count(r.read_d()?, "char_select.count", r.remaining(), 285)?;
    let mut chars = Vec::with_capacity(count);
    for _ in 0..count {
        let name = r.read_s()?;
        let char_id = r.read_d()?;
        let username = r.read_s()?;
        let _session_id = r.read_d()?;
        let _clan_id = r.read_d()?;
        let _ = r.read_d()?;
        let sex = r.read_d()?;
        let race = r.read_d()?;
        let class_id = r.read_d()?;
        let _active = r.read_d()?;
        let x = r.read_d()?;
        let y = r.read_d()?;
        let z = r.read_d()?;
        let hp = r.read_f()?;
        let mp = r.read_f()?;
        let sp = r.read_d()?;
        let exp = r.read_d()?;
        let level = r.read_d()?;
        let karma = r.read_d()?;
        for _ in 0..9 {
            let _ = r.read_d()?;
        }
        for _ in 0..16 {
            let _ = r.read_d()?;
        }
        for _ in 0..16 {
            let _ = r.read_d()?;
        }
        let _hair = r.read_d()?;
        let _hair_color = r.read_d()?;
        let _face = r.read_d()?;
        let max_hp = r.read_f()?;
        let max_mp = r.read_f()?;
        let _del_timer = r.read_d()?;
        let _class_id2 = r.read_d()?;
        let _active_slot = r.read_d()?;
        let _enchant = r.read_c()?;
        chars.push(CharSelectEntry {
            name,
            char_id,
            username,
            sex,
            race,
            class_id,
            x,
            y,
            z,
            hp,
            mp,
            sp,
            exp,
            level,
            karma,
            max_hp,
            max_mp,
        });
    }
    Ok(CharSelectInfo { chars })
}

#[derive(Clone, Debug, PartialEq)]
pub struct UserInfoPacket {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub boat_id: i32,
    pub actor_id: i32,
    pub name: String,
    pub race: i32,
    pub sex: i32,
    pub class_id: i32,
    pub level: i32,
    pub exp: i32,
    pub str_stat: i32,
    pub dex: i32,
    pub con: i32,
    pub int_stat: i32,
    pub wit: i32,
    pub men: i32,
    pub max_hp: i32,
    pub hp: i32,
    pub max_mp: i32,
    pub mp: i32,
    pub sp: i32,
    pub current_load: i32,
    pub max_load: i32,
    pub p_atk: i32,
    pub atk_spd: i32,
    pub p_def: i32,
    pub m_atk: i32,
    pub cast_spd: i32,
    pub m_def: i32,
    pub pvp_flag: i32,
    pub karma: i32,
    pub run_spd: i32,
    pub walk_spd: i32,
    pub move_speed_mul: f64,
    pub title: String,
    pub clan_id: i32,
    pub store_type: u8,
    pub pk: i32,
    pub pvp: i32,
    pub cubics: Vec<i16>,
    pub rec_remain: i16,
    pub eval_score: i16,
    pub abnormal_mask: u32,
    pub max_cp: i32,
    pub cp: i32,
    pub enchant_effect: u8,
    pub mount_type: u8,
    pub mount_npc_id: i32,
}

pub fn decode_user_info(buf: &[u8]) -> Result<UserInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x04)?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let boat_id = r.read_d()?;
    let actor_id = r.read_d()?;
    let name = r.read_s()?;
    let race = r.read_d()?;
    let sex = r.read_d()?;
    let class_id = r.read_d()?;
    let level = r.read_d()?;
    let exp = r.read_d()?;
    let str_stat = r.read_d()?;
    let dex = r.read_d()?;
    let con = r.read_d()?;
    let int_stat = r.read_d()?;
    let wit = r.read_d()?;
    let men = r.read_d()?;
    let max_hp = r.read_d()?;
    let hp = r.read_d()?;
    let max_mp = r.read_d()?;
    let mp = r.read_d()?;
    let sp = r.read_d()?;
    let current_load = r.read_d()?;
    let max_load = r.read_d()?;
    let _ = r.read_d()?;
    for _ in 0..32 {
        let _ = r.read_d()?;
    }
    let p_atk = r.read_d()?;
    let atk_spd = r.read_d()?;
    let p_def = r.read_d()?;
    let _evasion = r.read_d()?;
    let _accuracy = r.read_d()?;
    let _critical = r.read_d()?;
    let m_atk = r.read_d()?;
    let cast_spd = r.read_d()?;
    let _atk_spd2 = r.read_d()?;
    let m_def = r.read_d()?;
    let pvp_flag = r.read_d()?;
    let karma = r.read_d()?;
    let run_spd = r.read_d()?;
    let walk_spd = r.read_d()?;
    for _ in 0..6 {
        let _ = r.read_d()?;
    }
    let move_speed_mul = r.read_f()?;
    for _ in 0..3 {
        let _ = r.read_f()?;
    }
    for _ in 0..4 {
        let _ = r.read_d()?;
    }
    let title = r.read_s()?;
    let clan_id = r.read_d()?;
    let _crest = r.read_d()?;
    let _ally_id = r.read_d()?;
    let _ally_crest = r.read_d()?;
    let _relation = r.read_d()?;
    let mount_type = r.read_c()?;
    let store_type = r.read_c()?;
    let _is_crafter = r.read_c()?;
    let pk = r.read_d()?;
    let pvp = r.read_d()?;
    let cubics_len = checked_count(i32::from(r.read_h()?), "user_info.cubics", r.remaining(), 2)?;
    let mut cubics = Vec::with_capacity(cubics_len);
    for _ in 0..cubics_len {
        cubics.push(r.read_h()?);
    }
    let _ = r.read_c()?;
    let abnormal_mask = r.read_d()? as u32;
    let _ = r.read_c()?;
    let _privileges = r.read_d()?;
    for _ in 0..7 {
        let _ = r.read_d()?;
    }
    let rec_remain = r.read_h()?;
    let eval_score = r.read_h()?;
    let mount_npc_id = r.read_d()?;
    let _inv_limit = r.read_h()?;
    let _class_id2 = r.read_d()?;
    let _ = r.read_d()?;
    let max_cp = r.read_d()?;
    let cp = r.read_d()?;
    let enchant_effect = r.read_c()?;
    Ok(UserInfoPacket {
        x,
        y,
        z,
        boat_id,
        actor_id,
        name,
        race,
        sex,
        class_id,
        level,
        exp,
        str_stat,
        dex,
        con,
        int_stat,
        wit,
        men,
        max_hp,
        hp,
        max_mp,
        mp,
        sp,
        current_load,
        max_load,
        p_atk,
        atk_spd,
        p_def,
        m_atk,
        cast_spd,
        m_def,
        pvp_flag,
        karma,
        run_spd,
        walk_spd,
        move_speed_mul,
        title,
        clan_id,
        store_type,
        pk,
        pvp,
        cubics,
        rec_remain,
        eval_score,
        abnormal_mask,
        max_cp,
        cp,
        enchant_effect,
        mount_type,
        mount_npc_id,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemListEntry {
    pub class1: i16,
    pub object_id: i32,
    pub item_id: i32,
    pub amount: u32,
    pub class2: i16,
    pub equipped: bool,
    pub body_part: u32,
    pub enchant: i16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemsListPacket {
    pub popup: bool,
    pub items: Vec<ItemListEntry>,
}

pub fn decode_items_list(buf: &[u8]) -> Result<ItemsListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x1b)?;
    let popup = r.read_h()? != 0;
    let count = checked_count(i32::from(r.read_h()?), "items_list.count", r.remaining(), 28)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let class1 = r.read_h()?;
        let object_id = r.read_d()?;
        let item_id = r.read_d()?;
        let amount = r.read_d()? as u32;
        let class2 = r.read_h()?;
        let _ = r.read_h()?;
        let equipped = r.read_h()? != 0;
        let body_part = r.read_d()? as u32;
        let enchant = r.read_h()?;
        let _ = r.read_h()?;
        items.push(ItemListEntry {
            class1,
            object_id,
            item_id,
            amount,
            class2,
            equipped,
            body_part,
            enchant,
        });
    }
    Ok(ItemsListPacket { popup, items })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcHtmlMessagePacket {
    pub npc_object_id: i32,
    pub html: String,
}

pub fn decode_npc_html_message(buf: &[u8]) -> Result<NpcHtmlMessagePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x0f)?;
    let npc_object_id = r.read_d()?;
    let html = r.read_s()?;
    Ok(NpcHtmlMessagePacket {
        npc_object_id,
        html,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SysMsgParam {
    Text(String),
    Int { kind: i32, value: i32 },
    Skill { id: i32, level: i32 },
    Zone { x: i32, y: i32, z: i32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemMessagePacket {
    pub message_id: i32,
    pub params: Vec<SysMsgParam>,
}

pub fn decode_system_message(buf: &[u8]) -> Result<SystemMessagePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x64)?;
    let message_id = r.read_d()?;
    if r.remaining() < 4 {
        return Ok(SystemMessagePacket {
            message_id,
            params: Vec::new(),
        });
    }
    let count = checked_count(r.read_d()?, "system_message.params", r.remaining(), 6)?;
    let mut params = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = r.read_d()?;
        match kind {
            0 => params.push(SysMsgParam::Text(r.read_s()?)),
            4 => params.push(SysMsgParam::Skill {
                id: r.read_d()?,
                level: r.read_d()?,
            }),
            7 => params.push(SysMsgParam::Zone {
                x: r.read_d()?,
                y: r.read_d()?,
                z: r.read_d()?,
            }),
            _ => params.push(SysMsgParam::Int {
                kind,
                value: r.read_d()?,
            }),
        }
    }
    Ok(SystemMessagePacket { message_id, params })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusUpdatePacket {
    pub object_id: i32,
    pub attrs: Vec<(i32, u32)>,
}

pub fn decode_status_update(buf: &[u8]) -> Result<StatusUpdatePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x0e)?;
    let object_id = r.read_d()?;
    let count = checked_count(r.read_d()?, "status_update.attrs", r.remaining(), 8)?;
    let mut attrs = Vec::with_capacity(count);
    for _ in 0..count {
        let id = r.read_d()?;
        let val = r.read_d()? as u32;
        attrs.push((id, val));
    }
    Ok(StatusUpdatePacket { object_id, attrs })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharInfoPacket {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub boat_id: i32,
    pub actor_id: i32,
    pub name: String,
    pub race: i32,
    pub sex: i32,
    pub class_id: i32,
    pub title: String,
    pub clan_id: i32,
    pub running: u8,
    pub eval_score: i16,
    pub enchant_effect: u8,
    pub mount_type: u8,
    pub mount_npc_id: i32,
}

pub fn decode_char_info(buf: &[u8]) -> Result<CharInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x03)?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let boat_id = r.read_d()?;
    let actor_id = r.read_d()?;
    let name = r.read_s()?;
    let race = r.read_d()?;
    let sex = r.read_d()?;
    let class_id = r.read_d()?;
    for _ in 0..25 {
        let _ = r.read_d()?;
    }
    for _ in 0..4 {
        let _ = r.read_f()?;
    }
    for _ in 0..3 {
        let _ = r.read_d()?;
    }
    let title = r.read_s()?;
    let clan_id = r.read_d()?;
    let _crest_id = r.read_d()?;
    let _ally_id = r.read_d()?;
    let _ally_crest_id = r.read_d()?;
    let _ = r.read_d()?;
    let _standing = r.read_c()?;
    let running = r.read_c()?;
    let _combat = r.read_c()?;
    let _dead = r.read_c()?;
    let _invisible = r.read_c()?;
    let mount_type = r.read_c()?;
    let _private_store_type = r.read_c()?;
    let cubics_len = checked_count(i32::from(r.read_h()?), "char_info.cubics", r.remaining(), 2)?;
    for _ in 0..cubics_len {
        let _ = r.read_h()?;
    }
    let _party_matching = r.read_c()?;
    let _abnormal_mask = r.read_d()?;
    let _swimming = r.read_c()?;
    let eval_score = r.read_h()?;
    let mount_npc_id = r.read_d()?;
    let _class_id2 = r.read_d()?;
    let _ = r.read_d()?;
    let enchant_effect = r.read_c()?;
    Ok(CharInfoPacket {
        x,
        y,
        z,
        boat_id,
        actor_id,
        name,
        race,
        sex,
        class_id,
        title,
        clan_id,
        running,
        eval_score,
        enchant_effect,
        mount_type,
        mount_npc_id,
    })
}

/// Decodes `ExAutoSoulShot (0xfe:0x12)` -> `(item_id, enabled)`.
pub fn decode_ex_auto_soul_shot(buf: &[u8]) -> Result<(i32, bool), DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x12 {
        return Err(DecodeError::UnexpectedOpcode {
            expected: 0x12,
            actual: Some(u8::try_from(sub & 0xff).unwrap_or(0)),
        });
    }
    let item_id = r.read_d()?;
    let enabled = r.read_d()? != 0;
    Ok((item_id, enabled))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExEnchantSkillInfoPacket {
    pub skill_id: i32,
    pub skill_level: i32,
    pub sp_cost: i32,
    pub exp_cost: i64,
    pub rate_pct: i32,
    pub reqs: Vec<(i32, i32, i32, i32)>,
}

/// Decodes `ExEnchantSkillList (0xfe:0x17)` -> `Vec<(skill_id, skill_level, sp_cost, exp_cost)>`.
pub fn decode_ex_enchant_skill_list(
    buf: &[u8],
) -> Result<Vec<(i32, i32, i32, i64)>, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x17 {
        return Err(DecodeError::UnexpectedOpcode {
            expected: 0x17,
            actual: Some(u8::try_from(sub & 0xff).unwrap_or(0)),
        });
    }
    let count = checked_count(r.read_d()?, "ex_enchant_skill_list.entries", r.remaining(), 16)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push((
            r.read_d()?,
            r.read_d()?,
            r.read_d()?,
            i64::from(r.read_d()?),
        ));
    }
    Ok(out)
}

/// Decodes `ExEnchantSkillInfo (0xfe:0x18)`.
pub fn decode_ex_enchant_skill_info(buf: &[u8]) -> Result<ExEnchantSkillInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x18 {
        return Err(DecodeError::UnexpectedOpcode {
            expected: 0x18,
            actual: Some(u8::try_from(sub & 0xff).unwrap_or(0)),
        });
    }
    let skill_id = r.read_d()?;
    let skill_level = r.read_d()?;
    let sp_cost = r.read_d()?;
    let exp_cost = i64::from(r.read_d()?);
    let rate_pct = r.read_d()?;
    let count = checked_count(r.read_d()?, "ex_enchant_skill_info.reqs", r.remaining(), 16)?;
    let mut reqs = Vec::with_capacity(count);
    for _ in 0..count {
        reqs.push((r.read_d()?, r.read_d()?, r.read_d()?, r.read_d()?));
    }
    Ok(ExEnchantSkillInfoPacket {
        skill_id,
        skill_level,
        sp_cost,
        exp_cost,
        rate_pct,
        reqs,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttackPacket {
    pub attacker_id: i32,
    pub hits: Vec<(i32, i32, u8)>,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Decodes `Attack (0x05)` including all additional hits (dual/dualfist & polearm sweep).
pub fn decode_attack_packet(buf: &[u8]) -> Result<AttackPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x05)?;
    let attacker_id = r.read_d()?;
    let t1 = r.read_d()?;
    let d1 = r.read_d()?;
    let f1 = r.read_c()?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let extra = checked_count(i32::from(r.read_h()?), "attack.extra_hits", r.remaining(), 9)?;
    let mut hits = Vec::with_capacity(1 + extra);
    hits.push((t1, d1, f1));
    for _ in 0..extra {
        hits.push((r.read_d()?, r.read_d()?, r.read_c()?));
    }
    Ok(AttackPacket {
        attacker_id,
        hits,
        x,
        y,
        z,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcInfoPacket {
    pub object_id: i32,
    pub npc_id: i32,
    pub attackable: bool,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub dead: bool,
    pub name: String,
    pub title: String,
}

/// Decodes `(object_id, abnormal_mask)` from `NpcInfo` (`0x16`).
pub fn decode_npc_abnormal_mask(buf: &[u8]) -> Result<(i32, u32), DecodeError> {
    let mut r = begin_decode(buf, 0x16)?;
    let object_id = r.read_d()?;
    let _npc_id = r.read_d()?;
    let _attackable = r.read_d()?;
    let _x = r.read_d()?;
    let _y = r.read_d()?;
    let _z = r.read_d()?;
    let _head = r.read_d()?;
    let _ = r.read_d()?;
    for _ in 0..10 {
        let _ = r.read_d()?;
    }
    for _ in 0..4 {
        let _ = r.read_f()?;
    }
    for _ in 0..3 {
        let _ = r.read_d()?;
    }
    for _ in 0..5 {
        let _ = r.read_c()?;
    }
    let _name = r.read_s()?;
    let _title = r.read_s()?;
    for _ in 0..3 {
        let _ = r.read_d()?;
    }
    let abnormal_mask = r.read_d()? as u32;
    Ok((object_id, abnormal_mask))
}

pub fn decode_npc_info(buf: &[u8]) -> Result<NpcInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x16)?;
    let object_id = r.read_d()?;
    let npc_id = r.read_d()?;
    let attackable = r.read_d()? != 0;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let _head = r.read_d()?;
    let _ = r.read_d()?;
    for _ in 0..10 {
        let _ = r.read_d()?;
    }
    for _ in 0..4 {
        let _ = r.read_f()?;
    }
    for _ in 0..3 {
        let _ = r.read_d()?;
    }
    let _name_above = r.read_c()?;
    let _run = r.read_c()?;
    let _attack = r.read_c()?;
    let dead = r.read_c()? != 0;
    let _invisible = r.read_c()?;
    let name = r.read_s()?;
    let title = r.read_s()?;
    Ok(NpcInfoPacket {
        object_id,
        npc_id,
        attackable,
        x,
        y,
        z,
        dead,
        name,
        title,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiePacket {
    pub object_id: i32,
    pub to_village: bool,
    pub to_clan_hall: bool,
    pub to_castle: bool,
    pub to_headquarters: bool,
    pub sweepable: bool,
}

pub fn decode_die(buf: &[u8]) -> Result<DiePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x06)?;
    Ok(DiePacket {
        object_id: r.read_d()?,
        to_village: r.read_d()? != 0,
        to_clan_hall: r.read_d()? != 0,
        to_castle: r.read_d()? != 0,
        to_headquarters: r.read_d()? != 0,
        sweepable: r.read_d()? != 0,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevivePacket {
    pub object_id: i32,
}

pub fn decode_revive(buf: &[u8]) -> Result<RevivePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x07)?;
    Ok(RevivePacket {
        object_id: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortCutEntry {
    pub kind: i32,
    pub slot: i32,
    pub id: i32,
    pub level: Option<i32>,
    pub unknown: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortCutInitPacket {
    pub shortcuts: Vec<ShortCutEntry>,
}


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShowBoardPacket {
    pub show: u8,
    pub tabs: Vec<String>,
    pub page_id: String,
    pub html: String,
}

/// Decodes C4 Protocol 656 `ShowBoard (0x6e)`.
pub fn decode_show_board(buf: &[u8]) -> Result<ShowBoardPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x6e)?;
    let show = r.read_c()?;
    if show == 0 {
        return Ok(ShowBoardPacket {
            show,
            tabs: Vec::new(),
            page_id: String::new(),
            html: String::new(),
        });
    }
    let mut tabs = Vec::with_capacity(8);
    for _ in 0..8 {
        tabs.push(r.read_s()?);
    }
    let payload = r.read_s()?;
    let (page_id, html) = match payload.split_once('\x08') {
        Some((id, body)) => (id.to_string(), body.to_string()),
        None => (String::new(), payload),
    };
    Ok(ShowBoardPacket {
        show,
        tabs,
        page_id,
        html,
    })
}

/// Decodes `ShortCutRegister (0x44)`.
pub fn decode_shortcut_register(buf: &[u8]) -> Result<ShortCutEntry, DecodeError> {
    let mut r = begin_decode(buf, 0x44)?;
    let kind = r.read_d()?;
    let slot = r.read_d()?;
    let id = r.read_d()?;
    let level = if kind == 2 { Some(r.read_d()?) } else { None };
    let unknown = r.read_d()?;
    Ok(ShortCutEntry {
        kind,
        slot,
        id,
        level,
        unknown,
    })
}

/// Decodes `ChangeWaitType (0x2f)` -> `(actor_id, wait_type)`.
pub fn decode_change_wait_type(buf: &[u8]) -> Result<(i32, i32), DecodeError> {
    let mut r = begin_decode(buf, 0x2f)?;
    Ok((r.read_d()?, r.read_d()?))
}

pub fn decode_shortcut_init(buf: &[u8]) -> Result<ShortCutInitPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x45)?;
    let count = checked_count(r.read_d()?, "shortcut_init.count", r.remaining(), 16)?;
    let mut shortcuts = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = r.read_d()?;
        let slot = r.read_d()?;
        let id = r.read_d()?;
        let level = if kind == 2 { Some(r.read_d()?) } else { None };
        let unknown = r.read_d()?;
        shortcuts.push(ShortCutEntry {
            kind,
            slot,
            id,
            level,
            unknown,
        });
    }
    Ok(ShortCutInitPacket { shortcuts })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroCommand {
    pub index: u8,
    pub cmd_type: u8,
    pub d1: i32,
    pub d2: u8,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroListEntry {
    pub id: i32,
    pub name: String,
    pub descr: String,
    pub acronym: String,
    pub icon: u8,
    pub commands: Vec<MacroCommand>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroListPacket {
    pub revision: i32,
    pub count: u8,
    pub entry: Option<MacroListEntry>,
}

pub fn decode_macro_list(buf: &[u8]) -> Result<MacroListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xe7)?;
    let _ = r.read_c()?;
    let revision = r.read_d()?;
    let count = r.read_c()?;
    let present = r.read_c()? != 0;
    let entry = if present {
        let id = r.read_d()?;
        let name = r.read_s()?;
        let descr = r.read_s()?;
        let acronym = r.read_s()?;
        let icon = r.read_c()?;
        let cmd_count = checked_count(
            i32::from(r.read_c()?),
            "macro_list.commands",
            r.remaining(),
            9,
        )?;
        let mut commands = Vec::with_capacity(cmd_count);
        for _ in 0..cmd_count {
            commands.push(MacroCommand {
                index: r.read_c()?,
                cmd_type: r.read_c()?,
                d1: r.read_d()?,
                d2: r.read_c()?,
                command: r.read_s()?,
            });
        }
        Some(MacroListEntry {
            id,
            name,
            descr,
            acronym,
            icon,
            commands,
        })
    } else {
        None
    };
    Ok(MacroListPacket {
        revision,
        count,
        entry,
    })
}

// --- Additional typed decoders for live TCP base-game smoke suites ---

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserInfoHeader {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub object_id: Option<i32>,
    pub name: Option<String>,
    pub race: Option<i32>,
    pub sex: Option<i32>,
    pub class_id: Option<i32>,
    pub level: Option<i32>,
    pub exp: Option<i32>,
    pub max_hp: Option<i32>,
    pub hp: Option<i32>,
    pub max_mp: Option<i32>,
    pub mp: Option<i32>,
    pub sp: Option<i32>,
    pub max_cp: Option<i32>,
    pub cp: Option<i32>,
}

pub fn decode_user_info_header(buf: &[u8]) -> Result<UserInfoHeader, DecodeError> {
    let mut r = begin_decode(buf, 0x04)?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let _boat = if r.remaining() >= 4 { r.read_d()? } else { 0 };
    let object_id = if r.remaining() >= 4 {
        Some(r.read_d()?)
    } else {
        None
    };
    let name = if r.remaining() >= 2 {
        Some(r.read_s()?)
    } else {
        None
    };
    if r.remaining() < 64 {
        return Ok(UserInfoHeader {
            x,
            y,
            z,
            object_id,
            name,
            race: None,
            sex: None,
            class_id: None,
            level: None,
            exp: None,
            max_hp: None,
            hp: None,
            max_mp: None,
            mp: None,
            sp: None,
            max_cp: None,
            cp: None,
        });
    }
    let race = r.read_d()?;
    let sex = r.read_d()?;
    let class_id = r.read_d()?;
    let level = r.read_d()?;
    let exp = r.read_d()?;
    for _ in 0..6 {
        let _ = r.read_d()?;
    }
    let max_hp = r.read_d()?;
    let hp = r.read_d()?;
    let max_mp = r.read_d()?;
    let mp = r.read_d()?;
    let sp = r.read_d()?;
    // Locate trailing nameColor sentinel (0xff, 0xff, 0xff, 0x00) to read max_cp/cp
    // matching live-exp-smoke.js.
    let sentinel = [0xffu8, 0xff, 0xff, 0x00];
    let (max_cp, cp) = buf
        .windows(4)
        .rposition(|w| w == sentinel)
        .filter(|&idx| idx >= 29 && idx <= buf.len())
        .map(|idx| {
            let max_cp_bytes: [u8; 4] = [buf[idx - 29], buf[idx - 28], buf[idx - 27], buf[idx - 26]];
            let cp_bytes: [u8; 4] = [buf[idx - 25], buf[idx - 24], buf[idx - 23], buf[idx - 22]];
            (
                Some(i32::from_le_bytes(max_cp_bytes)),
                Some(i32::from_le_bytes(cp_bytes)),
            )
        })
        .unwrap_or((None, None));
    Ok(UserInfoHeader {
        x,
        y,
        z,
        object_id,
        name,
        race: Some(race),
        sex: Some(sex),
        class_id: Some(class_id),
        level: Some(level),
        exp: Some(exp),
        max_hp: Some(max_hp),
        hp: Some(hp),
        max_mp: Some(max_mp),
        mp: Some(mp),
        sp: Some(sp),
        max_cp,
        cp,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidateLocationPacket {
    pub object_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub head: i32,
}

pub fn decode_validate_location(buf: &[u8]) -> Result<ValidateLocationPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x61)?;
    Ok(ValidateLocationPacket {
        object_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
        head: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeleportToLocationPacket {
    pub target_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub fast_tp: i32,
}

pub fn decode_teleport_to_location(buf: &[u8]) -> Result<TeleportToLocationPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x28)?;
    Ok(TeleportToLocationPacket {
        target_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
        fast_tp: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RidePacket {
    pub actor_id: i32,
    pub mounted: i32,
    pub ride_type: i32,
    pub npc_id: i32,
}

pub fn decode_ride(buf: &[u8]) -> Result<RidePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x86)?;
    Ok(RidePacket {
        actor_id: r.read_d()?,
        mounted: r.read_d()?,
        ride_type: r.read_d()?,
        npc_id: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcInfoHeader {
    pub object_id: i32,
    pub disp_self_id: u32,
    pub template_id: i32,
    pub attackable: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

pub fn decode_npc_info_header(buf: &[u8]) -> Result<NpcInfoHeader, DecodeError> {
    let mut r = begin_decode(buf, 0x16)?;
    let object_id = r.read_d()?;
    let disp_self_id = r.read_d()? as u32;
    let template_id = if disp_self_id >= 1_000_000 {
        (disp_self_id - 1_000_000) as i32
    } else {
        disp_self_id as i32
    };
    let attackable = r.read_d()?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    Ok(NpcInfoHeader {
        object_id,
        disp_self_id,
        template_id,
        attackable,
        x,
        y,
        z,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct SiegeNpcInfoPacket {
    pub object_id: i32,
    pub npc_id: i32,
    pub name: String,
    pub is_attackable: bool,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub heading: i32,
    pub move_speed_mult: f64,
    pub attack_speed_mult: f64,
    pub collision_radius: f64,
    pub collision_height: f64,
    pub max_hp: i32,
    pub cur_hp: i32,
    pub unit_kind: i32,
    pub show_name: i32,
}

impl SiegeNpcInfoPacket {
    /// Returns the raw template ID with the `1_000_000` display offset stripped.
    pub fn template_id(&self) -> i32 {
        if self.npc_id >= 1_000_000 {
            self.npc_id - 1_000_000
        } else {
            self.npc_id
        }
    }
}

/// Strictly decodes C4 S->C `SiegeNpcInfo (0x8c)` (`cddSdddddffffdddd` + `finish(true)` padding).
pub fn decode_siege_npc_info(buf: &[u8]) -> Result<SiegeNpcInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x8c)?;
    let object_id = r.read_d()?;
    let npc_id = r.read_d()?;
    let name = r.read_s()?;
    let is_attackable = match r.read_d()? {
        0 => false,
        1 => true,
        other => {
            return Err(DecodeError::InvalidField {
                field: "siege_npc_info.is_attackable",
                value: i64::from(other),
            });
        }
    };
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let heading = r.read_d()?;
    let move_speed_mult = r.read_f()?;
    let attack_speed_mult = r.read_f()?;
    let collision_radius = r.read_f()?;
    let collision_height = r.read_f()?;
    let max_hp = r.read_d()?;
    let cur_hp = r.read_d()?;
    let unit_kind = r.read_d()?;
    let show_name = r.read_d()?;
    let off = r.offset();
    let aligned4 = off
        .checked_add(3)
        .map(|v| v & !3)
        .ok_or(DecodeError::InvalidLength {
            expected: usize::MAX,
            actual: buf.len(),
        })?;
    let expected_total = aligned4
        .checked_add(4)
        .and_then(|v| v.checked_add(v % 8))
        .ok_or(DecodeError::InvalidLength {
            expected: usize::MAX,
            actual: buf.len(),
        })?;
    if buf.len() != expected_total {
        return Err(DecodeError::InvalidLength {
            expected: expected_total,
            actual: buf.len(),
        });
    }
    let rem = r.remaining();
    if !r.read_b(rem)?.iter().all(|&b| b == 0) {
        return Err(DecodeError::InvalidPadding);
    }
    Ok(SiegeNpcInfoPacket {
        object_id,
        npc_id,
        name,
        is_attackable,
        x,
        y,
        z,
        heading,
        move_speed_mult,
        attack_speed_mult,
        collision_radius,
        collision_height,
        max_hp,
        cur_hp,
        unit_kind,
        show_name,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocialActionPacket {
    pub object_id: i32,
    pub action_id: i32,
}

pub fn decode_social_action(buf: &[u8]) -> Result<SocialActionPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x2d)?;
    Ok(SocialActionPacket {
        object_id: r.read_d()?,
        action_id: r.read_d()?,
    })
}

pub fn decode_walk_and_run(buf: &[u8]) -> Result<(i32, i32), DecodeError> {
    let mut r = begin_decode(buf, 0x2e)?;
    Ok((r.read_d()?, r.read_d()?))
}

pub fn decode_friend_recv_request(buf: &[u8]) -> Result<String, DecodeError> {
    let mut r = begin_decode(buf, 0x7d)?;
    Ok(r.read_s()?)
}

pub fn decode_friend_list(buf: &[u8]) -> Result<Vec<(i32, String, bool, i32)>, DecodeError> {
    let mut r = begin_decode(buf, 0xfa)?;
    let raw_count = r.read_d()?;
    if raw_count == 0 {
        return Ok(Vec::new());
    }
    let count = checked_count(raw_count, "friend_list.count", r.remaining(), 14)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let id = r.read_d()?;
        let name = r.read_s()?;
        let online = r.read_d()? != 0;
        let object_id = r.read_d()?;
        out.push((id, name, online, object_id));
    }
    Ok(out)
}

pub fn decode_etc_status_update(buf: &[u8]) -> Result<[i32; 5], DecodeError> {
    let mut r = begin_decode(buf, 0xf3)?;
    Ok([
        r.read_d()?,
        r.read_d()?,
        r.read_d()?,
        r.read_d()?,
        r.read_d()?,
    ])
}

pub fn decode_stop_move_loc(buf: &[u8]) -> Result<(i32, i32, i32, i32), DecodeError> {
    let mut r = begin_decode(buf, 0x47)?;
    let id = r.read_d()?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let _head = r.read_d()?;
    Ok((id, x, y, z))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeakPacket {
    pub speaker_id: i32,
    pub kind: i32,
    pub speaker: String,
    pub text: String,
}

pub fn decode_speak(buf: &[u8]) -> Result<SpeakPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x4a)?;
    Ok(SpeakPacket {
        speaker_id: r.read_d()?,
        kind: r.read_d()?,
        speaker: r.read_s()?,
        text: r.read_s()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskForTeamUpPacket {
    pub requestor_name: String,
    pub distribution: i32,
}

pub fn decode_ask_for_team_up(buf: &[u8]) -> Result<AskForTeamUpPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x39)?;
    Ok(AskForTeamUpPacket {
        requestor_name: r.read_s()?,
        distribution: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinPartyPacket {
    pub response: i32,
}

pub fn decode_join_party(buf: &[u8]) -> Result<JoinPartyPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x3a)?;
    Ok(JoinPartyPacket {
        response: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyMemberEntry {
    pub id: i32,
    pub name: String,
    pub cp: i32,
    pub max_cp: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub level: i32,
    pub class_id: i32,
    pub pet_flag: i32,
    pub pet_object_id: i32,
}

fn read_party_member(r: &mut PacketReader<'_>) -> Result<PartyMemberEntry, DecodeError> {
    Ok(PartyMemberEntry {
        id: r.read_d()?,
        name: r.read_s()?,
        cp: r.read_d()?,
        max_cp: r.read_d()?,
        hp: r.read_d()?,
        max_hp: r.read_d()?,
        mp: r.read_d()?,
        max_mp: r.read_d()?,
        level: r.read_d()?,
        class_id: r.read_d()?,
        pet_flag: r.read_d()?,
        pet_object_id: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartySmallWindowAllPacket {
    pub leader_id: i32,
    pub distribution: i32,
    pub count: i32,
    pub members: Vec<PartyMemberEntry>,
}

pub fn decode_party_small_window_all(
    buf: &[u8],
) -> Result<PartySmallWindowAllPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x4e)?;
    let leader_id = r.read_d()?;
    let distribution = r.read_d()?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "party_window_all.members", r.remaining(), 46)?;
    let mut members = Vec::with_capacity(count);
    for _ in 0..count {
        members.push(read_party_member(&mut r)?);
    }
    Ok(PartySmallWindowAllPacket {
        leader_id,
        distribution,
        count: raw_count,
        members,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartySmallWindowAddPacket {
    pub leader_id: i32,
    pub distribution: i32,
    pub member: PartyMemberEntry,
}

pub fn decode_party_small_window_add(
    buf: &[u8],
) -> Result<PartySmallWindowAddPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x4f)?;
    Ok(PartySmallWindowAddPacket {
        leader_id: r.read_d()?,
        distribution: r.read_d()?,
        member: read_party_member(&mut r)?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartySmallWindowUpdatePacket {
    pub id: i32,
    pub name: String,
    pub cp: i32,
    pub max_cp: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub level: i32,
    pub class_id: i32,
}

pub fn decode_party_small_window_update(
    buf: &[u8],
) -> Result<PartySmallWindowUpdatePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x52)?;
    Ok(PartySmallWindowUpdatePacket {
        id: r.read_d()?,
        name: r.read_s()?,
        cp: r.read_d()?,
        max_cp: r.read_d()?,
        hp: r.read_d()?,
        max_hp: r.read_d()?,
        mp: r.read_d()?,
        max_mp: r.read_d()?,
        level: r.read_d()?,
        class_id: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartySmallWindowDeletePacket {
    pub id: i32,
    pub name: String,
}

pub fn decode_party_small_window_delete(
    buf: &[u8],
) -> Result<PartySmallWindowDeletePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x51)?;
    Ok(PartySmallWindowDeletePacket {
        id: r.read_d()?,
        name: r.read_s()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyMemberPositionEntry {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyMemberPositionPacket {
    pub count: i32,
    pub members: Vec<PartyMemberPositionEntry>,
}

pub fn decode_party_member_position(
    buf: &[u8],
) -> Result<PartyMemberPositionPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xa7)?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "party_member_pos.members", r.remaining(), 16)?;
    let mut members = Vec::with_capacity(count);
    for _ in 0..count {
        members.push(PartyMemberPositionEntry {
            id: r.read_d()?,
            x: r.read_d()?,
            y: r.read_d()?,
            z: r.read_d()?,
        });
    }
    Ok(PartyMemberPositionPacket {
        count: raw_count,
        members,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendTradeRequestPacket {
    pub sender_id: i32,
}

pub fn decode_send_trade_request(buf: &[u8]) -> Result<SendTradeRequestPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x5e)?;
    Ok(SendTradeRequestPacket {
        sender_id: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeItemLine {
    pub type1: i16,
    pub object_id: i32,
    pub item_id: i32,
    pub amount: i32,
    pub type2: i16,
    pub body_part: i32,
    pub enchant: i16,
}

fn read_trade_item_line(r: &mut PacketReader<'_>) -> Result<TradeItemLine, DecodeError> {
    let type1 = r.read_h()?;
    let object_id = r.read_d()?;
    let item_id = r.read_d()?;
    let amount = r.read_d()?;
    let type2 = r.read_h()?;
    let _ = r.read_h()?;
    let body_part = r.read_d()?;
    let enchant = r.read_h()?;
    let _ = r.read_d()?;
    Ok(TradeItemLine {
        type1,
        object_id,
        item_id,
        amount,
        type2,
        body_part,
        enchant,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeStartPacket {
    pub partner_id: i32,
    pub items: Vec<TradeItemLine>,
}

pub fn decode_trade_start(buf: &[u8]) -> Result<TradeStartPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x1e)?;
    let partner_id = r.read_d()?;
    let count = checked_count(i32::from(r.read_h()?), "trade_start.items", r.remaining(), 28)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(read_trade_item_line(&mut r)?);
    }
    Ok(TradeStartPacket { partner_id, items })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeAddPacket {
    pub count: i16,
    pub item: TradeItemLine,
}

pub fn decode_trade_add(buf: &[u8], expected_opcode: u8) -> Result<TradeAddPacket, DecodeError> {
    let mut r = begin_decode(buf, expected_opcode)?;
    Ok(TradeAddPacket {
        count: r.read_h()?,
        item: read_trade_item_line(&mut r)?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeDonePacket {
    pub result: i32,
}

pub fn decode_trade_done(buf: &[u8]) -> Result<TradeDonePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x22)?;
    Ok(TradeDonePacket {
        result: r.read_d()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillEntry {
    pub passive: i32,
    pub level: i32,
    pub id: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillsListPacket {
    pub skills: Vec<SkillEntry>,
}

pub fn decode_skills_list(buf: &[u8]) -> Result<SkillsListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x58)?;
    let count = checked_count(r.read_d()?, "skills_list.skills", r.remaining(), 12)?;
    let mut skills = Vec::with_capacity(count);
    for _ in 0..count {
        skills.push(SkillEntry {
            passive: r.read_d()?,
            level: r.read_d()?,
            id: r.read_d()?,
        });
    }
    Ok(SkillsListPacket { skills })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcquireSkillListEntry {
    pub id: i32,
    pub next_level: i32,
    pub max_level: i32,
    pub sp_cost: i32,
    pub requirements: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcquireSkillListPacket {
    pub skill_type: i32,
    pub entries: Vec<AcquireSkillListEntry>,
}

pub fn decode_acquire_skill_list(buf: &[u8]) -> Result<AcquireSkillListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x8a)?;
    let skill_type = r.read_d()?;
    let count = checked_count(r.read_d()?, "acquire_skill_list.entries", r.remaining(), 20)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        entries.push(AcquireSkillListEntry {
            id: r.read_d()?,
            next_level: r.read_d()?,
            max_level: r.read_d()?,
            sp_cost: r.read_d()?,
            requirements: r.read_d()?,
        });
    }
    Ok(AcquireSkillListPacket { skill_type, entries })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcquireSkillInfoPacket {
    pub id: i32,
    pub level: i32,
    pub sp_cost: i32,
    pub mode: i32,
    pub requirements: Vec<(i32, i32, i32, i32)>,
}

pub fn decode_acquire_skill_info(buf: &[u8]) -> Result<AcquireSkillInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x8b)?;
    let id = r.read_d()?;
    let level = r.read_d()?;
    let sp_cost = r.read_d()?;
    let mode = r.read_d()?;
    let count = checked_count(r.read_d()?, "acquire_skill_info.reqs", r.remaining(), 16)?;
    let mut requirements = Vec::with_capacity(count);
    for _ in 0..count {
        requirements.push((r.read_d()?, r.read_d()?, r.read_d()?, r.read_d()?));
    }
    Ok(AcquireSkillInfoPacket {
        id,
        level,
        sp_cost,
        mode,
        requirements,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestListEntry {
    pub quest_id: i32,
    pub state: i32,
}

pub fn decode_quest_list(buf: &[u8]) -> Result<Vec<QuestListEntry>, DecodeError> {
    let mut r = begin_decode(buf, 0x80)?;
    let count = checked_count(i32::from(r.read_h()?), "quest_list.entries", r.remaining(), 8)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        entries.push(QuestListEntry {
            quest_id: r.read_d()?,
            state: r.read_d()?,
        });
    }
    // C4 protocol 656 `chbhb`: consume trailing quest-item array (`h` count + `dddd` rows).
    let item_count = checked_count(i32::from(r.read_h()?), "quest_list.items", r.remaining(), 16)?;
    for _ in 0..item_count {
        let _item_id = r.read_d()?;
        let _unk1 = r.read_d()?;
        let _count = r.read_d()?;
        let _unk2 = r.read_d()?;
    }
    Ok(entries)
}

/// Decodes `AbnormalStatusUpdate` (`0x7f`) entries as `(skill_id, level, duration_sec)`.
pub fn decode_abnormal_status_entries(buf: &[u8]) -> Result<Vec<(i32, i16, i32)>, DecodeError> {
    let mut r = begin_decode(buf, 0x7f)?;
    let count = checked_count(
        i32::from(r.read_h()?),
        "abnormal_status.entries",
        r.remaining(),
        10,
    )?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let skill_id = r.read_d()?;
        let level = r.read_h()?;
        let duration = r.read_d()?;
        entries.push((skill_id, level, duration));
    }
    Ok(entries)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnItemPacket {
    pub object_id: i32,
    pub item_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub stackable: bool,
    pub amount: i32,
}

/// Encodes unpadded `ClanWarDeclare (0x4d)` matching the server's exact-length `decode_clan_war_name`.
fn encode_clan_war_declare_raw(target_clan_name: &str) -> Vec<u8> {
    let mut raw = Vec::with_capacity(1 + (target_clan_name.len() + 1) * 2);
    raw.push(0x4d);
    for cu in target_clan_name.encode_utf16() {
        raw.extend_from_slice(&cu.to_le_bytes());
    }
    raw.extend_from_slice(&[0x00, 0x00]);
    raw
}

/// Decodes `SpawnItem` (`0x0b`).
pub fn decode_spawn_item(buf: &[u8]) -> Result<SpawnItemPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x0b)?;
    let object_id = r.read_d()?;
    let item_id = r.read_d()?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let stackable = r.read_d()? != 0;
    let amount = r.read_d()?;
    let _unk = r.read_d()?;
    Ok(SpawnItemPacket {
        object_id,
        item_id,
        x,
        y,
        z,
        stackable,
        amount,
    })
}

/// Decodes `DeleteObject` (`0x12`) object ID.
pub fn decode_delete_object_id(buf: &[u8]) -> Result<i32, DecodeError> {
    let mut r = begin_decode(buf, 0x12)?;
    Ok(r.read_d()?)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartySpelledPacket {
    pub summon: i32,
    pub object_id: i32,
    pub entries: Vec<(i32, i16, i32)>,
}

/// Decodes `PartySpelled` (`0xee`).
pub fn decode_party_spelled(buf: &[u8]) -> Result<PartySpelledPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xee)?;
    let summon = r.read_d()?;
    let object_id = r.read_d()?;
    let count = checked_count(r.read_d()?, "party_spelled.entries", r.remaining(), 10)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let skill_id = r.read_d()?;
        let level = r.read_h()?;
        let duration = r.read_d()?;
        entries.push((skill_id, level, duration));
    }
    Ok(PartySpelledPacket {
        summon,
        object_id,
        entries,
    })
}

/// Decoded `ExStorageMaxCount` (`0xfe 0x2e`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExStorageMaxCountPacket {
    pub inventory: i32,
    pub warehouse: i32,
    pub clan_warehouse: i32,
    pub private_sell: i32,
    pub private_buy: i32,
    pub dwarf_recipe: i32,
    pub common_recipe: i32,
}

/// Decodes `ExStorageMaxCount` (`0xfe 0x2e`).
pub fn decode_ex_storage_max_count(buf: &[u8]) -> Result<ExStorageMaxCountPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x2e {
        return Err(DecodeError::UnexpectedOpcode {
            expected: 0x2e,
            actual: Some(u8::try_from(sub & 0xff).unwrap_or(0)),
        });
    }
    Ok(ExStorageMaxCountPacket {
        inventory: r.read_d()?,
        warehouse: r.read_d()?,
        clan_warehouse: r.read_d()?,
        private_sell: r.read_d()?,
        private_buy: r.read_d()?,
        dwarf_recipe: r.read_d()?,
        common_recipe: r.read_d()?,
    })
}

/// Checks if a packet is `ExStorageMaxCount` (`0xfe 0x2e`).
pub fn is_ex_storage_max_count(pkt: &LoggedPacket) -> bool {
    ex_sub_opcode(&pkt.body) == Some(0x2e)
}

/// Extracts the little-endian `u16` extended sub-opcode from a `0xfe` server packet.
pub fn ex_sub_opcode(body: &[u8]) -> Option<u16> {
    if body.len() >= 3 && body[0] == 0xfe {
        Some(u16::from_le_bytes([body[1], body[2]]))
    } else {
        None
    }
}

/// Decoded `MultiSellList` (`0xd0`) entry summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiSellEntrySummary {
    pub entry_id: i32,
    pub product_id: i16,
    pub product_amount: i32,
    pub product_enchant: i16,
    pub ingredient_count: i16,
    pub ingredients: Vec<(i16, i32)>,
    pub ingredient_enchants: Vec<i16>,
}

/// Decoded `MultiSellList` (`0xd0`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiSellListPacket {
    pub list_id: i32,
    pub page: i32,
    pub finished: bool,
    pub page_size: i32,
    pub entries: Vec<MultiSellEntrySummary>,
}

/// Decodes `MultiSellList` (`0xd0`).
pub fn decode_multi_sell_list(buf: &[u8]) -> Result<MultiSellListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xd0)?;
    let list_id = r.read_d()?;
    let page = r.read_d()?;
    let finished = r.read_d()? != 0;
    let page_size = r.read_d()?;
    let raw_count = r.read_d()?;
    let entry_count = checked_count(raw_count, "multisell.entries", r.remaining(), 21)?;
    let mut entries = Vec::with_capacity(entry_count);
    for _ in 0..entry_count {
        let entry_id = r.read_d()?;
        let _stackable = r.read_c()?;
        let prod_count = r.read_h()?;
        let ing_count = r.read_h()?;
        let prod_n = checked_count(i32::from(prod_count), "multisell.products", r.remaining(), 14)?;
        let mut product_id = 0i16;
        let mut product_amount = 0i32;
        let mut product_enchant = 0i16;
        for idx in 0..prod_n {
            let pid = r.read_h()?;
            let _body = r.read_d()?;
            let _class2 = r.read_h()?;
            let amt = r.read_d()?;
            let pench = r.read_h()?;
            if idx == 0 {
                product_id = pid;
                product_amount = amt;
                product_enchant = pench;
            }
        }
        let ing_n = checked_count(i32::from(ing_count), "multisell.ingredients", r.remaining(), 10)?;
        let mut ingredients = Vec::with_capacity(ing_n);
        let mut ingredient_enchants = Vec::with_capacity(ing_n);
        for _ in 0..ing_n {
            let iid = r.read_h()?;
            let _class2 = r.read_h()?;
            let amt = r.read_d()?;
            let iench = r.read_h()?;
            ingredients.push((iid, amt));
            ingredient_enchants.push(iench);
        }
        entries.push(MultiSellEntrySummary {
            entry_id,
            product_id,
            product_amount,
            product_enchant,
            ingredient_count: ing_count,
            ingredients,
            ingredient_enchants,
        });
    }
    Ok(MultiSellListPacket {
        list_id,
        page,
        finished,
        page_size,
        entries,
    })
}

/// Decoded `DoorInfo` (`0x4c`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoorInfoPacket {
    pub object_id: i32,
    pub door_id: i32,
}

/// Decodes `DoorInfo` (`0x4c`): canonical C4 `"cdd"` (`object_id`, `door_id`).
pub fn decode_door_info(buf: &[u8]) -> Result<DoorInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x4c)?;
    let object_id = r.read_d()?;
    let door_id = r.read_d()?;
    Ok(DoorInfoPacket { object_id, door_id })
}

/// Decoded `DoorStatusUpdate` (`0x4d`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoorStatusUpdatePacket {
    pub object_id: i32,
    pub is_open: bool,
    pub damage: i32,
    pub attackable: bool,
    pub door_id: i32,
    pub max_hp: i32,
    pub hp: i32,
}

/// Decoded `AskJoinAlly` (`0xa8`, `cdSSS`) -> `(requestor_id, requestor_clan_name, ally_name, requestor_name)`.
pub fn decode_ask_join_ally(buf: &[u8]) -> Result<(i32, String, String, String), DecodeError> {
    let mut r = begin_decode(buf, 0xa8)?;
    let requestor_id = r.read_d()?;
    let requestor_clan_name = r.read_s()?;
    let ally_name = r.read_s()?;
    let requestor_name = r.read_s()?;
    Ok((requestor_id, requestor_clan_name, ally_name, requestor_name))
}

/// Decoded `AllyCrest` (`0xae`) -> `(crest_id, bytes)`.
pub fn decode_ally_crest(buf: &[u8]) -> Result<(i32, Vec<u8>), DecodeError> {
    let mut r = begin_decode(buf, 0xae)?;
    let crest_id = r.read_d()?;
    let len_raw = r.read_d()?;
    let len = usize::try_from(len_raw).map_err(|_| DecodeError::InvalidCount {
        field: "ally_crest.len",
        count: i64::from(len_raw),
    })?;
    let bytes = r.read_b(len)?.to_vec();
    Ok((crest_id, bytes))
}

/// Decoded `RelationChanged` (`0xce`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelationChangedPacket {
    pub actor_id: i32,
    pub relation: i32,
    pub auto_attackable: i32,
    pub karma: i32,
    pub pvp_flag: i32,
}

/// Decodes `RelationChanged` (`0xce`).
pub fn decode_relation_changed(buf: &[u8]) -> Result<RelationChangedPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xce)?;
    Ok(RelationChangedPacket {
        actor_id: r.read_d()?,
        relation: r.read_d()?,
        auto_attackable: r.read_d()?,
        karma: r.read_d()?,
        pvp_flag: r.read_d()?,
    })
}

/// Decodes `DoorStatusUpdate` (`0x4d`).
pub fn decode_door_status_update(buf: &[u8]) -> Result<DoorStatusUpdatePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x4d)?;
    let object_id = r.read_d()?;
    let closed_flag = r.read_d()?;
    let damage = r.read_d()?;
    let attackable = r.read_d()? != 0;
    let door_id = r.read_d()?;
    let max_hp = r.read_d()?;
    let hp = r.read_d()?;
    Ok(DoorStatusUpdatePacket {
        object_id,
        is_open: closed_flag == 0,
        damage,
        attackable,
        door_id,
        max_hp,
        hp,
    })
}

/// Decoded `MagicSkillUse` / `SkillStarted` (`0x48`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MagicSkillUsePacket {
    pub actor_id: i32,
    pub target_id: i32,
    pub skill_id: i32,
    pub skill_level: i32,
    pub hit_time_ms: i32,
    pub reuse_ms: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Decodes `MagicSkillUse` (`0x48`).
pub fn decode_magic_skill_use(buf: &[u8]) -> Result<MagicSkillUsePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x48)?;
    Ok(MagicSkillUsePacket {
        actor_id: r.read_d()?,
        target_id: r.read_d()?,
        skill_id: r.read_d()?,
        skill_level: r.read_d()?,
        hit_time_ms: r.read_d()?,
        reuse_ms: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
    })
}

/// Decodes `MagicSkillCanceld` (`0x49`).
pub fn decode_magic_skill_canceld(buf: &[u8]) -> Result<i32, DecodeError> {
    let mut r = begin_decode(buf, 0x49)?;
    Ok(r.read_d()?)
}

/// Decoded `MagicSkillLaunched` (`0x76`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MagicSkillLaunchedPacket {
    pub actor_id: i32,
    pub skill_id: i32,
    pub skill_level: i32,
    pub target_ids: Vec<i32>,
}

/// Decodes `MagicSkillLaunched` (`0x76`).
pub fn decode_magic_skill_launched(buf: &[u8]) -> Result<MagicSkillLaunchedPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x76)?;
    let actor_id = r.read_d()?;
    let skill_id = r.read_d()?;
    let skill_level = r.read_d()?;
    let raw_count = r.read_d()?;
    let count = checked_count(
        raw_count,
        "MagicSkillLaunched.target_ids",
        buf.len().saturating_sub(17),
        4,
    )?;
    let mut target_ids = Vec::with_capacity(count);
    for _ in 0..count {
        target_ids.push(r.read_d()?);
    }
    Ok(MagicSkillLaunchedPacket {
        actor_id,
        skill_id,
        skill_level,
        target_ids,
    })
}

/// Decodes `SkillCoolTime` (`0xc1`) into `(skill_id, level, duration_sec, remaining_sec)` entries.
pub fn decode_skill_cool_time(buf: &[u8]) -> Result<Vec<(i32, i32, i32, i32)>, DecodeError> {
    let mut r = begin_decode(buf, 0xc1)?;
    let count = checked_count(r.read_d()?, "SkillCoolTime.entries", r.remaining(), 16)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        entries.push((r.read_d()?, r.read_d()?, r.read_d()?, r.read_d()?));
    }
    Ok(entries)
}

/// Decoded `DropItem` (`0x0c`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropItemPacket {
    pub dropper_id: i32,
    pub object_id: i32,
    pub item_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub stackable: bool,
    pub amount: i32,
}

/// Decodes `DropItem` (`0x0c`).
pub fn decode_drop_item(buf: &[u8]) -> Result<DropItemPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x0c)?;
    Ok(DropItemPacket {
        dropper_id: r.read_d()?,
        object_id: r.read_d()?,
        item_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
        stackable: r.read_d()? != 0,
        amount: r.read_d()?,
    })
}

/// Decoded `ConfirmDlg` (`0xed`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmDlgPacket {
    pub message_id: i32,
    pub requester_id: Option<i32>,
    pub params: Vec<SysMsgParam>,
}

/// Decodes `ConfirmDlg` (`0xed`).
pub fn decode_confirm_dlg(buf: &[u8]) -> Result<ConfirmDlgPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xed)?;
    let message_id = r.read_d()?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "confirm_dlg.params", r.remaining(), 4)?;
    let mut params = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = r.read_d()?;
        let p = match kind {
            0 => SysMsgParam::Text(r.read_s()?),
            1..=3 => SysMsgParam::Int {
                kind,
                value: r.read_d()?,
            },
            4 => {
                let id = r.read_d()?;
                let lvl = r.read_d()?;
                SysMsgParam::Skill { id, level: lvl }
            }
            7 => SysMsgParam::Zone {
                x: r.read_d()?,
                y: r.read_d()?,
                z: r.read_d()?,
            },
            _ => SysMsgParam::Int {
                kind,
                value: r.read_d()?,
            },
        };
        params.push(p);
    }
    Ok(ConfirmDlgPacket {
        message_id,
        requester_id: None,
        params,
    })
}

/// One row of `HennaEquipList` (`0xe2`) or `HennaUnequipList` (`0xe5`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HennaListRow {
    pub symbol_id: i32,
    pub dye_id: i32,
    pub amount: i32,
    pub price: i32,
    pub equipped_flag: i32,
}

/// Decoded `HennaEquipList` (`0xe2`) or `HennaUnequipList` (`0xe5`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HennaListPacket {
    pub adena: i32,
    pub slots: i32,
    pub rows: Vec<HennaListRow>,
}

/// Decodes `HennaEquipList` (`0xe2`).
pub fn decode_henna_equip_list(buf: &[u8]) -> Result<HennaListPacket, DecodeError> {
    decode_henna_list_common(buf, 0xe2)
}

/// Decodes `HennaUnequipList` (`0xe5`).
pub fn decode_henna_unequip_list(buf: &[u8]) -> Result<HennaListPacket, DecodeError> {
    decode_henna_list_common(buf, 0xe5)
}

fn decode_henna_list_common(buf: &[u8], opcode: u8) -> Result<HennaListPacket, DecodeError> {
    let mut r = begin_decode(buf, opcode)?;
    let adena = r.read_d()?;
    let slots = r.read_d()?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "henna_list.rows", r.remaining(), 20)?;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        rows.push(HennaListRow {
            symbol_id: r.read_d()?,
            dye_id: r.read_d()?,
            amount: r.read_d()?,
            price: r.read_d()?,
            equipped_flag: r.read_d()?,
        });
    }
    Ok(HennaListPacket { adena, slots, rows })
}

/// Decoded `HennaItemInfo` (`0xe3`) or `HennaItemRemoveInfo` (`0xe6`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HennaItemInfoPacket {
    pub symbol_id: i32,
    pub dye_id: i32,
    pub amount: i32,
    pub price: i32,
    pub able: i32,
    pub adena: i32,
    /// `[INT, STR, CON, MEN, DEX, WIT]` current values.
    pub current_stats: [i32; 6],
    /// `[INT, STR, CON, MEN, DEX, WIT]` projected values after equip/remove (signed i8 byte).
    pub projected_stats: [i8; 6],
}

/// Decodes `HennaItemInfo` (`0xe3`).
pub fn decode_henna_item_info(buf: &[u8]) -> Result<HennaItemInfoPacket, DecodeError> {
    decode_henna_item_info_common(buf, 0xe3)
}

/// Decodes `HennaItemRemoveInfo` (`0xe6`).
pub fn decode_henna_item_remove_info(buf: &[u8]) -> Result<HennaItemInfoPacket, DecodeError> {
    decode_henna_item_info_common(buf, 0xe6)
}

fn decode_henna_item_info_common(buf: &[u8], opcode: u8) -> Result<HennaItemInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, opcode)?;
    let symbol_id = r.read_d()?;
    let dye_id = r.read_d()?;
    let amount = r.read_d()?;
    let price = r.read_d()?;
    let able = r.read_d()?;
    let adena = r.read_d()?;
    let mut current_stats = [0i32; 6];
    let mut projected_stats = [0i8; 6];
    for i in 0..6 {
        current_stats[i] = r.read_d()?;
        projected_stats[i] = r.read_c()? as i8;
    }
    Ok(HennaItemInfoPacket {
        symbol_id,
        dye_id,
        amount,
        price,
        able,
        adena,
        current_stats,
        projected_stats,
    })
}

/// Decoded `HennaInfo` (`0xe4`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HennaInfoPacket {
    /// `[INT, STR, CON, MEN, DEX, WIT]` net henna stat deltas (signed i8 bytes).
    pub stat_deltas: [i8; 6],
    pub slots: i32,
    pub drawn_symbol_ids: Vec<i32>,
}

/// Decodes `HennaInfo` (`0xe4`).
pub fn decode_henna_info(buf: &[u8]) -> Result<HennaInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xe4)?;
    let mut stat_deltas = [0i8; 6];
    for slot in &mut stat_deltas {
        *slot = r.read_c()? as i8;
    }
    let slots = r.read_d()?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "henna_info.drawn", r.remaining(), 8)?;
    let mut drawn_symbol_ids = Vec::with_capacity(count);
    for _ in 0..count {
        let sym = r.read_d()?;
        let _sym2 = r.read_d()?;
        drawn_symbol_ids.push(sym);
    }
    Ok(HennaInfoPacket {
        stat_deltas,
        slots,
        drawn_symbol_ids,
    })
}

/// Decoded `ExFishingStart` (`0xfe 0x13`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExFishingStartPacket {
    pub object_id: i32,
    pub fish_type: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Decodes `ExFishingStart` (`0xfe 0x13`, 23 bytes `(ch)ddddd`).
pub fn decode_ex_fishing_start(buf: &[u8]) -> Result<ExFishingStartPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x13 {
        return Err(DecodeError::InvalidCount {
            field: "ex_fishing_start.sub",
            count: i64::from(sub),
        });
    }
    Ok(ExFishingStartPacket {
        object_id: r.read_d()?,
        fish_type: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
    })
}

/// Decoded `ExFishingEnd` (`0xfe 0x14`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExFishingEndPacket {
    pub object_id: i32,
    pub is_win: bool,
}

/// Decodes `ExFishingEnd` (`0xfe 0x14`).
pub fn decode_ex_fishing_end(buf: &[u8]) -> Result<ExFishingEndPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x14 {
        return Err(DecodeError::InvalidCount {
            field: "ex_fishing_end.sub",
            count: i64::from(sub),
        });
    }
    Ok(ExFishingEndPacket {
        object_id: r.read_d()?,
        is_win: r.read_c()? != 0,
    })
}

/// Decoded `ExFishingStartCombat` (`0xfe 0x15`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExFishingStartCombatPacket {
    pub object_id: i32,
    pub time_sec: i32,
    pub hp: i32,
    pub mode: u8,
    pub lure_type: u8,
}

/// Decodes `ExFishingStartCombat` (`0xfe 0x15`, `chdddcc`).
pub fn decode_ex_fishing_start_combat(
    buf: &[u8],
) -> Result<ExFishingStartCombatPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x15 {
        return Err(DecodeError::InvalidCount {
            field: "ex_fishing_start_combat.sub",
            count: i64::from(sub),
        });
    }
    Ok(ExFishingStartCombatPacket {
        object_id: r.read_d()?,
        time_sec: r.read_d()?,
        hp: r.read_d()?,
        mode: r.read_c()?,
        lure_type: r.read_c()?,
    })
}

/// Decoded `ExFishingHpRegen` (`0xfe 0x16`, `chdddcccd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExFishingHpRegenPacket {
    pub object_id: i32,
    pub time_sec: i32,
    pub fish_hp: i32,
    pub hp_mode: u8,
    pub good_use: u8,
    pub anim: u8,
    pub penalty: i32,
}

/// Decodes `ExFishingHpRegen` (`0xfe 0x16`, `chdddcccd`).
pub fn decode_ex_fishing_hp_regen(buf: &[u8]) -> Result<ExFishingHpRegenPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x16 {
        return Err(DecodeError::InvalidCount {
            field: "ex_fishing_hp_regen.sub",
            count: i64::from(sub),
        });
    }
    Ok(ExFishingHpRegenPacket {
        object_id: r.read_d()?,
        time_sec: r.read_d()?,
        fish_hp: r.read_d()?,
        hp_mode: r.read_c()?,
        good_use: r.read_c()?,
        anim: r.read_c()?,
        penalty: r.read_d()?,
    })
}

/// Decoded `RecipeBookItemList` (`0xd6`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeBookItemListPacket {
    pub dwarven: bool,
    pub max_mp: i32,
    pub recipe_ids: Vec<i32>,
}

/// Decodes `RecipeBookItemList` (`0xd6`).
pub fn decode_recipe_book_item_list(
    buf: &[u8],
) -> Result<RecipeBookItemListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xd6)?;
    let dwarven = r.read_d()? == 0;
    let max_mp = r.read_d()?;
    let count = r.read_d()?;
    if !(0..=2000).contains(&count) {
        return Err(DecodeError::InvalidCount {
            field: "recipe_book.count",
            count: i64::from(count),
        });
    }
    let mut recipe_ids = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
    for _ in 0..count {
        let rid = r.read_d()?;
        let _idx = r.read_d()?;
        recipe_ids.push(rid);
    }
    Ok(RecipeBookItemListPacket {
        dwarven,
        max_mp,
        recipe_ids,
    })
}

/// Decoded `RecipeItemMakeInfo` (`0xd7`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeItemMakeInfoPacket {
    pub recipe_id: i32,
    pub dwarven: bool,
    pub mp: i32,
    pub max_mp: i32,
    pub status: i32,
}

/// Decodes `RecipeItemMakeInfo` (`0xd7`).
pub fn decode_recipe_item_make_info(
    buf: &[u8],
) -> Result<RecipeItemMakeInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xd7)?;
    Ok(RecipeItemMakeInfoPacket {
        recipe_id: r.read_d()?,
        dwarven: r.read_d()? == 0,
        mp: r.read_d()?,
        max_mp: r.read_d()?,
        status: r.read_d()?,
    })
}

/// Decoded `RecipeShopManageList` (`0xd8`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeShopManageListPacket {
    pub dwarven: bool,
    pub mp: i32,
    pub max_mp: i32,
    pub book_recipe_ids: Vec<i32>,
    pub listed_entries: Vec<(i32, i32)>,
}

/// Decodes `RecipeShopManageList` (`0xd8`).
pub fn decode_recipe_shop_manage_list(
    buf: &[u8],
) -> Result<RecipeShopManageListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xd8)?;
    let dwarven = r.read_d()? == 0;
    let mp = r.read_d()?;
    let max_mp = r.read_d()?;
    let book_count = r.read_d()?;
    if !(0..=1024).contains(&book_count) {
        return Err(DecodeError::InvalidCount {
            field: "recipe_shop_manage.book_count",
            count: i64::from(book_count),
        });
    }
    let book_len = usize::try_from(book_count).unwrap_or(0);
    let mut book_recipe_ids = Vec::with_capacity(book_len);
    for _ in 0..book_len {
        let rid = r.read_d()?;
        let _idx = r.read_d()?;
        book_recipe_ids.push(rid);
    }
    let list_count = r.read_d()?;
    if !(0..=1024).contains(&list_count) {
        return Err(DecodeError::InvalidCount {
            field: "recipe_shop_manage.list_count",
            count: i64::from(list_count),
        });
    }
    let list_len = usize::try_from(list_count).unwrap_or(0);
    let mut listed_entries = Vec::with_capacity(list_len);
    for _ in 0..list_len {
        let rid = r.read_d()?;
        let _pad = r.read_d()?;
        let price = r.read_d()?;
        listed_entries.push((rid, price));
    }
    Ok(RecipeShopManageListPacket {
        dwarven,
        mp,
        max_mp,
        book_recipe_ids,
        listed_entries,
    })
}

/// Decoded `RecipeShopSellList` (`0xd9`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeShopSellListPacket {
    pub crafter_id: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub buyer_adena: i32,
    pub entries: Vec<(i32, i32)>,
}

/// Decodes `RecipeShopSellList` (`0xd9`).
pub fn decode_recipe_shop_sell_list(
    buf: &[u8],
) -> Result<RecipeShopSellListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xd9)?;
    let crafter_id = r.read_d()?;
    let mp = r.read_d()?;
    let max_mp = r.read_d()?;
    let buyer_adena = r.read_d()?;
    let count = r.read_d()?;
    if !(0..=1024).contains(&count) {
        return Err(DecodeError::InvalidCount {
            field: "recipe_shop_sell_list.count",
            count: i64::from(count),
        });
    }
    let len = usize::try_from(count).unwrap_or(0);
    let mut entries = Vec::with_capacity(len);
    for _ in 0..len {
        let rid = r.read_d()?;
        let _pad = r.read_d()?;
        let price = r.read_d()?;
        entries.push((rid, price));
    }
    Ok(RecipeShopSellListPacket {
        crafter_id,
        mp,
        max_mp,
        buyer_adena,
        entries,
    })
}

/// Decoded `RecipeShopItemInfo` (`0xda`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeShopItemInfoPacket {
    pub crafter_id: i32,
    pub recipe_id: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub status: i32,
    pub cost: i32,
}

/// Decodes `RecipeShopItemInfo` (`0xda`, `cdddddd`).
pub fn decode_recipe_shop_item_info(
    buf: &[u8],
) -> Result<RecipeShopItemInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xda)?;
    Ok(RecipeShopItemInfoPacket {
        crafter_id: r.read_d()?,
        recipe_id: r.read_d()?,
        mp: r.read_d()?,
        max_mp: r.read_d()?,
        status: r.read_d()?,
        cost: r.read_d()?,
    })
}

/// Decoded `RecipeShopMsg` (`0xdb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeShopMsgPacket {
    pub crafter_id: i32,
    pub title: String,
}

/// Decodes `RecipeShopMsg` (`0xdb`).
pub fn decode_recipe_shop_msg(buf: &[u8]) -> Result<RecipeShopMsgPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xdb)?;
    Ok(RecipeShopMsgPacket {
        crafter_id: r.read_d()?,
        title: r.read_s()?,
    })
}

/// Decoded `PetInfo` (`0xb1`) key fields for parity checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetInfoSummary {
    pub summon_type: i32,
    pub object_id: i32,
    pub template_id: i32,
    pub atk_spd: i32,
    pub run_spd: i32,
    pub walk_spd: i32,
    pub name: String,
    pub fed: i32,
    pub max_fed: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub level: i32,
    pub exp: i32,
    pub load: i32,
    pub max_load: i32,
}

/// Decodes `PetInfo` (`0xb1`) summary fields.
pub fn decode_pet_info_summary(buf: &[u8]) -> Result<PetInfoSummary, DecodeError> {
    let mut r = begin_decode(buf, 0xb1)?;
    let summon_type = r.read_d()?;
    let object_id = r.read_d()?;
    let raw_template_id = r.read_d()?;
    let template_id = if raw_template_id >= 1_000_000 {
        raw_template_id - 1_000_000
    } else {
        raw_template_id
    };
    let _attackable = r.read_d()?;
    let _x = r.read_d()?;
    let _y = r.read_d()?;
    let _z = r.read_d()?;
    let _head = r.read_d()?;
    let _pad = r.read_d()?;
    let _cast_spd = r.read_d()?;
    let atk_spd = r.read_d()?;
    let run_spd = r.read_d()?;
    let walk_spd = r.read_d()?;
    for _ in 0..6 {
        let _ = r.read_d()?;
    }
    for _ in 0..4 {
        let _ = r.read_f()?;
    }
    for _ in 0..3 {
        let _ = r.read_d()?;
    }
    for _ in 0..5 {
        let _ = r.read_c()?;
    }
    let name = r.read_s()?;
    let _title = r.read_s()?;
    let _ = r.read_d()?;
    let _owner_pvp = r.read_d()?;
    let _owner_karma = r.read_d()?;
    let fed = r.read_d()?;
    let max_fed = r.read_d()?;
    let hp = r.read_d()?;
    let max_hp = r.read_d()?;
    let mp = r.read_d()?;
    let max_mp = r.read_d()?;
    let _sp = r.read_d()?;
    let level = r.read_d()?;
    let exp = r.read_d()?;
    let _exp_this = r.read_d()?;
    let _exp_next = r.read_d()?;
    let load = r.read_d()?;
    let max_load = r.read_d()?;
    Ok(PetInfoSummary {
        summon_type,
        object_id,
        template_id,
        atk_spd,
        run_spd,
        walk_spd,
        name,
        fed,
        max_fed,
        hp,
        max_hp,
        mp,
        max_mp,
        level,
        exp,
        load,
        max_load,
    })
}

/// Decoded `PetItemList` (`0xb2`) entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetItemEntry {
    pub object_id: i32,
    pub item_id: i32,
    pub amount: i32,
    pub equipped: bool,
}

/// Decodes `PetItemList` (`0xb2`).
pub fn decode_pet_item_list(buf: &[u8]) -> Result<Vec<PetItemEntry>, DecodeError> {
    let mut r = begin_decode(buf, 0xb2)?;
    let raw_count = r.read_h()?;
    let count = checked_count(i32::from(raw_count), "pet_item_list.items", r.remaining(), 28)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let _class1 = r.read_h()?;
        let object_id = r.read_d()?;
        let item_id = r.read_d()?;
        let amount = r.read_d()?;
        let _class2 = r.read_h()?;
        let _custom1 = r.read_h()?;
        let equipped = r.read_h()? != 0;
        let _body = r.read_d()?;
        let _enchant = r.read_h()?;
        let _custom2 = r.read_h()?;
        items.push(PetItemEntry {
            object_id,
            item_id,
            amount,
            equipped,
        });
    }
    Ok(items)
}

/// Decoded `ExOlympiadUserInfo` (`0xfe 0x29`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExOlympiadUserInfoDecoded {
    pub side: u8,
    pub object_id: i32,
    pub name: String,
    pub class_id: i32,
    pub cur_hp: i32,
    pub max_hp: i32,
    pub cur_cp: i32,
    pub max_cp: i32,
}

/// Decodes `ExOlympiadUserInfo` (`0xfe 0x29`).
pub fn decode_ex_olympiad_user_info(buf: &[u8]) -> Result<ExOlympiadUserInfoDecoded, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x29 {
        return Err(DecodeError::InvalidCount {
            field: "ex_olympiad_user_info.sub",
            count: i64::from(sub),
        });
    }
    let side = r.read_c()?;
    let object_id = r.read_d()?;
    let name = r.read_s()?;
    let class_id = r.read_d()?;
    let cur_hp = r.read_d()?;
    let max_hp = r.read_d()?;
    let cur_cp = r.read_d()?;
    let max_cp = r.read_d()?;
    if r.remaining() > 11 {
        return Err(DecodeError::InvalidCount {
            field: "ex_olympiad_user_info.trailing",
            count: i64::try_from(r.remaining()).unwrap_or(i64::MAX),
        });
    }
    Ok(ExOlympiadUserInfoDecoded {
        side,
        object_id,
        name,
        class_id,
        cur_hp,
        max_hp,
        cur_cp,
        max_cp,
    })
}

/// Decoded `ExOlympiadSpelledInfo` (`0xfe 0x2a`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExOlympiadSpelledInfoDecoded {
    pub object_id: i32,
    pub effects: Vec<(i32, u16, i32)>,
}

/// Decodes `ExOlympiadSpelledInfo` (`0xfe 0x2a`).
pub fn decode_ex_olympiad_spelled_info(buf: &[u8]) -> Result<ExOlympiadSpelledInfoDecoded, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x2a {
        return Err(DecodeError::InvalidCount {
            field: "ex_olympiad_spelled_info.sub",
            count: i64::from(sub),
        });
    }
    let object_id = r.read_d()?;
    let count = checked_count(r.read_d()?, "ex_olympiad_spelled_info.effects", r.remaining(), 10)?;
    let mut effects = Vec::with_capacity(count);
    for _ in 0..count {
        effects.push((r.read_d()?, u16::from_le_bytes(r.read_h()?.to_le_bytes()), r.read_d()?));
    }
    if r.remaining() > 11 {
        return Err(DecodeError::InvalidCount {
            field: "ex_olympiad_spelled_info.trailing",
            count: i64::try_from(r.remaining()).unwrap_or(i64::MAX),
        });
    }
    Ok(ExOlympiadSpelledInfoDecoded { object_id, effects })
}

/// Decodes `ExOlympiadMode` (`0xfe 0x2b`) -> mode (`0`/`1`/`2`/`3`).
pub fn decode_ex_olympiad_mode(buf: &[u8]) -> Result<u8, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x2b {
        return Err(DecodeError::InvalidCount {
            field: "ex_olympiad_mode.sub",
            count: i64::from(sub),
        });
    }
    let mode = r.read_c()?;
    if r.remaining() > 11 {
        return Err(DecodeError::InvalidCount {
            field: "ex_olympiad_mode.trailing",
            count: i64::try_from(r.remaining()).unwrap_or(i64::MAX),
        });
    }
    Ok(mode)
}

/// Decodes `ExOlympiadMatchEnd` (`0xfe 0x2c`).
pub fn decode_ex_olympiad_match_end(buf: &[u8]) -> Result<(), DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x2c {
        return Err(DecodeError::InvalidCount {
            field: "ex_olympiad_match_end.sub",
            count: i64::from(sub),
        });
    }
    if r.remaining() > 11 {
        return Err(DecodeError::InvalidCount {
            field: "ex_olympiad_match_end.trailing",
            count: i64::try_from(r.remaining()).unwrap_or(i64::MAX),
        });
    }
    Ok(())
}

/// Decoded `SSQStatus` (`0xf5`) page 1 / page 3 header summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SsqStatusDecoded {
    Page1 {
        period: u8,
        cycle: i32,
        player_stone_contrib: i32,
        player_adena_collect: i32,
        dusk_stone_score: i32,
        dusk_festival_score: i32,
        dusk_total_score: i32,
        dusk_percent: u8,
        dawn_stone_score: i32,
        dawn_festival_score: i32,
        dawn_total_score: i32,
        dawn_percent: u8,
    },
    Page2 {
        period: u8,
        brackets: Vec<(u8, i32, i32, i32)>,
    },
    Page3 {
        period: u8,
        seals: Vec<(u8, u8, u8, u8)>,
    },
    Other {
        page: u8,
        period: u8,
    },
}

/// Decodes `SSQStatus` (`0xf5`).
pub fn decode_ssq_status(buf: &[u8]) -> Result<SsqStatusDecoded, DecodeError> {
    let mut r = begin_decode(buf, 0xf5)?;
    let page = r.read_c()?;
    let period = r.read_c()?;
    match page {
        1 => {
            let cycle = r.read_d()?;
            let _period_msg = r.read_d()?;
            let _rem_msg = r.read_d()?;
            let _player_cabal = r.read_c()?;
            let _player_seal = r.read_c()?;
            let player_stone_contrib = r.read_d()?;
            let player_adena_collect = r.read_d()?;
            let dusk_stone_score = r.read_d()?;
            let dusk_festival_score = r.read_d()?;
            let dusk_total_score = r.read_d()?;
            let dusk_percent = r.read_c()?;
            let dawn_stone_score = r.read_d()?;
            let dawn_festival_score = r.read_d()?;
            let dawn_total_score = r.read_d()?;
            let dawn_percent = r.read_c()?;
            Ok(SsqStatusDecoded::Page1 {
                period,
                cycle,
                player_stone_contrib,
                player_adena_collect,
                dusk_stone_score,
                dusk_festival_score,
                dusk_total_score,
                dusk_percent,
                dawn_stone_score,
                dawn_festival_score,
                dawn_total_score,
                dawn_percent,
            })
        }
        2 => {
            let _flag = r.read_h()?;
            let raw_count = r.read_c()?;
            let mut brackets = Vec::with_capacity(usize::from(raw_count));
            for _ in 0..raw_count {
                let id = r.read_c()?;
                let pts = r.read_d()?;
                let dusk_score = r.read_d()?;
                let dusk_names = r.read_c()?;
                for _ in 0..dusk_names {
                    let _ = r.read_s()?;
                }
                let dawn_score = r.read_d()?;
                let dawn_names = r.read_c()?;
                for _ in 0..dawn_names {
                    let _ = r.read_s()?;
                }
                brackets.push((id, pts, dusk_score, dawn_score));
            }
            Ok(SsqStatusDecoded::Page2 { period, brackets })
        }
        3 => {
            let _hold_pct = r.read_c()?;
            let _claim_pct = r.read_c()?;
            let raw_count = r.read_c()?;
            let count = checked_count(i32::from(raw_count), "ssq_status.seals", r.remaining(), 4)?;
            let mut seals = Vec::with_capacity(count);
            for _ in 0..count {
                seals.push((r.read_c()?, r.read_c()?, r.read_c()?, r.read_c()?));
            }
            Ok(SsqStatusDecoded::Page3 { period, seals })
        }
        _ => Ok(SsqStatusDecoded::Other { page, period }),
    }
}

/// Decoded entry in C4 `ExShowSeedSetting` (`0xfe:0x1f`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeedSettingDecodedEntry {
    pub seed_id: i32,
    pub level: i32,
    pub reward1_id: i32,
    pub reward2_id: i32,
    pub sales_limit: i32,
    pub base_price: i32,
    pub min_price: i32,
    pub max_price: i32,
    pub today_sales: i32,
    pub today_price: i32,
    pub next_sales: i32,
    pub next_price: i32,
}

/// Decoded C4 `ExShowSeedSetting` (`0xfe:0x1f`) packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExShowSeedSettingDecoded {
    pub manor_id: i32,
    pub entries: Vec<SeedSettingDecodedEntry>,
}

/// Decodes C4 `ExShowSeedSetting` (`0xfe:0x1f`) strictly (rejects trailing bytes).
pub fn decode_ex_show_seed_setting(buf: &[u8]) -> Result<ExShowSeedSettingDecoded, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x001f {
        return Err(DecodeError::InvalidCount {
            field: "ex_show_seed_setting.sub_op",
            count: i64::from(sub),
        });
    }
    let manor_id = r.read_d()?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "ex_show_seed_setting.count", r.remaining(), 50)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let seed_id = r.read_d()?;
        let level = r.read_d()?;
        let r1_tag = r.read_c()?;
        if r1_tag != 1 {
            return Err(DecodeError::InvalidCount {
                field: "ex_show_seed_setting.r1_tag",
                count: i64::from(r1_tag),
            });
        }
        let reward1_id = r.read_d()?;
        let r2_tag = r.read_c()?;
        if r2_tag != 1 {
            return Err(DecodeError::InvalidCount {
                field: "ex_show_seed_setting.r2_tag",
                count: i64::from(r2_tag),
            });
        }
        let reward2_id = r.read_d()?;
        entries.push(SeedSettingDecodedEntry {
            seed_id,
            level,
            reward1_id,
            reward2_id,
            sales_limit: r.read_d()?,
            base_price: r.read_d()?,
            min_price: r.read_d()?,
            max_price: r.read_d()?,
            today_sales: r.read_d()?,
            today_price: r.read_d()?,
            next_sales: r.read_d()?,
            next_price: r.read_d()?,
        });
    }
    let rem = r.remaining();
    // Matches `PacketWriter::finish(true)` checksum padding (8-byte aligned, 4..=11 zero bytes).
    if buf.len() % 8 != 0 || !(4..=11).contains(&rem) || buf[buf.len() - rem..].iter().any(|&b| b != 0) {
        return Err(DecodeError::InvalidCount {
            field: "ex_show_seed_setting.trailing",
            count: rem as i64,
        });
    }
    Ok(ExShowSeedSettingDecoded { manor_id, entries })
}

/// Decoded entry in C4 `ExShowCropSetting` (`0xfe:0x20`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropSettingDecodedEntry {
    pub crop_id: i32,
    pub level: i32,
    pub reward1_id: i32,
    pub reward2_id: i32,
    pub buy_limit: i32,
    pub base_price: i32,
    pub min_price: i32,
    pub max_price: i32,
    pub today_buy: i32,
    pub today_price: i32,
    pub today_reward_type: u8,
    pub next_buy: i32,
    pub next_price: i32,
    pub next_reward_type: u8,
}

/// Decoded C4 `ExShowCropSetting` (`0xfe:0x20`) packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExShowCropSettingDecoded {
    pub manor_id: i32,
    pub entries: Vec<CropSettingDecodedEntry>,
}

/// Decodes C4 `ExShowCropSetting` (`0xfe:0x20`) strictly (rejects trailing bytes).
pub fn decode_ex_show_crop_setting(buf: &[u8]) -> Result<ExShowCropSettingDecoded, DecodeError> {
    let mut r = begin_decode(buf, 0xfe)?;
    let sub = r.read_h()?;
    if sub != 0x0020 {
        return Err(DecodeError::InvalidCount {
            field: "ex_show_crop_setting.sub_op",
            count: i64::from(sub),
        });
    }
    let manor_id = r.read_d()?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "ex_show_crop_setting.count", r.remaining(), 52)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let crop_id = r.read_d()?;
        let level = r.read_d()?;
        let r1_tag = r.read_c()?;
        if r1_tag != 1 {
            return Err(DecodeError::InvalidCount {
                field: "ex_show_crop_setting.r1_tag",
                count: i64::from(r1_tag),
            });
        }
        let reward1_id = r.read_d()?;
        let r2_tag = r.read_c()?;
        if r2_tag != 1 {
            return Err(DecodeError::InvalidCount {
                field: "ex_show_crop_setting.r2_tag",
                count: i64::from(r2_tag),
            });
        }
        let reward2_id = r.read_d()?;
        entries.push(CropSettingDecodedEntry {
            crop_id,
            level,
            reward1_id,
            reward2_id,
            buy_limit: r.read_d()?,
            base_price: r.read_d()?,
            min_price: r.read_d()?,
            max_price: r.read_d()?,
            today_buy: r.read_d()?,
            today_price: r.read_d()?,
            today_reward_type: r.read_c()?,
            next_buy: r.read_d()?,
            next_price: r.read_d()?,
            next_reward_type: r.read_c()?,
        });
    }
    let rem = r.remaining();
    // Matches `PacketWriter::finish(true)` checksum padding (8-byte aligned, 4..=11 zero bytes).
    if buf.len() % 8 != 0 || !(4..=11).contains(&rem) || buf[buf.len() - rem..].iter().any(|&b| b != 0) {
        return Err(DecodeError::InvalidCount {
            field: "ex_show_crop_setting.trailing",
            count: rem as i64,
        });
    }
    Ok(ExShowCropSettingDecoded { manor_id, entries })
}

/// Decoded `PurchaseList` (`0x11`) summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurchaseListPacket {
    pub list_id: i32,
    pub entries: Vec<(i32, i64)>,
}

/// Decodes the header `(wh_type, adena, count)` of `WareHouseWithdrawalList (0x42)`.
pub fn decode_warehouse_withdrawal_header(buf: &[u8]) -> Result<(i16, i32, i16), DecodeError> {
    let mut r = begin_decode(buf, 0x42)?;
    let wh_type = r.read_h()?;
    let adena = r.read_d()?;
    let count = r.read_h()?;
    Ok((wh_type, adena, count))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WarehouseListItem {
    pub object_id: i32,
    pub item_id: i32,
    pub amount: i32,
    pub enchant: i16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WarehouseListPacket {
    pub wh_type: i16,
    pub adena: i32,
    pub items: Vec<WarehouseListItem>,
}

/// Decodes `WareHouseDepositList (0x41)` or `WareHouseWithdrawalList (0x42)` payload items.
pub fn decode_warehouse_list(
    buf: &[u8],
    expected_opcode: u8,
) -> Result<WarehouseListPacket, DecodeError> {
    let mut r = begin_decode(buf, expected_opcode)?;
    let wh_type = r.read_h()?;
    let adena = r.read_d()?;
    let raw_count = r.read_h()?;
    let count = checked_count(i32::from(raw_count), "warehouse_list.items", r.remaining(), 32)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let _class1 = r.read_h()?;
        let object_id = r.read_d()?;
        let item_id = r.read_d()?;
        let amount = r.read_d()?;
        let _class2 = r.read_h()?;
        let _custom1 = r.read_h()?;
        let _body_part = r.read_d()?;
        let enchant = r.read_h()?;
        let _custom2 = r.read_h()?;
        let _custom3 = r.read_h()?;
        let _object_id2 = r.read_d()?;
        items.push(WarehouseListItem {
            object_id,
            item_id,
            amount,
            enchant,
        });
    }
    Ok(WarehouseListPacket {
        wh_type,
        adena,
        items,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageToListPacket {
    pub recipients: Vec<(i32, String)>,
}

/// Decodes C4 `PackageToList (0xc2)`.
pub fn decode_package_to_list(buf: &[u8]) -> Result<PackageToListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xc2)?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "package_to_list.recipients", r.remaining(), 6)?;
    let mut recipients = Vec::with_capacity(count);
    for _ in 0..count {
        let char_id = r.read_d()?;
        let name = r.read_s()?;
        recipients.push((char_id, name));
    }
    Ok(PackageToListPacket { recipients })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageSendableListPacket {
    pub target_char_id: i32,
    pub adena: i32,
    pub items: Vec<WarehouseListItem>,
}

/// Decodes C4 `PackageSendableList (0xc3)`.
pub fn decode_package_sendable_list(buf: &[u8]) -> Result<PackageSendableListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xc3)?;
    let target_char_id = r.read_d()?;
    let adena = r.read_d()?;
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "package_sendable_list.items", r.remaining(), 32)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let _class1 = r.read_h()?;
        let object_id = r.read_d()?;
        let item_id = r.read_d()?;
        let amount = r.read_d()?;
        let _class2 = r.read_h()?;
        let _custom1 = r.read_h()?;
        let _body_part = r.read_d()?;
        let enchant = r.read_h()?;
        let _custom2 = r.read_h()?;
        let _custom3 = r.read_h()?;
        let _object_id2 = r.read_d()?;
        items.push(WarehouseListItem {
            object_id,
            item_id,
            amount,
            enchant,
        });
    }
    Ok(PackageSendableListPacket {
        target_char_id,
        adena,
        items,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateStoreListSellPacket {
    pub seller_id: i32,
    pub package_sale: bool,
    pub adena: u32,
    /// `(object_id, self_id, qty, price)`
    pub items: Vec<(i32, i32, u32, u32)>,
}

/// Decodes `PrivateStoreListSell (0x9b)`.
pub fn decode_private_store_list_sell(
    buf: &[u8],
) -> Result<PrivateStoreListSellPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x9b)?;
    let seller_id = r.read_d()?;
    let package_sale = r.read_d()? != 0;
    let adena = u32::from_le_bytes(r.read_d()?.to_le_bytes());
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "private_store_list_sell.items", r.remaining(), 34)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let _class2 = r.read_d()?;
        let object_id = r.read_d()?;
        let self_id = r.read_d()?;
        let qty = u32::from_le_bytes(r.read_d()?.to_le_bytes());
        let _unk1 = r.read_h()?;
        let _enchant = r.read_h()?;
        let _unk2 = r.read_h()?;
        let _body_part = r.read_d()?;
        let price = u32::from_le_bytes(r.read_d()?.to_le_bytes());
        let _ref_price = r.read_d()?;
        items.push((object_id, self_id, qty, price));
    }
    Ok(PrivateStoreListSellPacket {
        seller_id,
        package_sale,
        adena,
        items,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateStoreListBuyPacket {
    pub buyer_id: i32,
    pub adena: u32,
    /// `(object_id, self_id, count, price)`
    pub items: Vec<(i32, i32, i32, i32)>,
}

/// Decodes `PrivateStoreListBuy (0xb8)`.
pub fn decode_private_store_list_buy(
    buf: &[u8],
) -> Result<PrivateStoreListBuyPacket, DecodeError> {
    let mut r = begin_decode(buf, 0xb8)?;
    let buyer_id = r.read_d()?;
    let adena = u32::from_le_bytes(r.read_d()?.to_le_bytes());
    let raw_count = r.read_d()?;
    let count = checked_count(raw_count, "private_store_list_buy.items", r.remaining(), 34)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let object_id = r.read_d()?;
        let self_id = r.read_d()?;
        let _enchant = r.read_h()?;
        let amount = r.read_d()?;
        let _ref_price = r.read_d()?;
        let _unk = r.read_h()?;
        let _body_part = r.read_d()?;
        let _class2 = r.read_h()?;
        let price = r.read_d()?;
        let _amount2 = r.read_d()?;
        items.push((object_id, self_id, amount, price));
    }
    Ok(PrivateStoreListBuyPacket {
        buyer_id,
        adena,
        items,
    })
}

/// Decodes `PurchaseList` (`0x11`).
pub fn decode_purchase_list(buf: &[u8]) -> Result<PurchaseListPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x11)?;
    let _money = r.read_d()?;
    let list_id = r.read_d()?;
    let raw_count = r.read_h()?;
    let count = checked_count(i32::from(raw_count), "purchase_list.items", r.remaining(), 32)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let _class1 = r.read_h()?;
        let _obj_id = r.read_d()?;
        let self_id = r.read_d()?;
        let _amount = r.read_d()?;
        let _class2 = r.read_h()?;
        let _custom1 = r.read_h()?;
        let _body = r.read_d()?;
        let _enchant = r.read_h()?;
        let _custom2 = r.read_h()?;
        let _custom3 = r.read_h()?;
        let price = i64::from(u32::from_le_bytes(r.read_d()?.to_le_bytes()));
        entries.push((self_id, price));
    }
    Ok(PurchaseListPacket { list_id, entries })
}

/// Returns human-readable packet name for diagnostics.
pub fn server_packet_name(pkt: &LoggedPacket) -> String {
    match pkt.opcode {
        Some(0x01) => "MoveToLocation".to_string(),
        Some(0x03) => "CharInfo".to_string(),
        Some(0x04) => "UserInfo".to_string(),
        Some(0x05) => "Attack".to_string(),
        Some(0x06) => "Die".to_string(),
        Some(0x07) => "Revive".to_string(),
        Some(0x0e) => "StatusUpdate".to_string(),
        Some(0x0f) => "NpcHtml".to_string(),
        Some(0x10) => "SellList".to_string(),
        Some(0x11) => "PurchaseList".to_string(),
        Some(0x16) => "NpcInfo".to_string(),
        Some(0x1b) => "ItemsList".to_string(),
        Some(0x1e) => "TradeStart".to_string(),
        Some(0x20) => "TradeOwnAdd".to_string(),
        Some(0x21) => "TradeOtherAdd".to_string(),
        Some(0x22) => "TradeDone".to_string(),
        Some(0x25) => "ActionFailed".to_string(),
        Some(0x28) => "TeleportToLocation".to_string(),
        Some(0x2d) => "SocialAction".to_string(),
        Some(0x39) => "AskForTeamUp".to_string(),
        Some(0x3a) => "JoinParty".to_string(),
        Some(0x41) => "WareHouseDepositList".to_string(),
        Some(0x42) => "WareHouseWithdrawalList".to_string(),
        Some(0xc2) => "PackageToList".to_string(),
        Some(0xc3) => "PackageSendableList".to_string(),
        Some(0x4a) => "Speak".to_string(),
        Some(0x4e) => "PartySmallWindowAll".to_string(),
        Some(0x4f) => "PartySmallWindowAdd".to_string(),
        Some(0x50) => "PartySmallWindowDeleteAll".to_string(),
        Some(0x51) => "PartySmallWindowDelete".to_string(),
        Some(0x52) => "PartySmallWindowUpdate".to_string(),
        Some(0x58) => "SkillsList".to_string(),
        Some(0x5e) => "TradeRequest".to_string(),
        Some(0x64) => "SystemMessage".to_string(),
        Some(0x6e) => "ShowBoard".to_string(),
        Some(0x74) => "TradeUpdate".to_string(),
        Some(0x7e) => "LogoutSuccess".to_string(),
        Some(0x80) => "QuestList".to_string(),
        Some(0x81) => "EnchantResult".to_string(),
        Some(0x98) => "PlaySound".to_string(),
        Some(0xa6) => "DestSelected".to_string(),
        Some(0xa7) => "PartyMemberPosition".to_string(),
        Some(0xb1) => "PetInfo".to_string(),
        Some(0xd0) => "MultiSellList".to_string(),
        Some(0xf5) => "SSQStatus".to_string(),
        Some(0xfe) if is_ex_storage_max_count(pkt) => "ExStorageMaxCount".to_string(),
        Some(op) => format!("0x{op:02x}"),
        None => "empty".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_user_info_with_cubics(cubics: &[i16]) -> Vec<u8> {
        let mut w = PacketWriter::new(0x04);
        w.write_d(100); // x
        w.write_d(200); // y
        w.write_d(300); // z
        w.write_d(0); // boat
        w.write_d(42); // actor_id
        w.write_s("HeadlessChar1");
        w.write_d(0); // race
        w.write_d(0); // sex
        w.write_d(14); // class_id
        w.write_d(40); // level
        w.write_d(1000); // exp
        for _ in 0..6 {
            w.write_d(30); // base stats
        }
        w.write_d(900); // max_hp
        w.write_d(800); // hp
        w.write_d(500); // max_mp
        w.write_d(450); // mp
        w.write_d(123); // sp
        w.write_d(10); // load
        w.write_d(1000); // max_load
        w.write_d(0);
        for _ in 0..32 {
            w.write_d(0); // paperdoll
        }
        w.write_d(111); // p_atk
        w.write_d(379); // atk_spd
        w.write_d(99); // p_def
        w.write_d(50); // evasion
        w.write_d(50); // accuracy
        w.write_d(40); // critical
        w.write_d(101); // m_atk
        w.write_d(333); // cast_spd
        w.write_d(379); // atk_spd2
        w.write_d(88); // m_def
        w.write_d(0); // pvp_flag
        w.write_d(0); // karma
        w.write_d(120); // run_spd
        w.write_d(80); // walk_spd
        for _ in 0..6 {
            w.write_d(0);
        }
        for _ in 0..4 {
            w.write_f(1.0);
        }
        for _ in 0..4 {
            w.write_d(0);
        }
        w.write_s("Title");
        w.write_d(0); // clan_id
        w.write_d(0); // crest
        w.write_d(0); // ally_id
        w.write_d(0); // ally_crest
        w.write_d(0); // relation
        w.write_c(0); // mount_type
        w.write_c(0); // store_type
        w.write_c(0); // is_crafter
        w.write_d(0); // pk
        w.write_d(0); // pvp
        w.write_h(i16::try_from(cubics.len()).expect("cubics len"));
        for &cid in cubics {
            w.write_h(cid);
        }
        w.write_c(0);
        w.write_d(0); // abnormal_mask
        w.write_c(0);
        w.write_d(0); // privileges
        for _ in 0..7 {
            w.write_d(0);
        }
        w.write_h(0); // rec_remain
        w.write_h(0); // eval_score
        w.write_d(0); // mount_npc
        w.write_h(80); // inv_limit
        w.write_d(14); // class_id2
        w.write_d(0);
        w.write_d(300); // max_cp
        w.write_d(250); // cp
        w.finish(false)
    }

    #[test]
    fn decode_user_info_extracts_cubics_and_rejects_truncated_cubics() {
        let ok_frame = build_user_info_with_cubics(&[1, 3]);
        let ui = decode_user_info(&ok_frame).expect("valid UserInfo with cubics");
        assert_eq!(ui.actor_id, 42);
        assert_eq!(ui.p_atk, 111);
        assert_eq!(ui.m_atk, 101);
        assert_eq!(ui.cubics, vec![1, 3]);
        assert_eq!(ui.max_cp, 300);
        assert_eq!(ui.cp, 250);

        let mut trunc_frame = build_user_info_with_cubics(&[1, 3]);
        // Truncate right inside the cubics payload by finding the tail after "Title".
        let title_bytes: Vec<u8> = "Title"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .chain([0u8, 0u8])
            .collect();
        let pos = trunc_frame
            .windows(title_bytes.len())
            .position(|w| w == title_bytes.as_slice())
            .expect("title bytes")
            + title_bytes.len();
        // Skip clan(4)+crest(4)+ally(4)+ally_crest(4)+rel(4)+3x1+pk(4)+pvp(4)+cubics_len(2) = 33 bytes
        trunc_frame.truncate(pos + 33 + 2);
        assert!(decode_user_info(&trunc_frame).is_err());
    }

    #[test]
    fn decode_abnormal_status_entries_validates_bounds() {
        let mut w = PacketWriter::new(0x7f);
        w.write_h(1);
        w.write_d(1035);
        w.write_h(3);
        w.write_d(1200);
        let bytes = w.finish(false);
        assert_eq!(
            decode_abnormal_status_entries(&bytes).expect("valid 0x7f"),
            vec![(1035, 3, 1200)]
        );
        // 1 (opcode) + 2 (count) + 10 (entry) = 13 bytes; 12 bytes must fail bounds check.
        assert!(decode_abnormal_status_entries(&bytes[..12]).is_err());
    }

    #[test]
    fn decode_spawn_item_delete_object_and_party_spelled_validate_bounds() {
        let mut sw = PacketWriter::new(0x0b);
        sw.write_d(9001)
            .write_d(1835)
            .write_d(100)
            .write_d(200)
            .write_d(-300)
            .write_d(1)
            .write_d(5)
            .write_d(0);
        let sp = sw.finish(false);
        assert_eq!(
            decode_spawn_item(&sp).expect("valid 0x0b"),
            SpawnItemPacket {
                object_id: 9001,
                item_id: 1835,
                x: 100,
                y: 200,
                z: -300,
                stackable: true,
                amount: 5,
            }
        );
        assert!(decode_spawn_item(&sp[..20]).is_err());

        let mut dw = PacketWriter::new(0x12);
        dw.write_d(9001);
        let dp = dw.finish(false);
        assert_eq!(decode_delete_object_id(&dp).expect("valid 0x12"), 9001);
        assert!(decode_delete_object_id(&dp[..4]).is_err());

        let mut pw = PacketWriter::new(0xee);
        pw.write_d(0)
            .write_d(42)
            .write_d(1)
            .write_d(1040)
            .write_h(1)
            .write_d(1200);
        let pp = pw.finish(false);
        assert_eq!(
            decode_party_spelled(&pp).expect("valid 0xee"),
            PartySpelledPacket {
                summon: 0,
                object_id: 42,
                entries: vec![(1040, 1, 1200)],
            }
        );
        // 1 + 12 + 10 = 23 bytes; 22 bytes must fail bounds check.
        assert!(decode_party_spelled(&pp[..22]).is_err());

        // Verify unpadded ClanWarDeclare (0x4d) frame length matches server exact-length decoder contract.
        let raw = encode_clan_war_declare_raw("HeadlessClan2");
        assert_eq!(raw.len(), 1 + ("HeadlessClan2".len() + 1) * 2);
        assert_eq!(raw[0], 0x4d);
        assert_eq!(
            l2_c4_protocol::game_requests::decode_clan_war_name(&raw).unwrap(),
            Some("HeadlessClan2".to_string())
        );
    }

    #[test]
    fn decode_warehouse_and_private_store_packets_roundtrip_and_reject_truncation() {
        let wh_dep = l2_c4_protocol::economy_responses::encode_ware_house_deposit_list(
            1,
            5000,
            &[4.0, 101.0, 1835.0, 10.0, 0.0, 0.0, 0.0],
        );
        let decoded_dep = decode_warehouse_list(&wh_dep, 0x41).expect("valid 0x41");
        assert_eq!(decoded_dep.wh_type, 1);
        assert_eq!(decoded_dep.adena, 5000);
        assert_eq!(
            decoded_dep.items,
            vec![WarehouseListItem {
                object_id: 101,
                item_id: 1835,
                amount: 10,
                enchant: 0,
            }]
        );
        assert!(decode_warehouse_list(&wh_dep[..20], 0x41).is_err());

        let wh_wd = l2_c4_protocol::economy_responses::encode_ware_house_withdrawal_list(
            2,
            1234,
            &[0.0, 202.0, 1.0, 1.0, 0.0, 128.0, 3.0],
        );
        let decoded_wd = decode_warehouse_list(&wh_wd, 0x42).expect("valid 0x42");
        assert_eq!(decoded_wd.wh_type, 2);
        assert_eq!(decoded_wd.adena, 1234);
        assert_eq!(decoded_wd.items[0].object_id, 202);
        assert_eq!(decoded_wd.items[0].item_id, 1);
        assert_eq!(decoded_wd.items[0].enchant, 3);
        assert!(decode_warehouse_list(&wh_wd, 0x41).is_err());

        let pkg_to = l2_c4_protocol::economy_responses::encode_package_to_list(&[(7, "AltOne")]);
        let decoded_to = decode_package_to_list(&pkg_to).expect("valid 0xc2");
        assert_eq!(decoded_to.recipients, vec![(7, "AltOne".to_string())]);
        assert!(decode_package_to_list(&pkg_to[..4]).is_err());

        let pkg_send = l2_c4_protocol::economy_responses::encode_package_sendable_list(
            7,
            2500,
            &[4.0, 501.0, 1060.0, 5.0, 5.0, 0.0, 0.0],
        );
        let decoded_send = decode_package_sendable_list(&pkg_send).expect("valid 0xc3");
        assert_eq!(decoded_send.target_char_id, 7);
        assert_eq!(decoded_send.adena, 2500);
        assert_eq!(
            decoded_send.items,
            vec![WarehouseListItem {
                object_id: 501,
                item_id: 1060,
                amount: 5,
                enchant: 0,
            }]
        );
        assert!(decode_package_sendable_list(&pkg_send[..10]).is_err());

        let ps_sell = l2_c4_protocol::economy_responses::encode_private_store_list_sell(
            777,
            true,
            9000.0,
            &[0.0, 303.0, 1.0, 1.0, 2.0, 128.0, 500.0, 50.0],
        );
        let ds = decode_private_store_list_sell(&ps_sell).expect("valid 0x9b");
        assert_eq!(ds.seller_id, 777);
        assert!(ds.package_sale);
        assert_eq!(ds.adena, 9000);
        assert_eq!(ds.items, vec![(303, 1, 1, 500)]);
        assert!(decode_private_store_list_sell(&ps_sell[..20]).is_err());

        let ps_buy = l2_c4_protocol::economy_responses::encode_private_store_list_buy(
            888.0,
            4000.0,
            &[404.0, 1835.0, 0.0, 5.0, 10.0, 0.0, 0.0, 150.0],
        );
        let db = decode_private_store_list_buy(&ps_buy).expect("valid 0xb8");
        assert_eq!(db.buyer_id, 888);
        assert_eq!(db.adena, 4000);
        assert_eq!(db.items, vec![(404, 1835, 5, 150)]);
        assert!(decode_private_store_list_buy(&ps_buy[..20]).is_err());

        let ride_on = l2_c4_protocol::game_responses::encode_ride(42, true, 12_526);
        assert_eq!(
            decode_ride(&ride_on).expect("valid Ride mount 0x86"),
            RidePacket {
                actor_id: 42,
                mounted: 1,
                ride_type: 1,
                npc_id: 1_012_526,
            }
        );
        let ride_off = l2_c4_protocol::game_responses::encode_ride(42, false, 0);
        assert_eq!(
            decode_ride(&ride_off).expect("valid Ride dismount 0x86"),
            RidePacket {
                actor_id: 42,
                mounted: 0,
                ride_type: 0,
                npc_id: 1_000_000,
            }
        );
        assert!(decode_ride(&ride_on[..10]).is_err());

        let msl = l2_c4_protocol::game_responses::encode_magic_skill_launched(77, 4733, 2, &[99]);
        assert_eq!(
            decode_magic_skill_launched(&msl).expect("valid MagicSkillLaunched 0x76"),
            MagicSkillLaunchedPacket {
                actor_id: 77,
                skill_id: 4733,
                skill_level: 2,
                target_ids: vec![99],
            }
        );
        assert!(decode_magic_skill_launched(&msl[..12]).is_err());
        let mut neg_cnt = msl.clone();
        neg_cnt[13..17].copy_from_slice(&(-1i32).to_le_bytes());
        assert!(decode_magic_skill_launched(&neg_cnt).is_err());
        let mut huge_cnt = msl;
        huge_cnt[13..17].copy_from_slice(&999i32.to_le_bytes());
        assert!(decode_magic_skill_launched(&huge_cnt).is_err());
    }

    #[test]
    fn connect_wire_tcp_resolves_all_localhost_addrs_and_reports_failure() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ipv4 loopback");
        let port = listener.local_addr().expect("local_addr").port();
        let stream = connect_wire_tcp(
            "localhost",
            port,
            false,
            "TestServer",
            Duration::from_secs(2),
        )
        .expect("localhost must fall back to ipv4 loopback listener");
        drop(stream);
        drop(listener);
        let err = connect_wire_tcp(
            "127.0.0.1",
            port,
            false,
            "TestServer",
            Duration::from_millis(500),
        )
        .unwrap_err();
        assert!(err.contains("Failed connecting to TestServer"));
    }

    #[test]
    fn manor_and_skill_enchant_decoders_match_c4_656_wire_layouts() {
        let seed_pkt = l2_c4_protocol::manor_packets::encode_ex_show_seed_setting(
            3,
            &[l2_c4_protocol::manor_packets::SeedSettingEntry {
                seed_id: 5016,
                level: 10,
                reward1_id: 1864,
                reward2_id: 1878,
                sales_limit: 8100,
                base_price: 5,
                min_price: 3,
                max_price: 50,
                today_sales: 100,
                today_price: 10,
                next_sales: 200,
                next_price: 12,
            }],
        );
        let decoded_seed = decode_ex_show_seed_setting(&seed_pkt).expect("valid seed setting");
        assert_eq!(decoded_seed.manor_id, 3);
        assert_eq!(decoded_seed.entries.len(), 1);
        assert_eq!(decoded_seed.entries[0].reward2_id, 1878);
        let mut bad_seed = seed_pkt;
        bad_seed[24] = 2; // slot 2 reward count != 1 must be rejected
        assert!(decode_ex_show_seed_setting(&bad_seed).is_err());

        let crop_pkt = l2_c4_protocol::manor_packets::encode_ex_show_crop_setting(
            3,
            &[l2_c4_protocol::manor_packets::CropSettingEntry {
                crop_id: 5073,
                level: 10,
                reward1_id: 1864,
                reward2_id: 1878,
                buy_limit: 9000,
                base_price: 50,
                min_price: 30,
                max_price: 500,
                today_buy: 50,
                today_price: 60,
                today_reward_type: 1,
                next_buy: 80,
                next_price: 70,
                next_reward_type: 2,
            }],
        );
        let decoded_crop = decode_ex_show_crop_setting(&crop_pkt).expect("valid crop setting");
        assert_eq!(decoded_crop.entries[0].reward2_id, 1878);
        let mut bad_crop = crop_pkt;
        bad_crop[24] = 2;
        assert!(decode_ex_show_crop_setting(&bad_crop).is_err());

        let list_pkt = l2_c4_protocol::game_responses::encode_ex_enchant_skill_list(&[
            l2_c4_protocol::game_responses::EnchantSkillListEntry {
                skill_id: 1230,
                skill_level: 101,
                sp_cost: 550_000,
                exp_cost: 5_500_000,
            },
        ]);
        assert_eq!(
            decode_ex_enchant_skill_list(&list_pkt).expect("valid enchant list"),
            vec![(1230, 101, 550_000, 5_500_000)]
        );
        assert!(decode_ex_enchant_skill_list(&list_pkt[..10]).is_err());

        let info_pkt = l2_c4_protocol::game_responses::encode_ex_enchant_skill_info(
            1230,
            101,
            550_000,
            5_500_000,
            92,
            &[l2_c4_protocol::game_responses::EnchantSkillRequirement {
                req_type: 4,
                item_id: 6622,
                count: 1,
                unk: 0,
            }],
        );
        let info = decode_ex_enchant_skill_info(&info_pkt).expect("valid enchant info");
        assert_eq!(info.exp_cost, 5_500_000);
        assert_eq!(info.rate_pct, 92);
        assert_eq!(info.reqs, vec![(4, 6622, 1, 0)]);
    }

    #[test]
    fn decode_siege_npc_info_round_trips_and_rejects_invalid_frames() {
        use l2_c4_protocol::s2c_core_responses::{encode_siege_npc_info, SiegeNpcInfo};

        let artifact = encode_siege_npc_info(&SiegeNpcInfo {
            object_id: 268_435_500,
            npc_id: 1_007_250,
            name: "",
            is_attackable: 0,
            x: -18_113,
            y: 107_972,
            z: -2_480,
            heading: 32_768,
            move_speed_mult: 1.0,
            attack_speed_mult: 1.0,
            collision_radius: 15.0,
            collision_height: 35.0,
            max_hp: 0,
            cur_hp: 0,
            unit_kind: 3,
            show_name: 0,
        });
        let dec_art = decode_siege_npc_info(&artifact).expect("valid Holy Artifact 0x8c");
        assert_eq!(dec_art.object_id, 268_435_500);
        assert_eq!(dec_art.npc_id, 1_007_250);
        assert_eq!(dec_art.template_id(), 7_250);
        assert_eq!(dec_art.name, "");
        assert!(!dec_art.is_attackable);
        assert_eq!((dec_art.x, dec_art.y, dec_art.z), (-18_113, 107_972, -2_480));
        assert_eq!(dec_art.heading, 32_768);
        assert_eq!(dec_art.move_speed_mult, 1.0);
        assert_eq!(dec_art.attack_speed_mult, 1.0);
        assert_eq!(dec_art.collision_radius, 15.0);
        assert_eq!(dec_art.collision_height, 35.0);
        assert_eq!((dec_art.max_hp, dec_art.cur_hp), (0, 0));
        assert_eq!(dec_art.unit_kind, 3);
        assert_eq!(dec_art.show_name, 0);

        let hq = encode_siege_npc_info(&SiegeNpcInfo {
            object_id: 268_435_501,
            npc_id: 1_012_024,
            name: "SiegeClan",
            is_attackable: 1,
            x: -21_500,
            y: 115_500,
            z: -2_800,
            heading: 0,
            move_speed_mult: 1.0,
            attack_speed_mult: 1.0,
            collision_radius: 10.0,
            collision_height: 80.0,
            max_hp: 50_000,
            cur_hp: 42_500,
            unit_kind: 1,
            show_name: 0,
        });
        let dec_hq = decode_siege_npc_info(&hq).expect("valid HQ 0x8c");
        assert_eq!(dec_hq.template_id(), 12_024);
        assert_eq!(dec_hq.name, "SiegeClan");
        assert!(dec_hq.is_attackable);
        assert_eq!((dec_hq.max_hp, dec_hq.cur_hp), (50_000, 42_500));
        assert_eq!(dec_hq.unit_kind, 1);

        // Empty frame and wrong opcode rejected.
        assert_eq!(decode_siege_npc_info(&[]), Err(DecodeError::EmptyFrame));
        let mut wrong_op = artifact.clone();
        wrong_op[0] = 0x16;
        assert_eq!(
            decode_siege_npc_info(&wrong_op),
            Err(DecodeError::UnexpectedOpcode {
                expected: 0x8c,
                actual: Some(0x16),
            })
        );

        // Truncated frames (mid-payload and missing 1 trailing padding byte) rejected.
        assert!(decode_siege_npc_info(&artifact[..12]).is_err());
        assert!(matches!(
            decode_siege_npc_info(&artifact[..artifact.len() - 1]),
            Err(DecodeError::InvalidLength { .. })
        ));

        // Extra trailing byte rejected.
        let mut extra = artifact.clone();
        extra.push(0);
        assert!(matches!(
            decode_siege_npc_info(&extra),
            Err(DecodeError::InvalidLength { .. })
        ));

        // Non-zero checksum padding byte rejected.
        let mut bad_pad = artifact.clone();
        let last = bad_pad.len() - 1;
        bad_pad[last] = 1;
        assert_eq!(decode_siege_npc_info(&bad_pad), Err(DecodeError::InvalidPadding));

        // is_attackable must be strictly 0 or 1.
        // Layout before is_attackable for empty name "": opcode(1) + object_id(4) + npc_id(4) + ""\0(2) = 11.
        for bad_val in [2i32, -1i32] {
            let mut bad_atk = artifact.clone();
            bad_atk[11..15].copy_from_slice(&bad_val.to_le_bytes());
            assert_eq!(
                decode_siege_npc_info(&bad_atk),
                Err(DecodeError::InvalidField {
                    field: "siege_npc_info.is_attackable",
                    value: i64::from(bad_val),
                })
            );
        }
    }
}
