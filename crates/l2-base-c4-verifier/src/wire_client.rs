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
        w.write_d(object_id);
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
            .write_d(from_z);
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

    /// Sends `RecipeBookOpen (0xac)` (`0` = dwarven, `1` = common).
    pub fn recipe_book_open(&mut self, book_type: i32) -> Result<(), String> {
        let mut w = PacketWriter::new(0xac);
        w.write_d(book_type);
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
    pub cubics: Vec<i16>,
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
    let mut cubics = Vec::with_capacity(cubics_len);
    for _ in 0..cubics_len {
        cubics.push(r.read_h()?);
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
        cubics,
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
pub struct TeleportToLocationPacket {
    pub target_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

pub fn decode_teleport_to_location(buf: &[u8]) -> Result<TeleportToLocationPacket, DecodeError> {
    let mut r = begin_decode(buf, 0x28)?;
    Ok(TeleportToLocationPacket {
        target_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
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

/// Checks if a packet is `ExStorageMaxCount` (`0xfe 0x2e`).
pub fn is_ex_storage_max_count(pkt: &LoggedPacket) -> bool {
    pkt.body.len() >= 3 && pkt.body[0] == 0xfe && u16::from_le_bytes([pkt.body[1], pkt.body[2]]) == 0x2e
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
        Some(0x4a) => "Speak".to_string(),
        Some(0x4e) => "PartySmallWindowAll".to_string(),
        Some(0x4f) => "PartySmallWindowAdd".to_string(),
        Some(0x50) => "PartySmallWindowDeleteAll".to_string(),
        Some(0x51) => "PartySmallWindowDelete".to_string(),
        Some(0x52) => "PartySmallWindowUpdate".to_string(),
        Some(0x58) => "SkillsList".to_string(),
        Some(0x5e) => "TradeRequest".to_string(),
        Some(0x64) => "SystemMessage".to_string(),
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
}
