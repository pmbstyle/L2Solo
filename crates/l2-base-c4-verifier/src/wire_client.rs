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

/// Performs the full L2 C4 LoginServer handshake (`InitLS -> AuthGG -> AuthLogin -> ServerList -> GameLogin`).
pub fn authenticate_login_server(
    host: &str,
    auth_port: u16,
    username: &str,
    password: &str,
    blowfish_key: &str,
    timeout: Duration,
) -> Result<LoginTicket, String> {
    let addr: SocketAddr = format!("{host}:{auth_port}")
        .parse()
        .map_err(|e| format!("Invalid auth address {host}:{auth_port}: {e}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("Failed connecting to AuthServer {addr}: {e}"))?;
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
            let code = PacketReader::new(&login_resp).read_d().unwrap_or(-1);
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
            let code = PacketReader::new(&gl_resp).read_d().unwrap_or(-1);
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

    /// Connects to a GameServer and performs `ProtocolVersion (0x00)` + `CipherInit (0x00)`.
    pub fn connect_game_server(
        host: &str,
        game_port: u16,
        timeout: Duration,
    ) -> Result<Self, String> {
        let addr: SocketAddr = format!("{host}:{game_port}")
            .parse()
            .map_err(|e| format!("Invalid game address {host}:{game_port}: {e}"))?;
        let mut stream = TcpStream::connect_timeout(&addr, timeout)
            .map_err(|e| format!("Failed connecting to GameServer {addr}: {e}"))?;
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
        })
    }

    /// Sends GameServer `AuthLogin (0x08)` (note C4 wire order: username, key2, key1).
    pub fn game_auth_login(&mut self, username: &str, key1: i32, key2: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0x08);
        w.write_s(username).write_d(key2).write_d(key1);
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

    /// Sends `CharSelected (0x0d)`, awaits `0x15`, then sends `EnterWorld (0x03)` and awaits `UserInfo (0x04)`.
    pub fn enter_world(&mut self, slot: i32, timeout: Duration) -> Result<UserInfoPacket, String> {
        let since = self.next_seq();
        let mut sel = PacketWriter::new(0x0d);
        sel.write_d(slot);
        self.send_packet(sel)?;
        let _ = self.wait_packet(since, timeout, |p| p.opcode == Some(0x15))?;

        let ew_since = self.next_seq();
        self.send_packet(PacketWriter::new(0x03))?;
        let ui_pkt = self.wait_packet(ew_since, timeout, |p| p.opcode == Some(0x04))?;
        decode_user_info(&ui_pkt.body).map_err(|e| format!("Decode UserInfo failed: {e}"))
    }

    /// Sends `Logout (0x09)` and closes the TCP connection gracefully.
    pub fn logout_and_close(mut self, timeout: Duration) -> Result<(), String> {
        let since = self.next_seq();
        self.send_packet(PacketWriter::new(0x09))?;
        let _ = self.wait_packet(since, timeout, |p| p.opcode == Some(0x7e));
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        Ok(())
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
    pub actor_id: i32,
    pub name: String,
    pub race: i32,
    pub sex: i32,
    pub class_id: i32,
    pub level: i32,
    pub exp: i32,
    pub max_hp: i32,
    pub hp: i32,
    pub max_mp: i32,
    pub mp: i32,
    pub sp: i32,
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
    pub title: String,
    pub clan_id: i32,
    pub max_cp: i32,
    pub cp: i32,
}

pub fn decode_user_info(buf: &[u8]) -> Result<UserInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x04)?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let _boat = r.read_d()?;
    let actor_id = r.read_d()?;
    let name = r.read_s()?;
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
    let _load = r.read_d()?;
    let _max_load = r.read_d()?;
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
    for _ in 0..4 {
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
    let _mount_type = r.read_c()?;
    let _store_type = r.read_c()?;
    let _is_crafter = r.read_c()?;
    let _pk = r.read_d()?;
    let _pvp = r.read_d()?;
    let cubics_len = checked_count(i32::from(r.read_h()?), "user_info.cubics", r.remaining(), 2)?;
    for _ in 0..cubics_len {
        let _ = r.read_h()?;
    }
    let _ = r.read_c()?;
    let _abnormal_mask = r.read_d()?;
    let _ = r.read_c()?;
    let _privileges = r.read_d()?;
    for _ in 0..7 {
        let _ = r.read_d()?;
    }
    let _rec_remain = r.read_h()?;
    let _eval_score = r.read_h()?;
    let _mount_npc = r.read_d()?;
    let _inv_limit = r.read_h()?;
    let _class_id2 = r.read_d()?;
    let _ = r.read_d()?;
    let max_cp = r.read_d()?;
    let cp = r.read_d()?;
    Ok(UserInfoPacket {
        x,
        y,
        z,
        actor_id,
        name,
        race,
        sex,
        class_id,
        level,
        exp,
        max_hp,
        hp,
        max_mp,
        mp,
        sp,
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
        title,
        clan_id,
        max_cp,
        cp,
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemMessagePacket {
    pub message_id: i32,
    pub params: Vec<SysMsgParam>,
}

pub fn decode_system_message(buf: &[u8]) -> Result<SystemMessagePacket, DecodeError> {
    let mut r = begin_decode(buf, 0x64)?;
    let message_id = r.read_d()?;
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
    pub actor_id: i32,
    pub name: String,
    pub race: i32,
    pub sex: i32,
    pub class_id: i32,
    pub title: String,
    pub clan_id: i32,
}

pub fn decode_char_info(buf: &[u8]) -> Result<CharInfoPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x03)?;
    let x = r.read_d()?;
    let y = r.read_d()?;
    let z = r.read_d()?;
    let _boat = r.read_d()?;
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
    Ok(CharInfoPacket {
        x,
        y,
        z,
        actor_id,
        name,
        race,
        sex,
        class_id,
        title,
        clan_id,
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
    let revision = r.read_d()?;
    let _ = r.read_c()?;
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
