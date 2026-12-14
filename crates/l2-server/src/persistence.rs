#![forbid(unsafe_code)]

//! Crash-safe, SIGKILL-recoverable persistence store (`WorldStore`) for `l2-server`
//! backed by `l2-persist-core`.
//!
//! Layout inside `persist_dir`:
//! - `catalog.snap`: atomic CRC32-verified snapshot of accounts, characters, items,
//!   monotonic ID counters, world token, and the projected `hot_wal` sequence watermark.
//! - `catalog.wal`: append-only (`sync_data`) binary WAL for low-frequency structural
//!   mutations (`UpsertAccount`, `CreateCharacter`, `DeleteCharacter`, `UpdateItemAmount`)
//!   with torn-tail truncation on recovery.
//! - `hot_wal/`: high-frequency coalesced binary WAL managed by
//!   `l2_persist_core::HotCharacterJournal` for location, vitals, experience, and
//!   stackable item-amount updates.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use l2_persist_core::{
    crc32_hash, recover_hot_wal_dir, FieldFloat, FieldInt, HotCharacterJournal,
};

const CATALOG_SNAP_MAGIC: [u8; 4] = *b"L2CS";
const CATALOG_SNAP_VERSION: u16 = 1;
const CATALOG_WAL_MAGIC: [u8; 4] = *b"L2CW";
const DEFAULT_WORLD_TOKEN: &str = "l2-server-world-v1";

const INITIAL_CHAR_ID: i64 = 2_000_000;
const INITIAL_ITEM_ID: i64 = 4_000_000;
const MAX_CHARACTERS_PER_ACCOUNT: usize = 7;

const MAX_CATALOG_WAL_PAYLOAD: usize = 16 * 1024 * 1024;
const MAX_SNAPSHOT_ACCOUNTS: usize = 1_000_000;
const MAX_SNAPSHOT_CHARACTERS: usize = 1_000_000;
const MAX_ITEMS_PER_CHAR: usize = 16_384;

const WAL_OP_UPSERT_ACCOUNT: u8 = 1;
const WAL_OP_CREATE_CHARACTER: u8 = 2;
const WAL_OP_DELETE_CHARACTER: u8 = 3;
const WAL_OP_UPDATE_ITEM_AMOUNT: u8 = 4;

const CATALOG_SNAP_FILE: &str = "catalog.snap";
const CATALOG_SNAP_TMP_PREFIX: &str = "catalog.snap.tmp.";
const CATALOG_WAL_FILE: &str = "catalog.wal";
const HOT_WAL_DIR: &str = "hot_wal";
const RENAME_RETRY_MAX_ATTEMPTS: usize = 5;
const RENAME_RETRY_DELAY_MS: u64 = 5;

#[cfg(unix)]
fn sync_parent_dir(dir: &Path) -> io::Result<()> {
    let target = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let d = File::open(target)?;
    d.sync_all()
}

#[cfg(not(unix))]
fn sync_parent_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Computes a pure-Rust RFC 6234 SHA-256 digest encoded as 64 lowercase hex characters.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
        0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
        0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
        0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
        0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
        0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
        0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
        0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
        0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9 + 63) & !63);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() + 8) % 64 != 0 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (slot, chunk) in w[..16].iter_mut().zip(block.as_chunks::<4>().0) {
            *slot = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(64);
    for word in state {
        for byte in word.to_be_bytes() {
            hex.push(char::from(HEX[(byte >> 4) as usize]));
            hex.push(char::from(HEX[(byte & 0x0f) as usize]));
        }
    }
    hex
}

fn hash_account_password(lower_username: &str, password: &str) -> String {
    let mut input = Vec::with_capacity(lower_username.len() + 1 + password.len());
    input.extend_from_slice(lower_username.as_bytes());
    input.push(b':');
    input.extend_from_slice(password.as_bytes());
    sha256_hex(&input)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRecord {
    pub username: String,
    pub password_hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRecord {
    pub id: i64,
    pub self_id: u32,
    pub name: String,
    pub amount: i64,
    pub enchant: i16,
    pub equipped: bool,
    pub slot: i32,
    pub class1: i16,
    pub class2: i16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CharacterRecord {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub title: String,
    pub class_id: i32,
    pub race: i32,
    pub sex: i32,
    pub face: i32,
    pub hair: i32,
    pub hair_color: i32,
    pub level: i32,
    pub exp: i64,
    pub sp: i64,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub cp: f64,
    pub max_cp: f64,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub head: i32,
    pub pvp: i32,
    pub pk: i32,
    pub karma: i32,
    pub items: Vec<ItemRecord>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewCharacterSpec {
    pub username: String,
    pub name: String,
    pub class_id: i32,
    pub race: i32,
    pub sex: i32,
    pub face: i32,
    pub hair: i32,
    pub hair_color: i32,
    pub level: i32,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub cp: f64,
    pub max_cp: f64,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub starter_items: Vec<NewItemSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewItemSpec {
    pub self_id: u32,
    pub name: String,
    pub amount: i64,
    pub equipped: bool,
    pub slot: i32,
    pub class1: i16,
    pub class2: i16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountAuthOutcome {
    Authenticated(String),
    WrongPassword,
    NotFound,
}

#[derive(Debug)]
pub enum CreateCharError {
    TooManyCharacters,
    NameAlreadyExists,
    InvalidName,
    Io(io::Error),
}

impl PartialEq for CreateCharError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::TooManyCharacters, Self::TooManyCharacters)
            | (Self::NameAlreadyExists, Self::NameAlreadyExists)
            | (Self::InvalidName, Self::InvalidName) => true,
            (Self::Io(a), Self::Io(b)) => a.kind() == b.kind(),
            _ => false,
        }
    }
}

impl fmt::Display for CreateCharError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyCharacters => write!(f, "account already has maximum characters"),
            Self::NameAlreadyExists => write!(f, "character name already exists"),
            Self::InvalidName => write!(f, "invalid character name"),
            Self::Io(err) => write!(f, "persistence I/O error: {err}"),
        }
    }
}

impl std::error::Error for CreateCharError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for CreateCharError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreRecoveryStats {
    pub snapshot_loaded: bool,
    pub catalog_wal_ops: usize,
    pub catalog_wal_torn_tail: bool,
    pub hot_wal_frames: usize,
    pub hot_wal_applied_ops: usize,
    pub hot_wal_torn_tails: usize,
    pub accounts: usize,
    pub characters: usize,
}

#[derive(Clone, Debug, PartialEq)]
enum CatalogWalOp {
    UpsertAccount(AccountRecord),
    CreateCharacter(CharacterRecord),
    DeleteCharacter {
        character_id: i64,
    },
    UpdateItemAmount {
        character_id: i64,
        item_id: i64,
        amount: i64,
    },
}

struct SnapshotData {
    snapshot_hot_wal_seq: u64,
    snapshot_catalog_wal_seq: u64,
    world_token: String,
    next_char_id: i64,
    next_item_id: i64,
    accounts: Vec<AccountRecord>,
    characters: Vec<CharacterRecord>,
}

struct BinReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> BinReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn read_exact<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let end = self
            .pos
            .checked_add(N)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "cursor overflow"))?;
        if end > self.buf.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected eof in binary record",
            ));
        }
        let mut out = [0u8; N];
        out.copy_from_slice(&self.buf[self.pos..end]);
        self.pos = end;
        Ok(out)
    }

    fn read_u8(&mut self) -> io::Result<u8> {
        Ok(self.read_exact::<1>()?[0])
    }

    fn read_u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(self.read_exact::<2>()?))
    }

    fn read_u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.read_exact::<4>()?))
    }

    fn read_u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.read_exact::<8>()?))
    }

    fn read_i16(&mut self) -> io::Result<i16> {
        Ok(i16::from_le_bytes(self.read_exact::<2>()?))
    }

    fn read_i32(&mut self) -> io::Result<i32> {
        Ok(i32::from_le_bytes(self.read_exact::<4>()?))
    }

    fn read_i64(&mut self) -> io::Result<i64> {
        Ok(i64::from_le_bytes(self.read_exact::<8>()?))
    }

    fn read_f64(&mut self) -> io::Result<f64> {
        let val = f64::from_le_bytes(self.read_exact::<8>()?);
        if !val.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "non-finite float in binary record",
            ));
        }
        Ok(val)
    }

    fn read_str(&mut self) -> io::Result<String> {
        let len = usize::from(self.read_u16()?);
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "string len overflow"))?;
        if end > self.buf.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected eof reading string",
            ));
        }
        let s = std::str::from_utf8(&self.buf[self.pos..end])
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid utf8 string"))?
            .to_owned();
        self.pos = end;
        Ok(s)
    }

    fn is_eof(&self) -> bool {
        self.pos == self.buf.len()
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) -> io::Result<()> {
    let bytes = s.as_bytes();
    let len = u16::try_from(bytes.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "string exceeds u16 length limit",
        )
    })?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

fn write_account(out: &mut Vec<u8>, acc: &AccountRecord) -> io::Result<()> {
    write_str(out, &acc.username)?;
    write_str(out, &acc.password_hash)?;
    Ok(())
}

fn read_account(r: &mut BinReader<'_>) -> io::Result<AccountRecord> {
    let username = r.read_str()?;
    let password_hash = r.read_str()?;
    Ok(AccountRecord {
        username,
        password_hash,
    })
}

fn write_item(out: &mut Vec<u8>, item: &ItemRecord) -> io::Result<()> {
    out.extend_from_slice(&item.id.to_le_bytes());
    out.extend_from_slice(&item.self_id.to_le_bytes());
    write_str(out, &item.name)?;
    out.extend_from_slice(&item.amount.to_le_bytes());
    out.extend_from_slice(&item.enchant.to_le_bytes());
    out.push(u8::from(item.equipped));
    out.extend_from_slice(&item.slot.to_le_bytes());
    out.extend_from_slice(&item.class1.to_le_bytes());
    out.extend_from_slice(&item.class2.to_le_bytes());
    Ok(())
}

fn read_item(r: &mut BinReader<'_>) -> io::Result<ItemRecord> {
    let id = r.read_i64()?;
    let self_id = r.read_u32()?;
    let name = r.read_str()?;
    let amount = r.read_i64()?;
    let enchant = r.read_i16()?;
    let equipped_byte = r.read_u8()?;
    let equipped = match equipped_byte {
        0 => false,
        1 => true,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid bool byte in item record",
            ))
        }
    };
    let slot = r.read_i32()?;
    let class1 = r.read_i16()?;
    let class2 = r.read_i16()?;
    Ok(ItemRecord {
        id,
        self_id,
        name,
        amount,
        enchant,
        equipped,
        slot,
        class1,
        class2,
    })
}

fn write_finite_f64(out: &mut Vec<u8>, v: f64) -> io::Result<()> {
    if !v.is_finite() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "non-finite float in character record",
        ));
    }
    out.extend_from_slice(&v.to_le_bytes());
    Ok(())
}

fn write_character(out: &mut Vec<u8>, ch: &CharacterRecord) -> io::Result<()> {
    out.extend_from_slice(&ch.id.to_le_bytes());
    write_str(out, &ch.username)?;
    write_str(out, &ch.name)?;
    write_str(out, &ch.title)?;
    out.extend_from_slice(&ch.class_id.to_le_bytes());
    out.extend_from_slice(&ch.race.to_le_bytes());
    out.extend_from_slice(&ch.sex.to_le_bytes());
    out.extend_from_slice(&ch.face.to_le_bytes());
    out.extend_from_slice(&ch.hair.to_le_bytes());
    out.extend_from_slice(&ch.hair_color.to_le_bytes());
    out.extend_from_slice(&ch.level.to_le_bytes());
    out.extend_from_slice(&ch.exp.to_le_bytes());
    out.extend_from_slice(&ch.sp.to_le_bytes());
    write_finite_f64(out, ch.hp)?;
    write_finite_f64(out, ch.max_hp)?;
    write_finite_f64(out, ch.mp)?;
    write_finite_f64(out, ch.max_mp)?;
    write_finite_f64(out, ch.cp)?;
    write_finite_f64(out, ch.max_cp)?;
    out.extend_from_slice(&ch.loc_x.to_le_bytes());
    out.extend_from_slice(&ch.loc_y.to_le_bytes());
    out.extend_from_slice(&ch.loc_z.to_le_bytes());
    out.extend_from_slice(&ch.head.to_le_bytes());
    out.extend_from_slice(&ch.pvp.to_le_bytes());
    out.extend_from_slice(&ch.pk.to_le_bytes());
    out.extend_from_slice(&ch.karma.to_le_bytes());
    if ch.items.len() > MAX_ITEMS_PER_CHAR {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "character item count exceeds limit",
        ));
    }
    let item_count = u32::try_from(ch.items.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "item count overflow"))?;
    out.extend_from_slice(&item_count.to_le_bytes());
    for item in &ch.items {
        write_item(out, item)?;
    }
    Ok(())
}

fn read_character(r: &mut BinReader<'_>) -> io::Result<CharacterRecord> {
    let id = r.read_i64()?;
    let username = r.read_str()?;
    let name = r.read_str()?;
    let title = r.read_str()?;
    let class_id = r.read_i32()?;
    let race = r.read_i32()?;
    let sex = r.read_i32()?;
    let face = r.read_i32()?;
    let hair = r.read_i32()?;
    let hair_color = r.read_i32()?;
    let level = r.read_i32()?;
    let exp = r.read_i64()?;
    let sp = r.read_i64()?;
    let hp = r.read_f64()?;
    let max_hp = r.read_f64()?;
    let mp = r.read_f64()?;
    let max_mp = r.read_f64()?;
    let cp = r.read_f64()?;
    let max_cp = r.read_f64()?;
    let loc_x = r.read_i32()?;
    let loc_y = r.read_i32()?;
    let loc_z = r.read_i32()?;
    let head = r.read_i32()?;
    let pvp = r.read_i32()?;
    let pk = r.read_i32()?;
    let karma = r.read_i32()?;
    let item_count = r.read_u32()? as usize;
    if item_count > MAX_ITEMS_PER_CHAR {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "character item count exceeds limit",
        ));
    }
    let mut items = Vec::with_capacity(item_count.min(256));
    for _ in 0..item_count {
        items.push(read_item(r)?);
    }
    Ok(CharacterRecord {
        id,
        username,
        name,
        title,
        class_id,
        race,
        sex,
        face,
        hair,
        hair_color,
        level,
        exp,
        sp,
        hp,
        max_hp,
        mp,
        max_mp,
        cp,
        max_cp,
        loc_x,
        loc_y,
        loc_z,
        head,
        pvp,
        pk,
        karma,
        items,
    })
}

fn encode_snapshot(snap: &SnapshotData) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(256 + snap.accounts.len() * 80 + snap.characters.len() * 256);
    out.extend_from_slice(&CATALOG_SNAP_MAGIC);
    out.extend_from_slice(&CATALOG_SNAP_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&snap.snapshot_hot_wal_seq.to_le_bytes());
    out.extend_from_slice(&snap.snapshot_catalog_wal_seq.to_le_bytes());
    write_str(&mut out, &snap.world_token)?;
    out.extend_from_slice(&snap.next_char_id.to_le_bytes());
    out.extend_from_slice(&snap.next_item_id.to_le_bytes());

    let acc_count = u32::try_from(snap.accounts.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "account count overflow"))?;
    out.extend_from_slice(&acc_count.to_le_bytes());
    for acc in &snap.accounts {
        write_account(&mut out, acc)?;
    }

    let char_count = u32::try_from(snap.characters.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "character count overflow"))?;
    out.extend_from_slice(&char_count.to_le_bytes());
    for ch in &snap.characters {
        write_character(&mut out, ch)?;
    }

    let crc = crc32_hash(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    Ok(out)
}

fn decode_snapshot(data: &[u8]) -> io::Result<SnapshotData> {
    if data.len() < 12 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "catalog snapshot too small",
        ));
    }
    let payload_end = data.len() - 4;
    let expected_crc = u32::from_le_bytes([
        data[payload_end],
        data[payload_end + 1],
        data[payload_end + 2],
        data[payload_end + 3],
    ]);
    if crc32_hash(&data[..payload_end]) != expected_crc {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "catalog snapshot crc mismatch",
        ));
    }

    let mut r = BinReader::new(&data[..payload_end]);
    if r.read_exact::<4>()? != CATALOG_SNAP_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "catalog snapshot bad magic",
        ));
    }
    let version = r.read_u16()?;
    let flags = r.read_u16()?;
    if version != CATALOG_SNAP_VERSION || flags != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported catalog snapshot version",
        ));
    }
    let snapshot_hot_wal_seq = r.read_u64()?;
    let snapshot_catalog_wal_seq = r.read_u64()?;
    let world_token = r.read_str()?;
    if world_token.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "empty world token in catalog snapshot",
        ));
    }
    let next_char_id = r.read_i64()?;
    let next_item_id = r.read_i64()?;

    let acc_count = r.read_u32()? as usize;
    if acc_count > MAX_SNAPSHOT_ACCOUNTS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "catalog snapshot account count exceeds limit",
        ));
    }
    let mut accounts = Vec::with_capacity(acc_count.min(1024));
    for _ in 0..acc_count {
        accounts.push(read_account(&mut r)?);
    }

    let char_count = r.read_u32()? as usize;
    if char_count > MAX_SNAPSHOT_CHARACTERS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "catalog snapshot character count exceeds limit",
        ));
    }
    let mut characters = Vec::with_capacity(char_count.min(1024));
    for _ in 0..char_count {
        characters.push(read_character(&mut r)?);
    }

    if !r.is_eof() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "trailing bytes in catalog snapshot",
        ));
    }

    Ok(SnapshotData {
        snapshot_hot_wal_seq,
        snapshot_catalog_wal_seq,
        world_token,
        next_char_id,
        next_item_id,
        accounts,
        characters,
    })
}

fn encode_catalog_wal_record(seq: u64, op: &CatalogWalOp) -> io::Result<Vec<u8>> {
    let mut payload = Vec::with_capacity(72);
    payload.extend_from_slice(&seq.to_le_bytes());
    match op {
        CatalogWalOp::UpsertAccount(acc) => {
            payload.push(WAL_OP_UPSERT_ACCOUNT);
            write_account(&mut payload, acc)?;
        }
        CatalogWalOp::CreateCharacter(ch) => {
            payload.push(WAL_OP_CREATE_CHARACTER);
            write_character(&mut payload, ch)?;
        }
        CatalogWalOp::DeleteCharacter { character_id } => {
            payload.push(WAL_OP_DELETE_CHARACTER);
            payload.extend_from_slice(&character_id.to_le_bytes());
        }
        CatalogWalOp::UpdateItemAmount {
            character_id,
            item_id,
            amount,
        } => {
            payload.push(WAL_OP_UPDATE_ITEM_AMOUNT);
            payload.extend_from_slice(&character_id.to_le_bytes());
            payload.extend_from_slice(&item_id.to_le_bytes());
            payload.extend_from_slice(&amount.to_le_bytes());
        }
    }

    if payload.len() > MAX_CATALOG_WAL_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "catalog wal record exceeds size limit",
        ));
    }
    let payload_len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "catalog wal length overflow"))?;

    let mut rec = Vec::with_capacity(8 + payload.len() + 4);
    rec.extend_from_slice(&CATALOG_WAL_MAGIC);
    rec.extend_from_slice(&payload_len.to_le_bytes());
    rec.extend_from_slice(&payload);
    let crc = crc32_hash(&rec);
    rec.extend_from_slice(&crc.to_le_bytes());
    Ok(rec)
}

fn decode_catalog_wal_op(payload: &[u8]) -> io::Result<(u64, CatalogWalOp)> {
    let mut r = BinReader::new(payload);
    let seq = r.read_u64()?;
    if seq == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "zero catalog wal seq",
        ));
    }
    let op = match r.read_u8()? {
        WAL_OP_UPSERT_ACCOUNT => CatalogWalOp::UpsertAccount(read_account(&mut r)?),
        WAL_OP_CREATE_CHARACTER => CatalogWalOp::CreateCharacter(read_character(&mut r)?),
        WAL_OP_DELETE_CHARACTER => CatalogWalOp::DeleteCharacter {
            character_id: r.read_i64()?,
        },
        WAL_OP_UPDATE_ITEM_AMOUNT => CatalogWalOp::UpdateItemAmount {
            character_id: r.read_i64()?,
            item_id: r.read_i64()?,
            amount: r.read_i64()?,
        },
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown catalog wal op tag",
            ))
        }
    };
    if !r.is_eof() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "trailing bytes in catalog wal op",
        ));
    }
    Ok((seq, op))
}

fn parse_catalog_wal_stream(data: &[u8]) -> (Vec<(u64, CatalogWalOp)>, usize, bool) {
    let mut ops = Vec::new();
    let mut pos = 0usize;
    let mut had_torn = false;

    while pos < data.len() {
        if data.len().saturating_sub(pos) < 12 {
            had_torn = true;
            break;
        }
        if data[pos..pos + 4] != CATALOG_WAL_MAGIC {
            had_torn = true;
            break;
        }
        let payload_len = u32::from_le_bytes([
            data[pos + 4],
            data[pos + 5],
            data[pos + 6],
            data[pos + 7],
        ]) as usize;
        if payload_len == 0 || payload_len > MAX_CATALOG_WAL_PAYLOAD {
            had_torn = true;
            break;
        }
        let Some(payload_end) = pos.checked_add(8).and_then(|v| v.checked_add(payload_len)) else {
            had_torn = true;
            break;
        };
        let Some(record_end) = payload_end.checked_add(4) else {
            had_torn = true;
            break;
        };
        if record_end > data.len() {
            had_torn = true;
            break;
        }
        let expected_crc = u32::from_le_bytes([
            data[payload_end],
            data[payload_end + 1],
            data[payload_end + 2],
            data[payload_end + 3],
        ]);
        if crc32_hash(&data[pos..payload_end]) != expected_crc {
            had_torn = true;
            break;
        }
        match decode_catalog_wal_op(&data[pos + 8..payload_end]) {
            Ok((seq, op)) => {
                ops.push((seq, op));
                pos = record_end;
            }
            Err(_) => {
                had_torn = true;
                break;
            }
        }
    }

    (ops, pos, had_torn)
}

fn rename_with_retry<F>(tmp_path: &Path, snap_path: &Path, mut rename_fn: F) -> io::Result<()>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let mut attempt = 0usize;
    loop {
        match rename_fn(tmp_path, snap_path) {
            Ok(()) => return Ok(()),
            Err(err)
                if err.kind() == io::ErrorKind::PermissionDenied
                    && attempt + 1 < RENAME_RETRY_MAX_ATTEMPTS =>
            {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(RENAME_RETRY_DELAY_MS));
            }
            Err(err) => {
                let _ = fs::remove_file(tmp_path);
                return Err(err);
            }
        }
    }
}

fn write_atomic_snapshot(persist_dir: &Path, snap: &SnapshotData) -> io::Result<()> {
    let encoded = encode_snapshot(snap)?;
    let tmp_path = persist_dir.join(format!("{CATALOG_SNAP_TMP_PREFIX}{}", std::process::id()));
    let snap_path = persist_dir.join(CATALOG_SNAP_FILE);
    let write_res = (|| {
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp_path)?;
        f.write_all(&encoded)?;
        f.sync_all()
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    rename_with_retry(&tmp_path, &snap_path, |src, dst| fs::rename(src, dst))?;
    sync_parent_dir(persist_dir)?;
    Ok(())
}

fn is_valid_character_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 16 && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub struct WorldStore {
    persist_dir: PathBuf,
    world_token: String,
    snapshot_hot_wal_seq: u64,
    snapshot_catalog_wal_seq: u64,
    next_catalog_wal_seq: u64,
    next_char_id: i64,
    next_item_id: i64,
    accounts: BTreeMap<String, AccountRecord>,
    characters: BTreeMap<i64, CharacterRecord>,
    char_name_index: HashMap<String, i64>,
    catalog_wal_file: Option<File>,
    journal: HotCharacterJournal,
}

impl WorldStore {
    pub fn open(persist_dir: &Path) -> io::Result<(Self, StoreRecoveryStats)> {
        fs::create_dir_all(persist_dir)?;
        let hot_wal_dir = persist_dir.join(HOT_WAL_DIR);
        fs::create_dir_all(&hot_wal_dir)?;

        let snap_path = persist_dir.join(CATALOG_SNAP_FILE);
        if let Ok(entries) = fs::read_dir(persist_dir) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    if name == "catalog.snap.tmp" || name.starts_with(CATALOG_SNAP_TMP_PREFIX) {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }

        let (snapshot_loaded, snap_data) = if snap_path.exists() {
            let raw = fs::read(&snap_path)?;
            (true, decode_snapshot(&raw)?)
        } else {
            (
                false,
                SnapshotData {
                    snapshot_hot_wal_seq: 0,
                    snapshot_catalog_wal_seq: 0,
                    world_token: DEFAULT_WORLD_TOKEN.to_owned(),
                    next_char_id: INITIAL_CHAR_ID,
                    next_item_id: INITIAL_ITEM_ID,
                    accounts: Vec::new(),
                    characters: Vec::new(),
                },
            )
        };

        let mut store = Self {
            persist_dir: persist_dir.to_path_buf(),
            world_token: snap_data.world_token,
            snapshot_hot_wal_seq: snap_data.snapshot_hot_wal_seq,
            snapshot_catalog_wal_seq: snap_data.snapshot_catalog_wal_seq,
            next_catalog_wal_seq: snap_data.snapshot_catalog_wal_seq.saturating_add(1),
            next_char_id: snap_data.next_char_id.max(INITIAL_CHAR_ID),
            next_item_id: snap_data.next_item_id.max(INITIAL_ITEM_ID),
            accounts: BTreeMap::new(),
            characters: BTreeMap::new(),
            char_name_index: HashMap::new(),
            catalog_wal_file: None,
            journal: HotCharacterJournal::new(),
        };

        for acc in snap_data.accounts {
            let key = acc.username.to_ascii_lowercase();
            store.accounts.insert(key, acc);
        }
        for ch in snap_data.characters {
            store.insert_character_in_memory(ch);
        }

        let wal_path = persist_dir.join(CATALOG_WAL_FILE);
        let mut catalog_wal_ops = 0usize;
        let mut catalog_wal_torn_tail = false;
        let mut max_replayed_seq = 0u64;
        if wal_path.exists() {
            let raw_wal = fs::read(&wal_path)?;
            if !raw_wal.is_empty() {
                let (ops, valid_end, had_torn) = parse_catalog_wal_stream(&raw_wal);
                catalog_wal_torn_tail = had_torn;
                if had_torn {
                    let f = OpenOptions::new().write(true).open(&wal_path)?;
                    f.set_len(valid_end as u64)?;
                    f.sync_data()?;
                }
                for (seq, op) in ops {
                    max_replayed_seq = max_replayed_seq.max(seq);
                    if seq <= store.snapshot_catalog_wal_seq {
                        continue;
                    }
                    store.apply_catalog_wal_op(op);
                    catalog_wal_ops += 1;
                }
            }
        }
        let latest_catalog_seq = store.snapshot_catalog_wal_seq.max(max_replayed_seq);
        store.next_catalog_wal_seq = latest_catalog_seq.saturating_add(1);

        // Persist an initial snapshot on a fresh store BEFORE attaching HotCharacterJournal
        // so a SIGKILL before the first clean checkpoint/shutdown retains matching world_token.
        if !snapshot_loaded {
            store.snapshot_catalog_wal_seq = latest_catalog_seq;
            store.write_current_snapshot(
                store.snapshot_hot_wal_seq,
                store.snapshot_catalog_wal_seq,
            )?;
        }

        let empty_watermarks = HashMap::new();
        let hot_report = recover_hot_wal_dir(
            &hot_wal_dir,
            &store.world_token,
            store.snapshot_hot_wal_seq,
            &empty_watermarks,
        )?;
        for delta in &hot_report.deltas {
            store.apply_hot_delta(delta);
        }

        let start_seq = store.snapshot_hot_wal_seq.max(hot_report.max_seq);
        store
            .journal
            .attach_wal(&hot_wal_dir, &store.world_token, start_seq)?;

        let wal_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)?;
        store.catalog_wal_file = Some(wal_file);

        let stats = StoreRecoveryStats {
            snapshot_loaded,
            catalog_wal_ops,
            catalog_wal_torn_tail,
            hot_wal_frames: hot_report.replayed_frames,
            hot_wal_applied_ops: hot_report.applied_ops,
            hot_wal_torn_tails: hot_report.torn_tails_trimmed,
            accounts: store.accounts.len(),
            characters: store.characters.len(),
        };

        Ok((store, stats))
    }

    fn insert_character_in_memory(&mut self, ch: CharacterRecord) {
        if ch.id >= self.next_char_id {
            self.next_char_id = ch.id.saturating_add(1);
        }
        for item in &ch.items {
            if item.id >= self.next_item_id {
                self.next_item_id = item.id.saturating_add(1);
            }
        }
        if let Some(prev) = self.characters.remove(&ch.id) {
            self.char_name_index.remove(&prev.name.to_ascii_lowercase());
        }
        self.char_name_index
            .insert(ch.name.to_ascii_lowercase(), ch.id);
        self.characters.insert(ch.id, ch);
    }

    fn remove_character_in_memory(&mut self, character_id: i64) {
        if let Some(prev) = self.characters.remove(&character_id) {
            self.char_name_index.remove(&prev.name.to_ascii_lowercase());
        }
    }

    fn apply_catalog_wal_op(&mut self, op: CatalogWalOp) {
        match op {
            CatalogWalOp::UpsertAccount(acc) => {
                let key = acc.username.to_ascii_lowercase();
                self.accounts.insert(key, acc);
            }
            CatalogWalOp::CreateCharacter(ch) => {
                self.insert_character_in_memory(ch);
            }
            CatalogWalOp::DeleteCharacter { character_id } => {
                self.remove_character_in_memory(character_id);
            }
            CatalogWalOp::UpdateItemAmount {
                character_id,
                item_id,
                amount,
            } => {
                if let Some(ch) = self.characters.get_mut(&character_id) {
                    if let Some(item) = ch.items.iter_mut().find(|i| i.id == item_id) {
                        item.amount = amount;
                    }
                }
            }
        }
    }

    fn apply_hot_delta(&mut self, delta: &l2_persist_core::HotCharacterDelta) {
        let Some(ch) = self.characters.get_mut(&delta.character_id) else {
            return;
        };
        let f = &delta.fields;
        if let Some(FieldInt::Valid(v)) = f.level {
            if let Ok(lv) = i32::try_from(v) {
                ch.level = lv;
            }
        }
        if let Some(FieldInt::Valid(v)) = f.exp {
            ch.exp = v;
        }
        if let Some(FieldInt::Valid(v)) = f.sp {
            ch.sp = v;
        }
        if let Some(FieldFloat::Valid(v)) = f.hp {
            if v.is_finite() {
                ch.hp = v;
            }
        }
        if let Some(FieldFloat::Valid(v)) = f.max_hp {
            if v.is_finite() {
                ch.max_hp = v;
            }
        }
        if let Some(FieldFloat::Valid(v)) = f.mp {
            if v.is_finite() {
                ch.mp = v;
            }
        }
        if let Some(FieldFloat::Valid(v)) = f.max_mp {
            if v.is_finite() {
                ch.max_mp = v;
            }
        }
        if let Some(FieldInt::Valid(v)) = f.loc_x {
            if let Ok(x) = i32::try_from(v) {
                ch.loc_x = x;
            }
        }
        if let Some(FieldInt::Valid(v)) = f.loc_y {
            if let Ok(y) = i32::try_from(v) {
                ch.loc_y = y;
            }
        }
        if let Some(FieldInt::Valid(v)) = f.loc_z {
            if let Ok(z) = i32::try_from(v) {
                ch.loc_z = z;
            }
        }
        if let Some(FieldInt::Valid(v)) = f.head {
            if let Ok(h) = i32::try_from(v) {
                ch.head = h;
            }
        }
        if let Some(FieldInt::Valid(v)) = f.pvp {
            if let Ok(pvp) = i32::try_from(v) {
                ch.pvp = pvp;
            }
        }
        if let Some(FieldInt::Valid(v)) = f.pk {
            if let Ok(pk) = i32::try_from(v) {
                ch.pk = pk;
            }
        }
        if let Some(FieldInt::Valid(v)) = f.karma {
            if let Ok(karma) = i32::try_from(v) {
                ch.karma = karma;
            }
        }
        for (&item_id, &val) in &delta.items {
            if let FieldInt::Valid(amount) = val {
                if let Some(item) = ch.items.iter_mut().find(|i| i.id == item_id) {
                    item.amount = amount;
                }
            }
        }
    }

    fn append_catalog_wal(&mut self, op: &CatalogWalOp) -> io::Result<()> {
        let seq = self.next_catalog_wal_seq;
        let encoded = encode_catalog_wal_record(seq, op)?;
        let file = match self.catalog_wal_file.as_mut() {
            Some(file) => file,
            None => {
                let wal_path = self.persist_dir.join(CATALOG_WAL_FILE);
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&wal_path)?;
                self.catalog_wal_file.insert(file)
            }
        };
        file.write_all(&encoded)?;
        file.sync_data()?;
        self.next_catalog_wal_seq = seq.saturating_add(1);
        Ok(())
    }

    fn write_current_snapshot(
        &self,
        snapshot_hot_wal_seq: u64,
        snapshot_catalog_wal_seq: u64,
    ) -> io::Result<()> {
        let snap = SnapshotData {
            snapshot_hot_wal_seq,
            snapshot_catalog_wal_seq,
            world_token: self.world_token.clone(),
            next_char_id: self.next_char_id,
            next_item_id: self.next_item_id,
            accounts: self.accounts.values().cloned().collect(),
            characters: self.characters.values().cloned().collect(),
        };
        write_atomic_snapshot(&self.persist_dir, &snap)
    }

    pub fn account_exists(&self, username: &str) -> bool {
        self.accounts.contains_key(&username.to_ascii_lowercase())
    }

    pub fn authenticate_account(
        &mut self,
        username: &str,
        password: &str,
        auto_create: bool,
    ) -> io::Result<AccountAuthOutcome> {
        let lower = username.to_ascii_lowercase();
        let candidate_hash = hash_account_password(&lower, password);
        if let Some(existing) = self.accounts.get(&lower) {
            if constant_time_eq(
                existing.password_hash.as_bytes(),
                candidate_hash.as_bytes(),
            ) {
                return Ok(AccountAuthOutcome::Authenticated(existing.username.clone()));
            }
            return Ok(AccountAuthOutcome::WrongPassword);
        }
        if !auto_create {
            return Ok(AccountAuthOutcome::NotFound);
        }
        if lower.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "username cannot be empty",
            ));
        }
        let record = AccountRecord {
            username: lower.clone(),
            password_hash: candidate_hash,
        };
        self.append_catalog_wal(&CatalogWalOp::UpsertAccount(record.clone()))?;
        self.accounts.insert(lower, record.clone());
        Ok(AccountAuthOutcome::Authenticated(record.username))
    }

    pub fn ensure_account(&mut self, username: &str, password: &str) -> io::Result<()> {
        let lower = username.to_ascii_lowercase();
        if self.accounts.contains_key(&lower) {
            return Ok(());
        }
        if lower.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "username cannot be empty",
            ));
        }
        let record = AccountRecord {
            username: lower.clone(),
            password_hash: hash_account_password(&lower, password),
        };
        self.append_catalog_wal(&CatalogWalOp::UpsertAccount(record.clone()))?;
        self.accounts.insert(lower, record);
        Ok(())
    }

    pub fn characters_for_account(&self, username: &str) -> Vec<CharacterRecord> {
        self.characters
            .values()
            .filter(|ch| ch.username.eq_ignore_ascii_case(username))
            .cloned()
            .collect()
    }

    pub fn character_by_id(&self, id: i64) -> Option<&CharacterRecord> {
        self.characters.get(&id)
    }

    pub fn character_by_name(&self, name: &str) -> Option<&CharacterRecord> {
        let id = self.char_name_index.get(&name.to_ascii_lowercase())?;
        self.characters.get(id)
    }

    pub fn create_character(
        &mut self,
        spec: NewCharacterSpec,
    ) -> Result<CharacterRecord, CreateCharError> {
        if !is_valid_character_name(&spec.name) {
            return Err(CreateCharError::InvalidName);
        }
        let char_count = self
            .characters
            .values()
            .filter(|ch| ch.username.eq_ignore_ascii_case(&spec.username))
            .count();
        if char_count >= MAX_CHARACTERS_PER_ACCOUNT {
            return Err(CreateCharError::TooManyCharacters);
        }
        let lower_name = spec.name.to_ascii_lowercase();
        if self.char_name_index.contains_key(&lower_name) {
            return Err(CreateCharError::NameAlreadyExists);
        }
        if !spec.hp.is_finite()
            || !spec.max_hp.is_finite()
            || !spec.mp.is_finite()
            || !spec.max_mp.is_finite()
            || !spec.cp.is_finite()
            || !spec.max_cp.is_finite()
        {
            return Err(CreateCharError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-finite character vitals",
            )));
        }

        let char_id = self.next_char_id;
        let mut next_item_id = self.next_item_id;
        let mut items = Vec::with_capacity(spec.starter_items.len());
        for item_spec in spec.starter_items {
            let item_id = next_item_id;
            next_item_id = next_item_id.checked_add(1).ok_or_else(|| {
                CreateCharError::Io(io::Error::other("item id space exhausted"))
            })?;
            items.push(ItemRecord {
                id: item_id,
                self_id: item_spec.self_id,
                name: item_spec.name,
                amount: item_spec.amount,
                enchant: 0,
                equipped: item_spec.equipped,
                slot: item_spec.slot,
                class1: item_spec.class1,
                class2: item_spec.class2,
            });
        }
        let _next_char = char_id
            .checked_add(1)
            .ok_or_else(|| CreateCharError::Io(io::Error::other("character id space exhausted")))?;

        let record = CharacterRecord {
            id: char_id,
            username: spec.username,
            name: spec.name,
            title: String::new(),
            class_id: spec.class_id,
            race: spec.race,
            sex: spec.sex,
            face: spec.face,
            hair: spec.hair,
            hair_color: spec.hair_color,
            level: spec.level,
            exp: 0,
            sp: 0,
            hp: spec.hp,
            max_hp: spec.max_hp,
            mp: spec.mp,
            max_mp: spec.max_mp,
            cp: spec.cp,
            max_cp: spec.max_cp,
            loc_x: spec.loc_x,
            loc_y: spec.loc_y,
            loc_z: spec.loc_z,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            items,
        };

        self.append_catalog_wal(&CatalogWalOp::CreateCharacter(record.clone()))?;
        self.insert_character_in_memory(record.clone());
        Ok(record)
    }

    pub fn delete_character(&mut self, username: &str, slot: usize) -> io::Result<bool> {
        let Some(character_id) = self
            .characters
            .values()
            .filter(|ch| ch.username.eq_ignore_ascii_case(username))
            .nth(slot)
            .map(|ch| ch.id)
        else {
            return Ok(false);
        };

        self.append_catalog_wal(&CatalogWalOp::DeleteCharacter { character_id })?;
        self.remove_character_in_memory(character_id);
        Ok(true)
    }

    pub fn record_location(
        &mut self,
        character_id: i64,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        wait_durable: bool,
    ) -> io::Result<u64> {
        if !self.characters.contains_key(&character_id) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character not found",
            ));
        }
        self.journal.record_location(
            character_id,
            Some(FieldInt::Valid(i64::from(loc_x))),
            Some(FieldInt::Valid(i64::from(loc_y))),
            Some(FieldInt::Valid(i64::from(loc_z))),
            Some(FieldInt::Valid(i64::from(head))),
        );
        let seq = self.journal.commit_wal(wait_durable)?;
        if let Some(ch) = self.characters.get_mut(&character_id) {
            ch.loc_x = loc_x;
            ch.loc_y = loc_y;
            ch.loc_z = loc_z;
            ch.head = head;
        }
        Ok(seq)
    }

    pub fn record_vitals(
        &mut self,
        character_id: i64,
        hp: f64,
        max_hp: f64,
        mp: f64,
        max_mp: f64,
        wait_durable: bool,
    ) -> io::Result<u64> {
        if !hp.is_finite() || !max_hp.is_finite() || !mp.is_finite() || !max_mp.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-finite vitals value",
            ));
        }
        if !self.characters.contains_key(&character_id) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character not found",
            ));
        }
        self.journal.record_vitals(
            character_id,
            Some(FieldFloat::Valid(hp)),
            Some(FieldFloat::Valid(max_hp)),
            Some(FieldFloat::Valid(mp)),
            Some(FieldFloat::Valid(max_mp)),
        );
        let seq = self.journal.commit_wal(wait_durable)?;
        if let Some(ch) = self.characters.get_mut(&character_id) {
            ch.hp = hp;
            ch.max_hp = max_hp;
            ch.mp = mp;
            ch.max_mp = max_mp;
        }
        Ok(seq)
    }

    pub fn record_experience(
        &mut self,
        character_id: i64,
        level: i32,
        exp: i64,
        sp: i64,
        wait_durable: bool,
    ) -> io::Result<u64> {
        if !self.characters.contains_key(&character_id) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character not found",
            ));
        }
        self.journal.record_experience(
            character_id,
            Some(FieldInt::Valid(i64::from(level))),
            Some(FieldInt::Valid(exp)),
            Some(FieldInt::Valid(sp)),
        );
        let seq = self.journal.commit_wal(wait_durable)?;
        if let Some(ch) = self.characters.get_mut(&character_id) {
            ch.level = level;
            ch.exp = exp;
            ch.sp = sp;
        }
        Ok(seq)
    }

    pub fn record_item_amount(
        &mut self,
        character_id: i64,
        item_id: i64,
        amount: i64,
        wait_durable: bool,
    ) -> io::Result<u64> {
        let has_item = self
            .characters
            .get(&character_id)
            .is_some_and(|ch| ch.items.iter().any(|i| i.id == item_id));
        if !has_item {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character or item not found",
            ));
        }
        self.journal
            .record_item_amount(character_id, item_id, FieldInt::Valid(amount));
        let seq = self.journal.commit_wal(wait_durable)?;
        if let Some(ch) = self.characters.get_mut(&character_id) {
            if let Some(item) = ch.items.iter_mut().find(|i| i.id == item_id) {
                item.amount = amount;
            }
        }
        Ok(seq)
    }

    pub fn flush_hot_wal(&mut self) -> io::Result<u64> {
        self.journal.commit_wal(true)
    }

    pub fn checkpoint(&mut self) -> io::Result<u64> {
        let committed_seq = self.journal.commit_wal(true)?;
        let seq = committed_seq.max(self.snapshot_hot_wal_seq);
        let latest_catalog_seq = self
            .next_catalog_wal_seq
            .saturating_sub(1)
            .max(self.snapshot_catalog_wal_seq);

        self.write_current_snapshot(seq, latest_catalog_seq)?;
        self.snapshot_hot_wal_seq = seq;
        self.snapshot_catalog_wal_seq = latest_catalog_seq;

        // Drop the append handle before truncating so truncation works identically on Windows and Unix.
        drop(self.catalog_wal_file.take());
        let wal_path = self.persist_dir.join(CATALOG_WAL_FILE);
        {
            let truncated = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&wal_path)?;
            truncated.sync_data()?;
        }
        let reopened = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)?;
        self.catalog_wal_file = Some(reopened);

        if !self.journal.compact_wal(seq, true)? {
            return Err(io::Error::other("hot wal compaction faulted"));
        }
        self.journal.clear_pending();
        Ok(seq)
    }

    pub fn shutdown(&mut self) -> io::Result<()> {
        self.checkpoint()?;
        self.journal.detach_wal(Some(self.snapshot_hot_wal_seq));
        Ok(())
    }

    pub fn account_count(&self) -> usize {
        self.accounts.len()
    }

    pub fn character_count(&self) -> usize {
        self.characters.len()
    }

    pub fn durable_hot_wal_seq(&self) -> u64 {
        self.journal.durable_seq()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "l2_server_persist_{tag}_{}_{nanos}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sample_spec(username: &str, name: &str) -> NewCharacterSpec {
        NewCharacterSpec {
            username: username.to_owned(),
            name: name.to_owned(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 1,
            hair: 2,
            hair_color: 3,
            level: 1,
            hp: 100.0,
            max_hp: 100.0,
            mp: 50.0,
            max_mp: 50.0,
            cp: 40.0,
            max_cp: 40.0,
            loc_x: -71338,
            loc_y: 258271,
            loc_z: -3104,
            starter_items: vec![
                NewItemSpec {
                    self_id: 57,
                    name: "Adena".to_owned(),
                    amount: 100,
                    equipped: false,
                    slot: 0,
                    class1: 4,
                    class2: 0,
                },
                NewItemSpec {
                    self_id: 10,
                    name: "Dagger".to_owned(),
                    amount: 1,
                    equipped: true,
                    slot: 16,
                    class1: 0,
                    class2: 0,
                },
            ],
        }
    }

    #[test]
    fn sha256_rfc6234_test_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn account_create_auth_wrong_password_and_case_insensitive_lookup() {
        let dir = TempDirGuard::new("acct_auth");
        let (mut store, stats) = WorldStore::open(dir.path()).unwrap();
        assert!(!stats.snapshot_loaded);
        assert_eq!(store.account_count(), 0);

        assert_eq!(
            store.authenticate_account("Missing", "pw", false).unwrap(),
            AccountAuthOutcome::NotFound
        );
        assert_eq!(
            store
                .authenticate_account("Alice", "secret123", true)
                .unwrap(),
            AccountAuthOutcome::Authenticated("alice".to_owned())
        );
        assert_eq!(store.account_count(), 1);

        assert_eq!(
            store
                .authenticate_account("ALICE", "secret123", false)
                .unwrap(),
            AccountAuthOutcome::Authenticated("alice".to_owned())
        );
        assert_eq!(
            store
                .authenticate_account("aLiCe", "wrong", false)
                .unwrap(),
            AccountAuthOutcome::WrongPassword
        );

        // ensure_account must not overwrite existing password hash.
        store.ensure_account("ALICE", "different").unwrap();
        assert_eq!(
            store
                .authenticate_account("alice", "secret123", false)
                .unwrap(),
            AccountAuthOutcome::Authenticated("alice".to_owned())
        );
        store.ensure_account("Bob", "bobpw").unwrap();
        assert_eq!(store.account_count(), 2);
        assert_eq!(
            store.authenticate_account("BOB", "bobpw", false).unwrap(),
            AccountAuthOutcome::Authenticated("bob".to_owned())
        );
    }

    #[test]
    fn character_create_limits_duplicate_names_and_delete_by_slot() {
        let dir = TempDirGuard::new("char_crud");
        let (mut store, _) = WorldStore::open(dir.path()).unwrap();
        store.ensure_account("acct1", "pw").unwrap();
        store.ensure_account("acct2", "pw").unwrap();

        assert_eq!(
            store.create_character(sample_spec("acct1", "Bad_Name")),
            Err(CreateCharError::InvalidName)
        );
        assert_eq!(
            store.create_character(sample_spec("acct1", "")),
            Err(CreateCharError::InvalidName)
        );
        assert_eq!(
            store.create_character(sample_spec("acct1", "TooLongCharacter1")),
            Err(CreateCharError::InvalidName)
        );

        let c0 = store.create_character(sample_spec("acct1", "HeroOne")).unwrap();
        assert_eq!(c0.id, INITIAL_CHAR_ID);
        assert_eq!(c0.items.len(), 2);
        assert_eq!(c0.items[0].id, INITIAL_ITEM_ID);
        assert_eq!(c0.items[1].id, INITIAL_ITEM_ID + 1);

        assert_eq!(
            store.create_character(sample_spec("acct2", "heroone")),
            Err(CreateCharError::NameAlreadyExists)
        );

        for i in 1..7 {
            store
                .create_character(sample_spec("acct1", &format!("Hero{i}")))
                .unwrap();
        }
        assert_eq!(store.characters_for_account("ACCT1").len(), 7);
        assert_eq!(
            store.create_character(sample_spec("acct1", "HeroEight")),
            Err(CreateCharError::TooManyCharacters)
        );

        assert!(store.delete_character("ACCT1", 0).unwrap());
        assert!(!store.delete_character("acct1", 99).unwrap());
        let remaining = store.characters_for_account("acct1");
        assert_eq!(remaining.len(), 6);
        assert_eq!(remaining[0].name, "Hero1");
        assert!(store.character_by_name("HeroOne").is_none());
        assert_eq!(store.character_by_name("hero1").unwrap().id, remaining[0].id);
    }

    #[test]
    fn clean_shutdown_reopen_persists_all_state_and_compacts_wals() {
        let dir = TempDirGuard::new("clean_shutdown");
        let char_id;
        let item_id;
        {
            let (mut store, _) = WorldStore::open(dir.path()).unwrap();
            store
                .authenticate_account("Tester", "pass123", true)
                .unwrap();
            let ch = store
                .create_character(sample_spec("Tester", "Paladin"))
                .unwrap();
            char_id = ch.id;
            item_id = ch.items[0].id;

            store
                .record_location(char_id, 83400, 147943, -3404, 16384, true)
                .unwrap();
            store
                .record_vitals(char_id, 75.5, 120.0, 30.0, 60.0, true)
                .unwrap();
            store
                .record_experience(char_id, 12, 99_500, 4_200, true)
                .unwrap();
            store
                .record_item_amount(char_id, item_id, 12_345, true)
                .unwrap();
            assert!(store.durable_hot_wal_seq() > 0);
            store.shutdown().unwrap();
        }

        let wal_len = fs::metadata(dir.path().join(CATALOG_WAL_FILE))
            .unwrap()
            .len();
        assert_eq!(wal_len, 0);

        let (mut reopened, stats) = WorldStore::open(dir.path()).unwrap();
        assert!(stats.snapshot_loaded);
        assert_eq!(stats.catalog_wal_ops, 0);
        assert!(!stats.catalog_wal_torn_tail);
        assert_eq!(stats.hot_wal_frames, 0);
        assert_eq!(stats.hot_wal_applied_ops, 0);
        assert_eq!(stats.accounts, 1);
        assert_eq!(stats.characters, 1);

        assert_eq!(
            reopened
                .authenticate_account("tester", "pass123", false)
                .unwrap(),
            AccountAuthOutcome::Authenticated("tester".to_owned())
        );
        let ch = reopened.character_by_id(char_id).unwrap();
        assert_eq!(ch.loc_x, 83400);
        assert_eq!(ch.loc_y, 147943);
        assert_eq!(ch.loc_z, -3404);
        assert_eq!(ch.head, 16384);
        assert_eq!(ch.hp, 75.5);
        assert_eq!(ch.max_hp, 120.0);
        assert_eq!(ch.mp, 30.0);
        assert_eq!(ch.max_mp, 60.0);
        assert_eq!(ch.level, 12);
        assert_eq!(ch.exp, 99_500);
        assert_eq!(ch.sp, 4_200);
        assert_eq!(ch.items.len(), 2);
        assert_eq!(ch.items[0].amount, 12_345);
        assert_eq!(ch.items[1].name, "Dagger");
    }

    #[test]
    fn simulated_sigkill_recovery_replays_hot_wal_and_trims_torn_catalog_wal() {
        let dir = TempDirGuard::new("sigkill_recovery");
        let created;
        {
            let (mut store, _) = WorldStore::open(dir.path()).unwrap();
            store
                .authenticate_account("CrashUser", "pw999", true)
                .unwrap();
            created = store
                .create_character(sample_spec("CrashUser", "Survivor"))
                .unwrap();
            store
                .record_location(created.id, 11111, 22222, -3333, 9001, true)
                .unwrap();

            // Simulate a torn catalog.wal tail written right as SIGKILL hits.
            let mut wal = OpenOptions::new()
                .append(true)
                .open(dir.path().join(CATALOG_WAL_FILE))
                .unwrap();
            wal.write_all(b"L2CW\x10\x00\x00\x00TORN_GARBAGE").unwrap();
            wal.sync_data().unwrap();
            // Drop store WITHOUT calling shutdown().
        }

        let (mut recovered, stats) = WorldStore::open(dir.path()).unwrap();
        assert!(stats.snapshot_loaded);
        assert!(stats.catalog_wal_torn_tail);
        assert_eq!(stats.catalog_wal_ops, 2);
        assert!(stats.hot_wal_applied_ops > 0);
        assert_eq!(stats.accounts, 1);
        assert_eq!(stats.characters, 1);

        assert_eq!(
            recovered
                .authenticate_account("crashuser", "pw999", false)
                .unwrap(),
            AccountAuthOutcome::Authenticated("crashuser".to_owned())
        );
        let ch = recovered.character_by_id(created.id).unwrap();
        assert_eq!(ch.name, "Survivor");
        assert_eq!(ch.loc_x, 11111);
        assert_eq!(ch.loc_y, 22222);
        assert_eq!(ch.loc_z, -3333);
        assert_eq!(ch.head, 9001);
        assert_eq!(ch.items, created.items);

        // Verify torn tail was truncated cleanly so a subsequent reopen is clean.
        recovered.record_location(created.id, 555, 666, -777, 42, true).unwrap();
        recovered.shutdown().unwrap();
        let (reopened, clean_stats) = WorldStore::open(dir.path()).unwrap();
        assert!(!clean_stats.catalog_wal_torn_tail);
        let ch2 = reopened.character_by_id(created.id).unwrap();
        assert_eq!(ch2.loc_x, 555);
        assert_eq!(ch2.loc_y, 666);
        assert_eq!(ch2.loc_z, -777);
        assert_eq!(ch2.head, 42);
    }

    #[test]
    fn checkpoint_then_sigkill_preserves_post_checkpoint_hot_deltas_only() {
        let dir = TempDirGuard::new("checkpoint_sigkill");
        let char_id;
        let item_id;
        {
            let (mut store, _) = WorldStore::open(dir.path()).unwrap();
            store.ensure_account("ckptuser", "pw").unwrap();
            let ch = store
                .create_character(sample_spec("ckptuser", "CheckpointHero"))
                .unwrap();
            char_id = ch.id;
            item_id = ch.items[0].id;
            store
                .record_location(char_id, 10, 20, 30, 40, true)
                .unwrap();
            let ckpt_seq = store.checkpoint().unwrap();
            assert!(ckpt_seq > 0);

            // Post-checkpoint mutations without shutdown().
            store
                .record_vitals(char_id, 55.0, 150.0, 25.0, 75.0, true)
                .unwrap();
            store
                .record_experience(char_id, 5, 12_000, 300, true)
                .unwrap();
            store
                .record_item_amount(char_id, item_id, 999_999, true)
                .unwrap();
        }

        let (recovered, stats) = WorldStore::open(dir.path()).unwrap();
        assert!(stats.snapshot_loaded);
        assert_eq!(stats.catalog_wal_ops, 0);
        assert!(stats.hot_wal_applied_ops >= 3);
        let ch = recovered.character_by_id(char_id).unwrap();
        assert_eq!(ch.loc_x, 10);
        assert_eq!(ch.hp, 55.0);
        assert_eq!(ch.max_hp, 150.0);
        assert_eq!(ch.mp, 25.0);
        assert_eq!(ch.max_mp, 75.0);
        assert_eq!(ch.level, 5);
        assert_eq!(ch.exp, 12_000);
        assert_eq!(ch.sp, 300);
        assert_eq!(ch.items[0].amount, 999_999);
    }

    #[test]
    fn account_exists_matches_case_insensitively() {
        let dir = TempDirGuard::new("acct_exists");
        let (mut store, _) = WorldStore::open(dir.path()).unwrap();
        assert!(!store.account_exists("PlayerOne"));
        store.ensure_account("PlayerOne", "pw").unwrap();
        assert!(store.account_exists("playerone"));
        assert!(store.account_exists("PLAYERONE"));
        assert!(!store.account_exists("PlayerTwo"));
        store.shutdown().unwrap();

        let (reopened, _) = WorldStore::open(dir.path()).unwrap();
        assert!(reopened.account_exists("PlAyErOnE"));
        assert!(!reopened.account_exists("missing"));
    }

    #[test]
    fn sigkill_between_snapshot_and_catalog_wal_truncate_preserves_moved_location() {
        let dir = TempDirGuard::new("sigkill_snap_before_wal_truncate");
        let char_id;
        {
            let (mut store, _) = WorldStore::open(dir.path()).unwrap();
            store.ensure_account("sigkillacct", "pw").unwrap();
            let ch = store
                .create_character(sample_spec("sigkillacct", "MovedHero"))
                .unwrap();
            char_id = ch.id;
            assert_ne!((ch.loc_x, ch.loc_y, ch.loc_z), (100, 200, -3000));

            let hot_seq = store
                .record_location(char_id, 100, 200, -3000, 0, true)
                .unwrap();
            let cat_seq = store.next_catalog_wal_seq.saturating_sub(1);
            assert_eq!(cat_seq, 2);

            // Simulate SIGKILL right after atomic catalog.snap replacement and before
            // truncating catalog.wal (or calling shutdown()).
            store.write_current_snapshot(hot_seq, cat_seq).unwrap();
            assert!(fs::metadata(dir.path().join(CATALOG_WAL_FILE))
                .unwrap()
                .len()
                > 0);
        }

        let (mut recovered, stats) = WorldStore::open(dir.path()).unwrap();
        assert!(stats.snapshot_loaded);
        assert_eq!(stats.catalog_wal_ops, 0);
        assert_eq!(recovered.snapshot_catalog_wal_seq, 2);
        assert_eq!(recovered.next_catalog_wal_seq, 3);

        let ch = recovered.character_by_id(char_id).unwrap();
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z), (100, 200, -3000));

        // Subsequent catalog and hot mutations must advance sequences and persist cleanly.
        let second = recovered
            .create_character(sample_spec("sigkillacct", "SecondHero"))
            .unwrap();
        assert_eq!(recovered.next_catalog_wal_seq, 4);
        recovered
            .record_location(char_id, 400, 500, -2500, 123, true)
            .unwrap();
        recovered.shutdown().unwrap();

        let (reopened, clean_stats) = WorldStore::open(dir.path()).unwrap();
        assert!(clean_stats.snapshot_loaded);
        assert_eq!(clean_stats.catalog_wal_ops, 0);
        assert_eq!(clean_stats.characters, 2);
        let ch1 = reopened.character_by_id(char_id).unwrap();
        assert_eq!((ch1.loc_x, ch1.loc_y, ch1.loc_z, ch1.head), (400, 500, -2500, 123));
        assert!(reopened.character_by_id(second.id).is_some());
    }

    #[test]
    fn append_catalog_wal_lazily_reopens_handle_after_partial_checkpoint() {
        let dir = TempDirGuard::new("lazy_wal_reopen");
        let (mut store, _) = WorldStore::open(dir.path()).unwrap();
        store.ensure_account("first", "pw").unwrap();
        store.checkpoint().unwrap();

        // Simulate a partial checkpoint leaving catalog_wal_file closed.
        drop(store.catalog_wal_file.take());
        store.ensure_account("second", "pw").unwrap();
        let ch = store
            .create_character(sample_spec("second", "RecoveredChar"))
            .unwrap();
        drop(store);

        let (reopened, stats) = WorldStore::open(dir.path()).unwrap();
        assert_eq!(stats.catalog_wal_ops, 2);
        assert!(reopened.account_exists("first"));
        assert!(reopened.account_exists("second"));
        assert_eq!(reopened.character_by_id(ch.id).unwrap().name, "RecoveredChar");
    }

    #[test]
    fn atomic_snapshot_rename_retries_permission_denied_and_cleans_tmp_on_failure() {
        let dir = TempDirGuard::new("rename_retry");
        let tmp_path = dir
            .path()
            .join(format!("{CATALOG_SNAP_TMP_PREFIX}{}", std::process::id()));
        let snap_path = dir.path().join(CATALOG_SNAP_FILE);

        // Succeeds after transient PermissionDenied attempts.
        fs::write(&tmp_path, b"payload").unwrap();
        let mut attempts = 0usize;
        rename_with_retry(&tmp_path, &snap_path, |src, dst| {
            attempts += 1;
            if attempts < 3 {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            } else {
                fs::rename(src, dst)
            }
        })
        .unwrap();
        assert_eq!(attempts, 3);
        assert!(!tmp_path.exists());
        assert_eq!(fs::read(&snap_path).unwrap(), b"payload");

        // Removes temp file when PermissionDenied persists through all attempts.
        fs::write(&tmp_path, b"stale1").unwrap();
        let mut exhausted_attempts = 0usize;
        let err = rename_with_retry(&tmp_path, &snap_path, |_, _| {
            exhausted_attempts += 1;
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(exhausted_attempts, RENAME_RETRY_MAX_ATTEMPTS);
        assert!(!tmp_path.exists());

        // Does not retry non-PermissionDenied errors and removes temp file.
        fs::write(&tmp_path, b"stale2").unwrap();
        let mut other_attempts = 0usize;
        let err2 = rename_with_retry(&tmp_path, &snap_path, |_, _| {
            other_attempts += 1;
            Err(io::Error::from(io::ErrorKind::InvalidInput))
        })
        .unwrap_err();
        assert_eq!(err2.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(other_attempts, 1);
        assert!(!tmp_path.exists());

        // Verify stale PID-scoped temp files are cleaned on WorldStore::open.
        let open_dir = TempDirGuard::new("rename_tmp_cleanup");
        let stale_pid_tmp = open_dir
            .path()
            .join(format!("{CATALOG_SNAP_TMP_PREFIX}999999"));
        fs::write(&stale_pid_tmp, b"partial").unwrap();
        let _ = WorldStore::open(open_dir.path()).unwrap();
        assert!(!stale_pid_tmp.exists());
    }
}
