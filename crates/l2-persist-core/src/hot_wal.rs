//! Pure-safe, non-blocking `O_APPEND` binary WAL and coalescing journal for hot character
//! persistence (`characters` + stackable `items` amount updates).
//!
//! Guarantees:
//! - `#![forbid(unsafe_code)]`, zero external crate dependencies (portable across
//!   `linux-x64`, `win32-x64`, and `darwin-arm64`).
//! - Deterministic IEEE-CRC32 framed little-endian WAL with torn-tail truncation.
//! - Generation fencing via `world_token.meta` so restored/replaced worlds never replay
//!   stale WAL entries from an older database file.
//! - Exact LSN watermark tracking (`first_wal_seq` / `last_wal_seq`) so per-character
//!   synchronous SQLite flushes (`withCharacterFlush`) and periodic batched CQRS flushes
//!   can interleave with arbitrary `SIGKILL` crashes without losing or duplicating writes.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crate::crc32::crc32_hash;

pub const HOT_WAL_MAGIC: [u8; 4] = *b"HWAL";
pub const HOT_WAL_SCHEMA_V1: u16 = 1;
pub const WORLD_TOKEN_MAGIC: [u8; 4] = *b"L2WT";
pub const WORLD_TOKEN_VERSION: u16 = 1;
pub const MAX_WORLD_TOKEN_BYTES: usize = 256;
pub const MAX_HOT_OPS_PER_FRAME: usize = 65_536;
pub const MAX_HOT_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_ITEMS_PER_CHARACTER: usize = 4_096;

pub const FIELD_LEVEL: u16 = 1 << 0;
pub const FIELD_EXP: u16 = 1 << 1;
pub const FIELD_SP: u16 = 1 << 2;
pub const FIELD_HP: u16 = 1 << 3;
pub const FIELD_MAX_HP: u16 = 1 << 4;
pub const FIELD_MP: u16 = 1 << 5;
pub const FIELD_MAX_MP: u16 = 1 << 6;
pub const FIELD_LOC_X: u16 = 1 << 7;
pub const FIELD_LOC_Y: u16 = 1 << 8;
pub const FIELD_LOC_Z: u16 = 1 << 9;
pub const FIELD_HEAD: u16 = 1 << 10;
pub const FIELD_PVP: u16 = 1 << 11;
pub const FIELD_PK: u16 = 1 << 12;
pub const FIELD_KARMA: u16 = 1 << 13;
pub const FIELD_ALL_MASK: u16 = (1 << 14) - 1;

const OP_TAG_CHARACTER_PATCH: u8 = 1;
const OP_TAG_ITEM_AMOUNT: u8 = 2;

const WORLD_TOKEN_FILE: &str = "world_token.meta";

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

/// Integer column value staged for SQLite.
/// `InvalidNull` preserves caller-supplied bad values (e.g. `null` / `NaN`) in the
/// in-memory flush snapshot so SQLite constraint handling stays identical, while NEVER
/// emitting invalid values into the durable binary WAL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldInt {
    Valid(i64),
    InvalidNull,
}

/// Floating-point column value staged for SQLite (`hp`, `maxHp`, `mp`, `maxMp`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FieldFloat {
    Valid(f64),
    InvalidNull,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HotCharacterFields {
    pub level: Option<FieldInt>,
    pub exp: Option<FieldInt>,
    pub sp: Option<FieldInt>,
    pub hp: Option<FieldFloat>,
    pub max_hp: Option<FieldFloat>,
    pub mp: Option<FieldFloat>,
    pub max_mp: Option<FieldFloat>,
    pub loc_x: Option<FieldInt>,
    pub loc_y: Option<FieldInt>,
    pub loc_z: Option<FieldInt>,
    pub head: Option<FieldInt>,
    pub pvp: Option<FieldInt>,
    pub pk: Option<FieldInt>,
    pub karma: Option<FieldInt>,
}

impl HotCharacterFields {
    pub fn is_empty(&self) -> bool {
        self.level.is_none()
            && self.exp.is_none()
            && self.sp.is_none()
            && self.hp.is_none()
            && self.max_hp.is_none()
            && self.mp.is_none()
            && self.max_mp.is_none()
            && self.loc_x.is_none()
            && self.loc_y.is_none()
            && self.loc_z.is_none()
            && self.head.is_none()
            && self.pvp.is_none()
            && self.pk.is_none()
            && self.karma.is_none()
    }

    pub fn valid_mask(&self) -> u16 {
        let mut mask = 0u16;
        if matches!(self.level, Some(FieldInt::Valid(_))) {
            mask |= FIELD_LEVEL;
        }
        if matches!(self.exp, Some(FieldInt::Valid(_))) {
            mask |= FIELD_EXP;
        }
        if matches!(self.sp, Some(FieldInt::Valid(_))) {
            mask |= FIELD_SP;
        }
        if matches!(self.hp, Some(FieldFloat::Valid(v)) if v.is_finite()) {
            mask |= FIELD_HP;
        }
        if matches!(self.max_hp, Some(FieldFloat::Valid(v)) if v.is_finite()) {
            mask |= FIELD_MAX_HP;
        }
        if matches!(self.mp, Some(FieldFloat::Valid(v)) if v.is_finite()) {
            mask |= FIELD_MP;
        }
        if matches!(self.max_mp, Some(FieldFloat::Valid(v)) if v.is_finite()) {
            mask |= FIELD_MAX_MP;
        }
        if matches!(self.loc_x, Some(FieldInt::Valid(_))) {
            mask |= FIELD_LOC_X;
        }
        if matches!(self.loc_y, Some(FieldInt::Valid(_))) {
            mask |= FIELD_LOC_Y;
        }
        if matches!(self.loc_z, Some(FieldInt::Valid(_))) {
            mask |= FIELD_LOC_Z;
        }
        if matches!(self.head, Some(FieldInt::Valid(_))) {
            mask |= FIELD_HEAD;
        }
        if matches!(self.pvp, Some(FieldInt::Valid(_))) {
            mask |= FIELD_PVP;
        }
        if matches!(self.pk, Some(FieldInt::Valid(_))) {
            mask |= FIELD_PK;
        }
        if matches!(self.karma, Some(FieldInt::Valid(_))) {
            mask |= FIELD_KARMA;
        }
        mask
    }

    /// Overwrites any field present in `newer`.
    pub fn merge_newer_over(&mut self, newer: &Self) {
        if newer.level.is_some() {
            self.level = newer.level;
        }
        if newer.exp.is_some() {
            self.exp = newer.exp;
        }
        if newer.sp.is_some() {
            self.sp = newer.sp;
        }
        if newer.hp.is_some() {
            self.hp = newer.hp;
        }
        if newer.max_hp.is_some() {
            self.max_hp = newer.max_hp;
        }
        if newer.mp.is_some() {
            self.mp = newer.mp;
        }
        if newer.max_mp.is_some() {
            self.max_mp = newer.max_mp;
        }
        if newer.loc_x.is_some() {
            self.loc_x = newer.loc_x;
        }
        if newer.loc_y.is_some() {
            self.loc_y = newer.loc_y;
        }
        if newer.loc_z.is_some() {
            self.loc_z = newer.loc_z;
        }
        if newer.head.is_some() {
            self.head = newer.head;
        }
        if newer.pvp.is_some() {
            self.pvp = newer.pvp;
        }
        if newer.pk.is_some() {
            self.pk = newer.pk;
        }
        if newer.karma.is_some() {
            self.karma = newer.karma;
        }
    }

    /// Fills only `None` slots from `older` (so newer fields win).
    pub fn merge_older_under(&mut self, older: &Self) {
        if self.level.is_none() {
            self.level = older.level;
        }
        if self.exp.is_none() {
            self.exp = older.exp;
        }
        if self.sp.is_none() {
            self.sp = older.sp;
        }
        if self.hp.is_none() {
            self.hp = older.hp;
        }
        if self.max_hp.is_none() {
            self.max_hp = older.max_hp;
        }
        if self.mp.is_none() {
            self.mp = older.mp;
        }
        if self.max_mp.is_none() {
            self.max_mp = older.max_mp;
        }
        if self.loc_x.is_none() {
            self.loc_x = older.loc_x;
        }
        if self.loc_y.is_none() {
            self.loc_y = older.loc_y;
        }
        if self.loc_z.is_none() {
            self.loc_z = older.loc_z;
        }
        if self.head.is_none() {
            self.head = older.head;
        }
        if self.pvp.is_none() {
            self.pvp = older.pvp;
        }
        if self.pk.is_none() {
            self.pk = older.pk;
        }
        if self.karma.is_none() {
            self.karma = older.karma;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HotCharacterDelta {
    pub character_id: i64,
    pub fields: HotCharacterFields,
    pub items: BTreeMap<i64, FieldInt>,
    pub first_wal_seq: u64,
    pub last_wal_seq: u64,
    pub wal_dirty: bool,
}

impl HotCharacterDelta {
    pub fn new(character_id: i64) -> Self {
        Self {
            character_id,
            fields: HotCharacterFields::default(),
            items: BTreeMap::new(),
            first_wal_seq: 0,
            last_wal_seq: 0,
            wal_dirty: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.items.is_empty()
    }

    pub fn note_wal_seq(&mut self, seq: u64) {
        if seq == 0 {
            return;
        }
        if self.first_wal_seq == 0 || seq < self.first_wal_seq {
            self.first_wal_seq = seq;
        }
        if seq > self.last_wal_seq {
            self.last_wal_seq = seq;
        }
    }

    pub fn merge_older_under(&mut self, older: &Self) {
        self.fields.merge_older_under(&older.fields);
        for (&item_id, &val) in &older.items {
            self.items.entry(item_id).or_insert(val);
        }
        self.note_wal_seq(older.first_wal_seq);
        self.note_wal_seq(older.last_wal_seq);
        self.wal_dirty |= older.wal_dirty;
    }

    pub fn merge_newer_over(&mut self, newer: &Self) {
        self.fields.merge_newer_over(&newer.fields);
        for (&item_id, &val) in &newer.items {
            self.items.insert(item_id, val);
        }
        self.note_wal_seq(newer.first_wal_seq);
        self.note_wal_seq(newer.last_wal_seq);
        self.wal_dirty |= newer.wal_dirty;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HotWalOp {
    CharacterPatch {
        character_id: i64,
        fields: Box<HotCharacterFields>,
    },
    ItemAmount {
        character_id: i64,
        item_id: i64,
        amount: i64,
    },
}

impl HotWalOp {
    pub fn character_id(&self) -> i64 {
        match *self {
            HotWalOp::CharacterPatch { character_id, .. }
            | HotWalOp::ItemAmount { character_id, .. } => character_id,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HotWalFrame {
    pub seq: u64,
    pub ops: Vec<HotWalOp>,
}

fn push_field_int(out: &mut Vec<u8>, v: Option<FieldInt>) {
    if let Some(FieldInt::Valid(x)) = v {
        out.extend_from_slice(&x.to_le_bytes());
    }
}

fn push_field_float(out: &mut Vec<u8>, v: Option<FieldFloat>) {
    if let Some(FieldFloat::Valid(x)) = v {
        if x.is_finite() {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }
}

pub fn encode_hot_wal_frame(frame: &HotWalFrame) -> Result<Vec<u8>, &'static str> {
    if frame.seq == 0 {
        return Err("hot_wal_seq_zero");
    }
    if frame.ops.len() > MAX_HOT_OPS_PER_FRAME {
        return Err("hot_wal_too_many_ops");
    }

    let mut body = Vec::with_capacity(12 + frame.ops.len().saturating_mul(32));
    body.extend_from_slice(&frame.seq.to_le_bytes());
    body.extend_from_slice(&(frame.ops.len() as u32).to_le_bytes());

    for op in &frame.ops {
        match op {
            HotWalOp::CharacterPatch {
                character_id,
                fields,
            } => {
                if *character_id <= 0 {
                    return Err("hot_wal_invalid_character_id");
                }
                let mask = fields.valid_mask();
                if mask == 0 {
                    return Err("hot_wal_empty_character_patch");
                }
                body.push(OP_TAG_CHARACTER_PATCH);
                body.extend_from_slice(&character_id.to_le_bytes());
                body.extend_from_slice(&mask.to_le_bytes());
                push_field_int(&mut body, fields.level);
                push_field_int(&mut body, fields.exp);
                push_field_int(&mut body, fields.sp);
                push_field_float(&mut body, fields.hp);
                push_field_float(&mut body, fields.max_hp);
                push_field_float(&mut body, fields.mp);
                push_field_float(&mut body, fields.max_mp);
                push_field_int(&mut body, fields.loc_x);
                push_field_int(&mut body, fields.loc_y);
                push_field_int(&mut body, fields.loc_z);
                push_field_int(&mut body, fields.head);
                push_field_int(&mut body, fields.pvp);
                push_field_int(&mut body, fields.pk);
                push_field_int(&mut body, fields.karma);
            }
            HotWalOp::ItemAmount {
                character_id,
                item_id,
                amount,
            } => {
                if *character_id <= 0 || *item_id <= 0 {
                    return Err("hot_wal_invalid_item_ids");
                }
                body.push(OP_TAG_ITEM_AMOUNT);
                body.extend_from_slice(&character_id.to_le_bytes());
                body.extend_from_slice(&item_id.to_le_bytes());
                body.extend_from_slice(&amount.to_le_bytes());
            }
        }
    }

    if body.len() > MAX_HOT_FRAME_BYTES {
        return Err("hot_wal_frame_too_large");
    }

    let mut out = Vec::with_capacity(12 + body.len() + 4);
    out.extend_from_slice(&HOT_WAL_MAGIC);
    out.extend_from_slice(&HOT_WAL_SCHEMA_V1.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    let crc = crc32_hash(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    Ok(out)
}

struct SliceReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> SliceReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn read_bytes<const N: usize>(&mut self) -> Result<[u8; N], &'static str> {
        let end = self.pos.checked_add(N).ok_or("eof")?;
        if end > self.buf.len() {
            return Err("eof");
        }
        let mut arr = [0u8; N];
        arr.copy_from_slice(&self.buf[self.pos..end]);
        self.pos = end;
        Ok(arr)
    }

    fn read_u8(&mut self) -> Result<u8, &'static str> {
        Ok(self.read_bytes::<1>()?[0])
    }

    fn read_u16(&mut self) -> Result<u16, &'static str> {
        Ok(u16::from_le_bytes(self.read_bytes::<2>()?))
    }

    fn read_u32(&mut self) -> Result<u32, &'static str> {
        Ok(u32::from_le_bytes(self.read_bytes::<4>()?))
    }

    fn read_u64(&mut self) -> Result<u64, &'static str> {
        Ok(u64::from_le_bytes(self.read_bytes::<8>()?))
    }

    fn read_i64(&mut self) -> Result<i64, &'static str> {
        Ok(i64::from_le_bytes(self.read_bytes::<8>()?))
    }

    fn read_f64(&mut self) -> Result<f64, &'static str> {
        let v = f64::from_le_bytes(self.read_bytes::<8>()?);
        if !v.is_finite() {
            return Err("non_finite_float");
        }
        Ok(v)
    }
}

fn decode_hot_wal_body(body: &[u8]) -> Result<HotWalFrame, &'static str> {
    let mut r = SliceReader::new(body);
    let seq = r.read_u64()?;
    if seq == 0 {
        return Err("hot_wal_seq_zero");
    }
    let op_count = r.read_u32()? as usize;
    if op_count > MAX_HOT_OPS_PER_FRAME {
        return Err("hot_wal_too_many_ops");
    }
    let mut ops = Vec::with_capacity(op_count.min(1024));
    for _ in 0..op_count {
        let tag = r.read_u8()?;
        match tag {
            OP_TAG_CHARACTER_PATCH => {
                let character_id = r.read_i64()?;
                if character_id <= 0 {
                    return Err("hot_wal_invalid_character_id");
                }
                let mask = r.read_u16()?;
                if mask == 0 || (mask & !FIELD_ALL_MASK) != 0 {
                    return Err("hot_wal_invalid_field_mask");
                }
                let mut f = HotCharacterFields::default();
                if (mask & FIELD_LEVEL) != 0 {
                    f.level = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_EXP) != 0 {
                    f.exp = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_SP) != 0 {
                    f.sp = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_HP) != 0 {
                    f.hp = Some(FieldFloat::Valid(r.read_f64()?));
                }
                if (mask & FIELD_MAX_HP) != 0 {
                    f.max_hp = Some(FieldFloat::Valid(r.read_f64()?));
                }
                if (mask & FIELD_MP) != 0 {
                    f.mp = Some(FieldFloat::Valid(r.read_f64()?));
                }
                if (mask & FIELD_MAX_MP) != 0 {
                    f.max_mp = Some(FieldFloat::Valid(r.read_f64()?));
                }
                if (mask & FIELD_LOC_X) != 0 {
                    f.loc_x = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_LOC_Y) != 0 {
                    f.loc_y = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_LOC_Z) != 0 {
                    f.loc_z = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_HEAD) != 0 {
                    f.head = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_PVP) != 0 {
                    f.pvp = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_PK) != 0 {
                    f.pk = Some(FieldInt::Valid(r.read_i64()?));
                }
                if (mask & FIELD_KARMA) != 0 {
                    f.karma = Some(FieldInt::Valid(r.read_i64()?));
                }
                ops.push(HotWalOp::CharacterPatch {
                    character_id,
                    fields: Box::new(f),
                });
            }
            OP_TAG_ITEM_AMOUNT => {
                let character_id = r.read_i64()?;
                let item_id = r.read_i64()?;
                let amount = r.read_i64()?;
                if character_id <= 0 || item_id <= 0 {
                    return Err("hot_wal_invalid_item_ids");
                }
                ops.push(HotWalOp::ItemAmount {
                    character_id,
                    item_id,
                    amount,
                });
            }
            _ => return Err("hot_wal_unknown_op_tag"),
        }
    }
    if r.pos != body.len() {
        return Err("hot_wal_trailing_body_bytes");
    }
    Ok(HotWalFrame { seq, ops })
}

/// Parses a concatenated stream of hot WAL frames, stopping cleanly at any torn or
/// corrupted tail. Returns `(frames, valid_byte_len, had_torn_tail)`.
pub fn parse_hot_wal_stream(data: &[u8]) -> (Vec<HotWalFrame>, usize, bool) {
    let mut frames = Vec::new();
    let mut pos = 0usize;
    let mut had_torn = false;

    while pos < data.len() {
        if data.len().saturating_sub(pos) < 16 {
            had_torn = true;
            break;
        }
        if data[pos..pos + 4] != HOT_WAL_MAGIC {
            had_torn = true;
            break;
        }
        let version = u16::from_le_bytes([data[pos + 4], data[pos + 5]]);
        let flags = u16::from_le_bytes([data[pos + 6], data[pos + 7]]);
        if version != HOT_WAL_SCHEMA_V1 || flags != 0 {
            had_torn = true;
            break;
        }
        let body_len = u32::from_le_bytes([
            data[pos + 8],
            data[pos + 9],
            data[pos + 10],
            data[pos + 11],
        ]) as usize;
        if !(12..=MAX_HOT_FRAME_BYTES).contains(&body_len) {
            had_torn = true;
            break;
        }
        let Some(body_end) = pos.checked_add(12).and_then(|v| v.checked_add(body_len)) else {
            had_torn = true;
            break;
        };
        let Some(frame_end) = body_end.checked_add(4) else {
            had_torn = true;
            break;
        };
        if frame_end > data.len() {
            had_torn = true;
            break;
        }
        let expected_crc = u32::from_le_bytes([
            data[body_end],
            data[body_end + 1],
            data[body_end + 2],
            data[body_end + 3],
        ]);
        let actual_crc = crc32_hash(&data[pos..body_end]);
        if actual_crc != expected_crc {
            had_torn = true;
            break;
        }
        match decode_hot_wal_body(&data[pos + 12..body_end]) {
            Ok(frame) => {
                frames.push(frame);
                pos = frame_end;
            }
            Err(_) => {
                had_torn = true;
                break;
            }
        }
    }

    (frames, pos, had_torn)
}

fn parse_hot_seg_id(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("hot_wal_")?.strip_suffix(".log")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn hot_seg_path(dir: &Path, seg_id: u64) -> PathBuf {
    dir.join(format!("hot_wal_{seg_id:012}.log"))
}

fn open_hot_seg(dir: &Path, seg_id: u64) -> io::Result<File> {
    let path = hot_seg_path(dir, seg_id);
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    sync_parent_dir(dir)?;
    Ok(file)
}

pub fn encode_world_token_bytes(token: &str) -> Result<Vec<u8>, &'static str> {
    let bytes = token.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_WORLD_TOKEN_BYTES {
        return Err("world token length out of range");
    }
    let mut buf = Vec::with_capacity(8 + bytes.len() + 4);
    buf.extend_from_slice(&WORLD_TOKEN_MAGIC);
    buf.extend_from_slice(&WORLD_TOKEN_VERSION.to_le_bytes());
    buf.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    buf.extend_from_slice(bytes);
    let crc = crc32_hash(&buf);
    buf.extend_from_slice(&crc.to_le_bytes());
    Ok(buf)
}

pub fn parse_world_token_bytes(data: &[u8]) -> Option<String> {
    if data.len() < 12 {
        return None;
    }
    if data[0..4] != WORLD_TOKEN_MAGIC {
        return None;
    }
    let ver = u16::from_le_bytes([data[4], data[5]]);
    let len = u16::from_le_bytes([data[6], data[7]]) as usize;
    if ver != WORLD_TOKEN_VERSION || len == 0 || len > MAX_WORLD_TOKEN_BYTES {
        return None;
    }
    if data.len() != 8 + len + 4 {
        return None;
    }
    let expected_crc = u32::from_le_bytes([
        data[8 + len],
        data[9 + len],
        data[10 + len],
        data[11 + len],
    ]);
    if crc32_hash(&data[..8 + len]) != expected_crc {
        return None;
    }
    std::str::from_utf8(&data[8..8 + len]).ok().map(str::to_owned)
}

pub fn write_world_token(dir: &Path, token: &str) -> io::Result<()> {
    let buf = encode_world_token_bytes(token)
        .map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?;
    fs::create_dir_all(dir)?;

    let target = dir.join(WORLD_TOKEN_FILE);
    let tmp = dir.join("world_token.meta.tmp");
    {
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        f.write_all(&buf)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, &target)?;
    sync_parent_dir(dir)?;
    Ok(())
}

pub fn read_world_token(dir: &Path) -> io::Result<Option<String>> {
    let path = dir.join(WORLD_TOKEN_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let data = fs::read(&path)?;
    Ok(parse_world_token_bytes(&data))
}

fn list_sorted_hot_segments(dir: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let mut segs = Vec::new();
    if !dir.exists() {
        return Ok(segs);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str() {
            if let Some(id) = parse_hot_seg_id(name) {
                segs.push((id, entry.path()));
            }
        }
    }
    segs.sort_by_key(|(id, _)| *id);
    Ok(segs)
}

#[derive(Debug, Default)]
pub struct HotWalRecoveryReport {
    pub deltas: Vec<HotCharacterDelta>,
    pub max_seq: u64,
    pub replayed_frames: usize,
    pub applied_ops: usize,
    pub skipped_ops: usize,
    pub torn_tails_trimmed: usize,
    pub token_mismatch: bool,
}

/// Recovers unprojected hot character mutations from `dir`, trimming any torn WAL tail.
///
/// Enforces generation fencing via `expected_world_token`: if `world_token.meta` is absent
/// or belongs to a different world, stale WAL segments are purged instead of being replayed
/// onto a restored or recreated SQLite database.
pub fn recover_hot_wal_dir(
    dir: &Path,
    expected_world_token: &str,
    global_projected_seq: u64,
    char_watermarks: &HashMap<i64, u64>,
) -> io::Result<HotWalRecoveryReport> {
    recover_hot_wal_dir_inner(
        dir,
        expected_world_token,
        global_projected_seq,
        char_watermarks,
        true,
    )
}

/// Read-only inspection variant of `recover_hot_wal_dir` (never mutates files on disk).
pub fn recover_hot_wal_dir_readonly(
    dir: &Path,
    expected_world_token: &str,
    global_projected_seq: u64,
    char_watermarks: &HashMap<i64, u64>,
) -> io::Result<HotWalRecoveryReport> {
    recover_hot_wal_dir_inner(
        dir,
        expected_world_token,
        global_projected_seq,
        char_watermarks,
        false,
    )
}

fn recover_hot_wal_dir_inner(
    dir: &Path,
    expected_world_token: &str,
    global_projected_seq: u64,
    char_watermarks: &HashMap<i64, u64>,
    mutate_disk: bool,
) -> io::Result<HotWalRecoveryReport> {
    if expected_world_token.is_empty() || expected_world_token.len() > MAX_WORLD_TOKEN_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid expected_world_token",
        ));
    }
    if !dir.exists() {
        return Ok(HotWalRecoveryReport {
            max_seq: global_projected_seq,
            ..HotWalRecoveryReport::default()
        });
    }

    let segs = list_sorted_hot_segments(dir)?;
    let stored_token = read_world_token(dir)?;
    let token_matches = stored_token.as_deref() == Some(expected_world_token);

    if !token_matches {
        let had_stale_data = !segs.is_empty() || stored_token.is_some();
        if mutate_disk {
            for (_, seg_path) in &segs {
                let _ = fs::remove_file(seg_path);
            }
            write_world_token(dir, expected_world_token)?;
        }
        return Ok(HotWalRecoveryReport {
            max_seq: global_projected_seq,
            token_mismatch: had_stale_data,
            ..HotWalRecoveryReport::default()
        });
    }

    let mut merged: BTreeMap<i64, HotCharacterDelta> = BTreeMap::new();
    let mut max_seq = global_projected_seq;
    let mut last_seen_frame_seq = 0u64;
    let mut replayed_frames = 0usize;
    let mut applied_ops = 0usize;
    let mut skipped_ops = 0usize;
    let mut torn_tails_trimmed = 0usize;

    let mut seg_payloads: Vec<(PathBuf, Vec<u8>)> = Vec::with_capacity(segs.len());
    for (_seg_id, seg_path) in segs {
        let data = fs::read(&seg_path)?;
        if data.is_empty() {
            if mutate_disk {
                let _ = fs::remove_file(&seg_path);
            }
            continue;
        }
        seg_payloads.push((seg_path, data));
    }

    let last_non_empty_idx = seg_payloads.len().saturating_sub(1);
    for (idx, (seg_path, data)) in seg_payloads.into_iter().enumerate() {
        let (frames, valid_len, had_torn) = parse_hot_wal_stream(&data);
        if had_torn {
            if idx < last_non_empty_idx {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "hot_wal_corrupt_closed_segment",
                ));
            }
            torn_tails_trimmed += 1;
            if mutate_disk {
                let f = OpenOptions::new().write(true).open(&seg_path)?;
                f.set_len(valid_len as u64)?;
                f.sync_all()?;
            }
        }
        for frame in frames {
            if frame.seq <= last_seen_frame_seq {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "hot_wal_non_monotonic_seq",
                ));
            }
            last_seen_frame_seq = frame.seq;
            max_seq = max_seq.max(frame.seq);
            let mut frame_applied_any = false;
            for op in frame.ops {
                let char_id = op.character_id();
                let wm = global_projected_seq
                    .max(char_watermarks.get(&char_id).copied().unwrap_or(0));
                if frame.seq <= wm {
                    skipped_ops += 1;
                    continue;
                }
                let entry = merged
                    .entry(char_id)
                    .or_insert_with(|| HotCharacterDelta::new(char_id));
                match op {
                    HotWalOp::CharacterPatch { fields, .. } => {
                        entry.fields.merge_newer_over(&fields);
                    }
                    HotWalOp::ItemAmount {
                        item_id, amount, ..
                    } => {
                        entry.items.insert(item_id, FieldInt::Valid(amount));
                    }
                }
                entry.note_wal_seq(frame.seq);
                applied_ops += 1;
                frame_applied_any = true;
            }
            if frame_applied_any {
                replayed_frames += 1;
            }
        }
    }

    Ok(HotWalRecoveryReport {
        deltas: merged.into_values().collect(),
        max_seq,
        replayed_frames,
        applied_ops,
        skipped_ops,
        torn_tails_trimmed,
        token_mismatch: false,
    })
}

enum HotWriterCmd {
    Append {
        seq: u64,
        encoded: Vec<u8>,
        ack_tx: Option<SyncSender<u64>>,
    },
    Compact {
        through_seq: u64,
        ack_tx: Option<SyncSender<bool>>,
    },
    Flush {
        ack_tx: SyncSender<bool>,
    },
    Shutdown,
}

/// Dedicated background `O_APPEND` + `fdatasync` writer for `HotCharacterJournal`.
pub struct AsyncHotWalWriter {
    cmd_tx: SyncSender<HotWriterCmd>,
    durable_seq: Arc<AtomicU64>,
    persist_faulted: Arc<AtomicBool>,
    writer_handle: Option<JoinHandle<()>>,
}

impl AsyncHotWalWriter {
    pub fn open(dir: &Path, world_token: &str, start_seq: u64) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        write_world_token(dir, world_token)?;
        let existing = list_sorted_hot_segments(dir)?;
        let max_existing_seg = existing.last().map(|(id, _)| *id).unwrap_or(0);
        // Clean up any stale 0-byte segments; retain non-empty segments with upper bound `start_seq`.
        let mut closed_segs: Vec<(u64, u64)> = Vec::new();
        for (id, seg_path) in existing {
            let len = fs::metadata(&seg_path).map(|m| m.len()).unwrap_or(0);
            if len == 0 {
                let _ = fs::remove_file(&seg_path);
            } else {
                closed_segs.push((id, start_seq));
            }
        }

        let initial_seg_id = start_seq
            .saturating_add(1)
            .max(max_existing_seg.saturating_add(1));

        let dir_buf = dir.to_path_buf();
        let (cmd_tx, cmd_rx) = sync_channel(4096);
        let durable_seq = Arc::new(AtomicU64::new(start_seq));
        let persist_faulted = Arc::new(AtomicBool::new(false));

        let durable_c = Arc::clone(&durable_seq);
        let fault_c = Arc::clone(&persist_faulted);
        let writer_handle = thread::spawn(move || {
            hot_writer_loop(
                dir_buf,
                initial_seg_id,
                closed_segs,
                cmd_rx,
                durable_c,
                fault_c,
            );
        });

        Ok(Self {
            cmd_tx,
            durable_seq,
            persist_faulted,
            writer_handle: Some(writer_handle),
        })
    }

    pub fn durable_seq(&self) -> u64 {
        self.durable_seq.load(Ordering::Acquire)
    }

    pub fn is_faulted(&self) -> bool {
        self.persist_faulted.load(Ordering::Acquire)
    }

    pub fn enqueue_frame(
        &self,
        seq: u64,
        encoded: Vec<u8>,
        need_ack: bool,
    ) -> io::Result<Option<Receiver<u64>>> {
        if self.is_faulted() {
            return Err(io::Error::other("hot wal persistence faulted"));
        }
        let (ack_tx, ack_rx) = if need_ack {
            let (tx, rx) = sync_channel(1);
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };
        match self.cmd_tx.try_send(HotWriterCmd::Append {
            seq,
            encoded,
            ack_tx,
        }) {
            Ok(()) => Ok(ack_rx),
            Err(TrySendError::Full(_)) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "hot wal queue full",
            )),
            Err(TrySendError::Disconnected(_)) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "hot wal writer closed",
            )),
        }
    }

    pub fn compact_through(&self, through_seq: u64, wait: bool) -> io::Result<bool> {
        if self.is_faulted() {
            return Err(io::Error::other("hot wal persistence faulted"));
        }
        if wait {
            let (tx, rx) = sync_channel(1);
            self.cmd_tx
                .send(HotWriterCmd::Compact {
                    through_seq,
                    ack_tx: Some(tx),
                })
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "hot wal writer closed"))?;
            rx.recv()
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "hot wal writer closed"))
        } else {
            let _ = self.cmd_tx.try_send(HotWriterCmd::Compact {
                through_seq,
                ack_tx: None,
            });
            Ok(true)
        }
    }

    pub fn flush(&self) -> io::Result<bool> {
        let (tx, rx) = sync_channel(1);
        self.cmd_tx
            .send(HotWriterCmd::Flush { ack_tx: tx })
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "hot wal writer closed"))?;
        rx.recv()
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "hot wal writer closed"))
    }

    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(HotWriterCmd::Shutdown);
        if let Some(h) = self.writer_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for AsyncHotWalWriter {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(HotWriterCmd::Shutdown);
        if let Some(h) = self.writer_handle.take() {
            let _ = h.join();
        }
    }
}

fn hot_writer_loop(
    dir: PathBuf,
    mut active_seg_id: u64,
    mut closed_segs: Vec<(u64, u64)>,
    cmd_rx: Receiver<HotWriterCmd>,
    durable_seq: Arc<AtomicU64>,
    persist_faulted: Arc<AtomicBool>,
) {
    let mut writer: Option<File> = None;
    let mut durable_len = 0u64;
    let mut active_seg_max_seq = 0u64;
    let mut staged: Vec<u8> = Vec::with_capacity(32 * 1024);
    let mut pending_acks: Vec<(u64, Option<SyncSender<u64>>)> = Vec::with_capacity(64);

    while let Ok(first) = cmd_rx.recv() {
        staged.clear();
        pending_acks.clear();
        let mut compact_req: Option<(u64, Option<SyncSender<bool>>)> = None;
        let mut flush_ack: Option<SyncSender<bool>> = None;
        let mut shutdown = false;

        let mut cur = Some(first);
        while let Some(cmd) = cur {
            match cmd {
                HotWriterCmd::Append {
                    seq,
                    encoded,
                    ack_tx,
                } => {
                    staged.extend_from_slice(&encoded);
                    pending_acks.push((seq, ack_tx));
                }
                HotWriterCmd::Compact {
                    through_seq,
                    ack_tx,
                } => {
                    compact_req = Some((through_seq, ack_tx));
                }
                HotWriterCmd::Flush { ack_tx } => {
                    flush_ack = Some(ack_tx);
                }
                HotWriterCmd::Shutdown => shutdown = true,
            }
            if compact_req.is_none()
                && flush_ack.is_none()
                && !shutdown
                && pending_acks.len() < 128
            {
                cur = cmd_rx.try_recv().ok();
            } else {
                cur = None;
            }
        }

        let mut commit_ok = !persist_faulted.load(Ordering::Acquire);
        if !commit_ok {
            pending_acks.clear();
        } else if !staged.is_empty() {
            if writer.is_none() {
                match open_hot_seg(&dir, active_seg_id) {
                    Ok(f) => {
                        durable_len = f.metadata().map(|m| m.len()).unwrap_or(0);
                        writer = Some(f);
                    }
                    Err(_) => {
                        commit_ok = false;
                        persist_faulted.store(true, Ordering::Release);
                        pending_acks.clear();
                    }
                }
            }
            if commit_ok {
                if let Some(f) = writer.as_mut() {
                    commit_ok = f.write_all(&staged).is_ok() && f.sync_data().is_ok();
                    if commit_ok {
                        durable_len = durable_len.saturating_add(staged.len() as u64);
                        let max_seq = pending_acks.iter().map(|(s, _)| *s).max().unwrap_or(0);
                        active_seg_max_seq = active_seg_max_seq.max(max_seq);
                        durable_seq.fetch_max(max_seq, Ordering::Release);
                        for (s, ack) in pending_acks.drain(..) {
                            if let Some(tx) = ack {
                                let _ = tx.send(s);
                            }
                        }
                    } else {
                        let _ = f.set_len(durable_len);
                        let _ = f.sync_data();
                        persist_faulted.store(true, Ordering::Release);
                        pending_acks.clear();
                    }
                }
            }
        }

        if let Some((through_seq, ack_tx)) = compact_req {
            let ok = commit_ok && !persist_faulted.load(Ordering::Acquire);
            if ok {
                // Close active segment before unlinking so rotation/deletion works on Windows
                // and no empty 0-byte segment is left behind until the next real append.
                if let Some(f) = writer.take() {
                    drop(f);
                    let old_seg_id = active_seg_id;
                    let old_max = active_seg_max_seq;
                    active_seg_id = active_seg_id.max(through_seq).saturating_add(1);
                    if durable_len > 0 {
                        closed_segs.push((old_seg_id, old_max));
                    } else {
                        let _ = fs::remove_file(hot_seg_path(&dir, old_seg_id));
                    }
                    durable_len = 0;
                    active_seg_max_seq = 0;
                }
                let mut remaining = Vec::with_capacity(closed_segs.len());
                let mut removed_any = false;
                for (seg_id, seg_max) in closed_segs.drain(..) {
                    if seg_max <= through_seq {
                        let _ = fs::remove_file(hot_seg_path(&dir, seg_id));
                        removed_any = true;
                    } else {
                        remaining.push((seg_id, seg_max));
                    }
                }
                closed_segs = remaining;
                if removed_any {
                    let _ = sync_parent_dir(&dir);
                }
            }
            if let Some(tx) = ack_tx {
                let _ = tx.send(ok);
            }
        }

        if let Some(tx) = flush_ack {
            if !persist_faulted.load(Ordering::Acquire) {
                if let Some(f) = writer.as_ref() {
                    if f.sync_data().is_err() {
                        persist_faulted.store(true, Ordering::Release);
                    }
                }
            }
            let _ = tx.send(!persist_faulted.load(Ordering::Acquire));
        }

        if shutdown {
            if let Some(f) = writer.take() {
                let _ = f.sync_data();
                drop(f);
                if durable_len == 0 {
                    let _ = fs::remove_file(hot_seg_path(&dir, active_seg_id));
                }
            }
            break;
        }
    }
}

/// Complete coalescing, in-flight retry/merge, and optional `O_APPEND` WAL journal for
/// hot character state mutations (`CharacterWriteQueue` + `Database.js`).
pub struct HotCharacterJournal {
    pending: BTreeMap<i64, HotCharacterDelta>,
    in_flight: BTreeMap<u64, BTreeMap<i64, HotCharacterDelta>>,
    next_flush_id: u64,
    wal: Option<AsyncHotWalWriter>,
    next_wal_seq: u64,
}

impl Default for HotCharacterJournal {
    fn default() -> Self {
        Self::new()
    }
}

impl HotCharacterJournal {
    pub fn new() -> Self {
        Self {
            pending: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            next_flush_id: 1,
            wal: None,
            next_wal_seq: 1,
        }
    }

    pub fn attach_wal(&mut self, dir: &Path, world_token: &str, start_seq: u64) -> io::Result<()> {
        self.detach_wal(None);
        let writer = AsyncHotWalWriter::open(dir, world_token, start_seq)?;
        self.wal = Some(writer);
        self.next_wal_seq = start_seq.saturating_add(1);
        Ok(())
    }

    pub fn detach_wal(&mut self, compact_through_seq: Option<u64>) {
        if let Some(writer) = self.wal.take() {
            if let Some(seq) = compact_through_seq {
                if seq > 0 && !writer.is_faulted() {
                    let _ = writer.compact_through(seq, true);
                }
            }
            writer.shutdown();
        }
    }

    pub fn is_wal_attached(&self) -> bool {
        self.wal.is_some()
    }

    pub fn is_wal_faulted(&self) -> bool {
        self.wal.as_ref().is_some_and(|w| w.is_faulted())
    }

    pub fn durable_seq(&self) -> u64 {
        self.wal.as_ref().map_or(0, |w| w.durable_seq())
    }

    pub fn next_wal_seq(&self) -> u64 {
        self.next_wal_seq
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub fn wal_dirty_count(&self) -> usize {
        self.pending.values().filter(|d| d.wal_dirty).count()
    }

    pub fn has_in_flight(&self, character_id: i64) -> bool {
        self.in_flight
            .values()
            .any(|batch| batch.get(&character_id).is_some_and(|d| !d.is_empty()))
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight
            .values()
            .map(|batch| batch.values().filter(|d| !d.is_empty()).count())
            .sum()
    }

    fn entry_mut(&mut self, character_id: i64) -> Option<&mut HotCharacterDelta> {
        if character_id <= 0 {
            return None;
        }
        Some(
            self.pending
                .entry(character_id)
                .or_insert_with(|| HotCharacterDelta::new(character_id)),
        )
    }

    pub fn record_experience(
        &mut self,
        character_id: i64,
        level: Option<FieldInt>,
        exp: Option<FieldInt>,
        sp: Option<FieldInt>,
    ) {
        if level.is_none() && exp.is_none() && sp.is_none() {
            return;
        }
        let Some(e) = self.entry_mut(character_id) else {
            return;
        };
        let mut any_valid = false;
        if let Some(v) = level {
            e.fields.level = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if let Some(v) = exp {
            e.fields.exp = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if let Some(v) = sp {
            e.fields.sp = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if any_valid {
            e.wal_dirty = true;
        }
    }

    pub fn record_location(
        &mut self,
        character_id: i64,
        loc_x: Option<FieldInt>,
        loc_y: Option<FieldInt>,
        loc_z: Option<FieldInt>,
        head: Option<FieldInt>,
    ) {
        if loc_x.is_none() && loc_y.is_none() && loc_z.is_none() && head.is_none() {
            return;
        }
        let Some(e) = self.entry_mut(character_id) else {
            return;
        };
        let mut any_valid = false;
        if let Some(v) = loc_x {
            e.fields.loc_x = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if let Some(v) = loc_y {
            e.fields.loc_y = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if let Some(v) = loc_z {
            e.fields.loc_z = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if let Some(v) = head {
            e.fields.head = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if any_valid {
            e.wal_dirty = true;
        }
    }

    pub fn record_vitals(
        &mut self,
        character_id: i64,
        hp: Option<FieldFloat>,
        max_hp: Option<FieldFloat>,
        mp: Option<FieldFloat>,
        max_mp: Option<FieldFloat>,
    ) {
        if hp.is_none() && max_hp.is_none() && mp.is_none() && max_mp.is_none() {
            return;
        }
        let Some(e) = self.entry_mut(character_id) else {
            return;
        };
        let mut any_valid = false;
        if let Some(v) = hp {
            e.fields.hp = Some(v);
            any_valid |= matches!(v, FieldFloat::Valid(x) if x.is_finite());
        }
        if let Some(v) = max_hp {
            e.fields.max_hp = Some(v);
            any_valid |= matches!(v, FieldFloat::Valid(x) if x.is_finite());
        }
        if let Some(v) = mp {
            e.fields.mp = Some(v);
            any_valid |= matches!(v, FieldFloat::Valid(x) if x.is_finite());
        }
        if let Some(v) = max_mp {
            e.fields.max_mp = Some(v);
            any_valid |= matches!(v, FieldFloat::Valid(x) if x.is_finite());
        }
        if any_valid {
            e.wal_dirty = true;
        }
    }

    pub fn record_karma(
        &mut self,
        character_id: i64,
        pvp: Option<FieldInt>,
        pk: Option<FieldInt>,
        karma: Option<FieldInt>,
    ) {
        if pvp.is_none() && pk.is_none() && karma.is_none() {
            return;
        }
        let Some(e) = self.entry_mut(character_id) else {
            return;
        };
        let mut any_valid = false;
        if let Some(v) = pvp {
            e.fields.pvp = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if let Some(v) = pk {
            e.fields.pk = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if let Some(v) = karma {
            e.fields.karma = Some(v);
            any_valid |= matches!(v, FieldInt::Valid(_));
        }
        if any_valid {
            e.wal_dirty = true;
        }
    }

    pub fn record_item_amount(&mut self, character_id: i64, item_id: i64, amount: FieldInt) {
        if item_id <= 0 {
            return;
        }
        let Some(e) = self.entry_mut(character_id) else {
            return;
        };
        if !e.items.contains_key(&item_id) && e.items.len() >= MAX_ITEMS_PER_CHARACTER {
            return;
        }
        e.items.insert(item_id, amount);
        if matches!(amount, FieldInt::Valid(_)) {
            e.wal_dirty = true;
        }
    }

    /// Encodes all WAL-dirty valid pending character mutations into one or more binary
    /// `HotWalFrame`s and dispatches them to the background `O_APPEND` writer thread.
    ///
    /// If `wait_durable` is `true`, blocks until `fdatasync` of the final emitted frame
    /// (or an explicit writer flush when nothing was dirty) completes on disk.
    pub fn commit_wal(&mut self, wait_durable: bool) -> io::Result<u64> {
        if self.wal.is_none() {
            return Ok(0);
        }
        if self.wal.as_ref().is_some_and(|w| w.is_faulted()) {
            return Err(io::Error::other("hot wal persistence faulted"));
        }

        let mut last_emitted_seq: Option<u64> = None;
        let mut last_ack_rx: Option<Receiver<u64>> = None;

        loop {
            let mut ops: Vec<HotWalOp> = Vec::new();
            let mut included_chars: Vec<i64> = Vec::new();
            let mut hit_frame_cap = false;

            for (&char_id, delta) in &self.pending {
                if !delta.wal_dirty {
                    continue;
                }
                let mask = delta.fields.valid_mask();
                let valid_item_count = delta
                    .items
                    .values()
                    .filter(|v| matches!(v, FieldInt::Valid(_)))
                    .count();
                let ops_needed = usize::from(mask != 0) + valid_item_count;
                if ops_needed == 0 {
                    included_chars.push(char_id);
                    continue;
                }
                if ops.len().saturating_add(ops_needed) > MAX_HOT_OPS_PER_FRAME {
                    hit_frame_cap = true;
                    break;
                }
                if mask != 0 {
                    ops.push(HotWalOp::CharacterPatch {
                        character_id: char_id,
                        fields: Box::new(delta.fields.clone()),
                    });
                }
                for (&item_id, &val) in &delta.items {
                    if let FieldInt::Valid(amount) = val {
                        ops.push(HotWalOp::ItemAmount {
                            character_id: char_id,
                            item_id,
                            amount,
                        });
                    }
                }
                included_chars.push(char_id);
            }

            if ops.is_empty() {
                for id in included_chars {
                    if let Some(d) = self.pending.get_mut(&id) {
                        d.wal_dirty = false;
                    }
                }
                break;
            }

            let seq = self.next_wal_seq;
            let frame = HotWalFrame { seq, ops };
            let encoded = encode_hot_wal_frame(&frame)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            let need_ack = wait_durable && !hit_frame_cap;
            let writer = self.wal.as_ref().expect("wal presence checked above");
            let ack_rx = writer.enqueue_frame(seq, encoded, need_ack)?;

            self.next_wal_seq = seq.saturating_add(1);
            for id in included_chars {
                if let Some(d) = self.pending.get_mut(&id) {
                    d.wal_dirty = false;
                    d.note_wal_seq(seq);
                }
            }
            last_emitted_seq = Some(seq);
            last_ack_rx = ack_rx;

            if !hit_frame_cap {
                break;
            }
        }

        if let Some(seq) = last_emitted_seq {
            if let Some(rx) = last_ack_rx {
                rx.recv()
                    .map_err(|_| io::Error::other("hot wal commit failed or writer closed"))?;
            }
            return Ok(seq);
        }

        let writer = self.wal.as_ref().expect("wal presence checked above");
        if wait_durable && !writer.flush()? {
            return Err(io::Error::other("hot wal persistence faulted"));
        }
        Ok(writer.durable_seq())
    }

    pub fn compact_wal(&self, through_seq: u64, wait: bool) -> io::Result<bool> {
        if through_seq == 0 {
            return Ok(true);
        }
        let Some(writer) = self.wal.as_ref() else {
            return Ok(true);
        };
        writer.compact_through(through_seq, wait)
    }

    pub fn flush_wal(&self) -> io::Result<bool> {
        let Some(writer) = self.wal.as_ref() else {
            return Ok(true);
        };
        writer.flush()
    }

    /// Moves a single character's pending delta into a tracked in-flight flush batch.
    pub fn take_character(&mut self, character_id: i64) -> Option<(u64, HotCharacterDelta)> {
        let mut delta = self.pending.remove(&character_id)?;
        if delta.is_empty() {
            return None;
        }
        delta.wal_dirty = false;
        let flush_id = self.next_flush_id;
        self.next_flush_id = self.next_flush_id.saturating_add(1);
        let mut batch = BTreeMap::new();
        batch.insert(character_id, delta.clone());
        self.in_flight.insert(flush_id, batch);
        Some((flush_id, delta))
    }

    /// Moves all pending character deltas into a single tracked in-flight flush batch.
    pub fn take_all(&mut self) -> Option<(u64, Vec<HotCharacterDelta>)> {
        let mut batch = BTreeMap::new();
        let mut out = Vec::with_capacity(self.pending.len());
        let old = std::mem::take(&mut self.pending);
        for (id, mut delta) in old {
            if delta.is_empty() {
                continue;
            }
            delta.wal_dirty = false;
            batch.insert(id, delta.clone());
            out.push(delta);
        }
        if out.is_empty() {
            return None;
        }
        let flush_id = self.next_flush_id;
        self.next_flush_id = self.next_flush_id.saturating_add(1);
        self.in_flight.insert(flush_id, batch);
        Some((flush_id, out))
    }

    /// Synchronously drains all in-flight and pending state for `character_id` inside a
    /// relational SQLite job (`applyJobCharacterWrites` / `applyInJob`).
    /// Clears the drained fields from any waiting in-flight batch so the later flush will not
    /// overwrite newer transactional writes with older values.
    pub fn take_for_job(&mut self, character_id: i64) -> Option<HotCharacterDelta> {
        let mut merged = HotCharacterDelta::new(character_id);
        let mut found = false;

        for batch in self.in_flight.values_mut() {
            if let Some(waiting) = batch.get_mut(&character_id) {
                if !waiting.is_empty() {
                    merged.merge_newer_over(waiting);
                    waiting.fields.clear();
                    waiting.items.clear();
                    waiting.first_wal_seq = 0;
                    waiting.last_wal_seq = 0;
                    waiting.wal_dirty = false;
                    found = true;
                }
            }
        }
        if let Some(pending) = self.pending.remove(&character_id) {
            if !pending.is_empty() {
                merged.merge_newer_over(&pending);
                found = true;
            }
        }
        merged.wal_dirty = false;
        if found && !merged.is_empty() {
            Some(merged)
        } else {
            None
        }
    }

    /// Re-stages a failed `take_for_job` snapshot under any newer in-flight or pending writes.
    /// Returns `true` if the snapshot landed in `pending` (caller should schedule a retry flush).
    pub fn restore_delta(&mut self, mut delta: HotCharacterDelta) -> bool {
        if delta.is_empty() {
            return false;
        }
        let id = delta.character_id;
        // Absorb under the EARLIEST in-flight batch owning this character so sequential
        // flushes commit older mutations before newer ones (preserving WAL LSN ordering).
        if let Some(later) = self
            .in_flight
            .values_mut()
            .find_map(|batch| batch.get_mut(&id).filter(|d| !d.is_empty()))
        {
            later.merge_older_under(&delta);
            return false;
        }
        delta.wal_dirty = delta.fields.valid_mask() != 0
            || delta
                .items
                .values()
                .any(|v| matches!(v, FieldInt::Valid(_)));
        match self.pending.get_mut(&id) {
            Some(existing) => existing.merge_older_under(&delta),
            None => {
                self.pending.insert(id, delta);
            }
        }
        true
    }

    /// Computes the highest `global_wal_seq` that `flush_id` can safely commit into
    /// `world_meta.persistWalSeq` inside its SQLite transaction without skipping any older
    /// unprojected WAL entry still held in `pending` or another `in_flight` batch.
    pub fn safe_global_seq_for_flush(&self, flush_id: u64) -> u64 {
        let Some(batch) = self.in_flight.get(&flush_id) else {
            return 0;
        };
        let batch_max = batch.values().map(|d| d.last_wal_seq).max().unwrap_or(0);
        if batch_max == 0 {
            return 0;
        }
        let mut min_other = u64::MAX;
        for (&other_id, other_batch) in &self.in_flight {
            if other_id == flush_id {
                continue;
            }
            for d in other_batch.values() {
                if !d.is_empty() && d.first_wal_seq > 0 {
                    min_other = min_other.min(d.first_wal_seq);
                }
            }
        }
        for d in self.pending.values() {
            if !d.is_empty() && d.first_wal_seq > 0 {
                min_other = min_other.min(d.first_wal_seq);
            }
        }
        if min_other == u64::MAX {
            batch_max
        } else {
            batch_max.min(min_other.saturating_sub(1))
        }
    }

    /// Reads the live current state of `flush_id` (reflecting any fields absorbed from earlier
    /// failed retries or cleared by `take_for_job`).
    pub fn snapshot_flush(&self, flush_id: u64) -> Vec<HotCharacterDelta> {
        let Some(batch) = self.in_flight.get(&flush_id) else {
            return Vec::new();
        };
        batch
            .values()
            .filter(|d| !d.is_empty())
            .cloned()
            .collect()
    }

    /// Completes a tracked in-flight flush batch:
    /// - Entries in `retry_ids` are merged under any newer in-flight batch (or back into `pending`).
    /// - Entries not in `retry_ids` (succeeded or dropped as value faults) are removed.
    ///
    /// Returns `true` if any retried entry landed in `pending` (caller should schedule retry).
    pub fn finish_flush(&mut self, flush_id: u64, retry_ids: &[i64]) -> bool {
        let Some(mut batch) = self.in_flight.remove(&flush_id) else {
            return false;
        };
        let mut requeued = false;
        for &id in retry_ids {
            let Some(mut delta) = batch.remove(&id) else {
                continue;
            };
            if delta.is_empty() {
                continue;
            }
            // Absorb under the EARLIEST subsequent in-flight batch (`other_id > flush_id`)
            // so intermediate flushes cannot advance per-character watermarks past `delta`.
            let absorbed = self
                .in_flight
                .range_mut((flush_id.saturating_add(1))..)
                .find_map(|(_, b)| b.get_mut(&id).filter(|d| !d.is_empty()));
            if let Some(later) = absorbed {
                later.merge_older_under(&delta);
                continue;
            }
            delta.wal_dirty = delta.fields.valid_mask() != 0
                || delta
                    .items
                    .values()
                    .any(|v| matches!(v, FieldInt::Valid(_)));
            match self.pending.get_mut(&id) {
                Some(existing) => existing.merge_older_under(&delta),
                None => {
                    self.pending.insert(id, delta);
                }
            }
            requeued = true;
        }
        requeued
    }

    /// Atomically drains ALL in-flight (oldest to newest) and pending deltas for graceful
    /// `Database.close()`, clearing `in_flight` and `pending` so no stale queued flush can
    /// overwrite or run out of order. Returns `(coalesced_deltas, max_wal_seq)`.
    pub fn drain_all_for_close(&mut self) -> (Vec<HotCharacterDelta>, u64) {
        let mut merged: BTreeMap<i64, HotCharacterDelta> = BTreeMap::new();
        let in_flight = std::mem::take(&mut self.in_flight);
        for (_, batch) in in_flight {
            for (id, delta) in batch {
                if delta.is_empty() {
                    continue;
                }
                merged
                    .entry(id)
                    .and_modify(|cur| cur.merge_newer_over(&delta))
                    .or_insert(delta);
            }
        }
        let pending = std::mem::take(&mut self.pending);
        for (id, delta) in pending {
            if delta.is_empty() {
                continue;
            }
            merged
                .entry(id)
                .and_modify(|cur| cur.merge_newer_over(&delta))
                .or_insert(delta);
        }
        let mut max_seq = 0u64;
        let mut out = Vec::with_capacity(merged.len());
        for (_, mut delta) in merged {
            delta.wal_dirty = false;
            max_seq = max_seq.max(delta.last_wal_seq);
            out.push(delta);
        }
        (out, max_seq)
    }

    /// Clears all pending and in-flight entries (for DB close/re-init resets).
    pub fn clear_pending(&mut self) {
        self.pending.clear();
        self.in_flight.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "l2_persist_hot_wal_{tag}_{}_{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn frame_roundtrip_and_torn_tail_trimming() {
        let fields = HotCharacterFields {
            level: Some(FieldInt::Valid(52)),
            exp: Some(FieldInt::Valid(123_456_789_012)),
            sp: Some(FieldInt::Valid(9_876_543)),
            hp: Some(FieldFloat::Valid(1850.5)),
            max_hp: Some(FieldFloat::Valid(2000.0)),
            loc_x: Some(FieldInt::Valid(83400)),
            loc_y: Some(FieldInt::Valid(147943)),
            loc_z: Some(FieldInt::Valid(-3404)),
            head: Some(FieldInt::Valid(-1)),
            karma: Some(FieldInt::Valid(240)),
            ..Default::default()
        };

        let f1 = HotWalFrame {
            seq: 1,
            ops: vec![
                HotWalOp::CharacterPatch {
                    character_id: 42,
                    fields: Box::new(fields),
                },
                HotWalOp::ItemAmount {
                    character_id: 42,
                    item_id: 9001,
                    amount: 500_000,
                },
            ],
        };
        let f2 = HotWalFrame {
            seq: 2,
            ops: vec![HotWalOp::ItemAmount {
                character_id: 42,
                item_id: 9001,
                amount: 0,
            }],
        };

        let b1 = encode_hot_wal_frame(&f1).unwrap();
        let b2 = encode_hot_wal_frame(&f2).unwrap();
        let mut stream = Vec::new();
        stream.extend_from_slice(&b1);
        stream.extend_from_slice(&b2);
        // Append a torn partial tail.
        stream.extend_from_slice(&b1[..b1.len() / 2]);

        let (parsed, valid_len, had_torn) = parse_hot_wal_stream(&stream);
        assert!(had_torn);
        assert_eq!(valid_len, b1.len() + b2.len());
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], f1);
        assert_eq!(parsed[1], f2);
    }

    #[test]
    fn wal_recovery_respects_per_character_watermarks_and_no_dupe() {
        let dir = unique_test_dir("watermarks");
        let token = "world-token-uuid-1";
        let mut journal = HotCharacterJournal::new();
        journal.attach_wal(&dir, token, 0).unwrap();

        // seq=1: char 42 gains item 100 = 10, char 43 moves
        journal.record_item_amount(42, 100, FieldInt::Valid(10));
        journal.record_location(
            43,
            Some(FieldInt::Valid(100)),
            Some(FieldInt::Valid(200)),
            Some(FieldInt::Valid(-3000)),
            Some(FieldInt::Valid(5)),
        );
        let seq1 = journal.commit_wal(true).unwrap();
        assert_eq!(seq1, 1);

        // Simulate char 42 flushed via withCharacterFlush (watermark 42 -> 1), then shop spent
        // item 100 down to 2 in SQLite, while global projected seq is still 0.
        // Then seq=2: char 43 gains exp, char 42 gains hp.
        let (fid42, d42) = journal.take_character(42).unwrap();
        assert_eq!(d42.last_wal_seq, 1);
        assert!(!journal.finish_flush(fid42, &[]));

        journal.record_experience(
            43,
            Some(FieldInt::Valid(25)),
            Some(FieldInt::Valid(500_000)),
            Some(FieldInt::Valid(10_000)),
        );
        journal.record_vitals(
            42,
            Some(FieldFloat::Valid(999.5)),
            Some(FieldFloat::Valid(1000.0)),
            None,
            None,
        );
        let seq2 = journal.commit_wal(true).unwrap();
        assert_eq!(seq2, 2);

        // Simulate abrupt crash without flushing SQLite (globalSeq=0, char 42 watermark=1).
        drop(journal);

        let mut char_wm = HashMap::new();
        char_wm.insert(42, 1);
        let report = recover_hot_wal_dir(&dir, token, 0, &char_wm).unwrap();
        assert_eq!(report.max_seq, 2);
        assert!(!report.token_mismatch);
        assert_eq!(report.deltas.len(), 2);

        let r42 = report.deltas.iter().find(|d| d.character_id == 42).unwrap();
        // seq=1 item 100=10 MUST NOT replay (would dupe after shop spent it)!
        assert!(r42.items.is_empty());
        // seq=2 vitals MUST replay!
        assert_eq!(r42.fields.hp, Some(FieldFloat::Valid(999.5)));

        let r43 = report.deltas.iter().find(|d| d.character_id == 43).unwrap();
        // Both seq=1 location and seq=2 experience MUST replay!
        assert_eq!(r43.fields.loc_x, Some(FieldInt::Valid(100)));
        assert_eq!(r43.fields.level, Some(FieldInt::Valid(25)));
        assert_eq!(r43.fields.exp, Some(FieldInt::Valid(500_000)));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn world_token_mismatch_purges_stale_wal() {
        let dir = unique_test_dir("token_fence");
        let mut journal = HotCharacterJournal::new();
        journal.attach_wal(&dir, "old-world", 0).unwrap();
        journal.record_experience(
            7,
            Some(FieldInt::Valid(40)),
            Some(FieldInt::Valid(999)),
            Some(FieldInt::Valid(10)),
        );
        journal.commit_wal(true).unwrap();
        journal.detach_wal(None);

        let report = recover_hot_wal_dir(&dir, "restored-world", 0, &HashMap::new()).unwrap();
        assert!(report.token_mismatch);
        assert!(report.deltas.is_empty());
        assert_eq!(
            read_world_token(&dir).unwrap().as_deref(),
            Some("restored-world")
        );
        assert!(list_sorted_hot_segments(&dir).unwrap().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_null_stays_in_memory_and_never_enters_wal() {
        let dir = unique_test_dir("null_guard");
        let mut journal = HotCharacterJournal::new();
        journal.attach_wal(&dir, "tok-null", 0).unwrap();
        journal.record_vitals(
            61,
            Some(FieldFloat::InvalidNull),
            Some(FieldFloat::Valid(20.0)),
            Some(FieldFloat::Valid(30.0)),
            Some(FieldFloat::Valid(40.0)),
        );
        let seq = journal.commit_wal(true).unwrap();
        assert_eq!(seq, 1);

        // In-memory flush still sees InvalidNull for hp so SQLite valueFault drops it cleanly.
        let (fid, delta) = journal.take_character(61).unwrap();
        assert_eq!(delta.fields.hp, Some(FieldFloat::InvalidNull));
        assert_eq!(delta.fields.max_hp, Some(FieldFloat::Valid(20.0)));
        journal.finish_flush(fid, &[]);
        journal.detach_wal(None);

        // Recovered WAL frame has only finite valid fields (hp omitted, never poisoned).
        let report = recover_hot_wal_dir(&dir, "tok-null", 0, &HashMap::new()).unwrap();
        assert_eq!(report.deltas.len(), 1);
        assert_eq!(report.deltas[0].fields.hp, None);
        assert_eq!(report.deltas[0].fields.max_hp, Some(FieldFloat::Valid(20.0)));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_global_seq_blocks_advancing_past_failed_earlier_char() {
        let dir = unique_test_dir("safe_global");
        let mut journal = HotCharacterJournal::new();
        journal.attach_wal(&dir, "tok-lsn", 0).unwrap();

        journal.record_karma(1, Some(FieldInt::Valid(1)), None, None);
        assert_eq!(journal.commit_wal(true).unwrap(), 1);
        let (fid1, _) = journal.take_character(1).unwrap();

        journal.record_karma(2, Some(FieldInt::Valid(2)), None, None);
        assert_eq!(journal.commit_wal(true).unwrap(), 2);
        let (fid2, _) = journal.take_character(2).unwrap();

        // While char 1 (first_wal_seq=1) is still in_flight, char 2's flush CANNOT advance
        // global seq past 0!
        assert_eq!(journal.safe_global_seq_for_flush(fid2), 0);

        // Char 1 fails and restores to pending (still first_wal_seq=1) -> STILL 0!
        assert!(journal.finish_flush(fid1, &[1]));
        assert_eq!(journal.safe_global_seq_for_flush(fid2), 0);
        assert!(!journal.finish_flush(fid2, &[]));

        // Now char 1 retries and is the only remaining entry -> safe_global_seq = 1!
        let (fid1_retry, _) = journal.take_character(1).unwrap();
        assert_eq!(journal.safe_global_seq_for_flush(fid1_retry), 1);
        assert!(!journal.finish_flush(fid1_retry, &[]));

        // Compaction removes old segments cleanly once projected.
        assert!(journal.compact_wal(2, true).unwrap());
        journal.detach_wal(Some(2));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn retry_absorbs_under_newer_in_flight_batch() {
        let mut journal = HotCharacterJournal::new();
        journal.record_location(
            54,
            Some(FieldInt::Valid(1)),
            Some(FieldInt::Valid(1)),
            Some(FieldInt::Valid(1)),
            Some(FieldInt::Valid(1)),
        );
        journal.record_karma(
            54,
            Some(FieldInt::Valid(1)),
            Some(FieldInt::Valid(0)),
            Some(FieldInt::Valid(0)),
        );
        let (fid1, _) = journal.take_all().unwrap();

        journal.record_location(
            54,
            Some(FieldInt::Valid(5)),
            Some(FieldInt::Valid(5)),
            Some(FieldInt::Valid(5)),
            Some(FieldInt::Valid(5)),
        );
        let (fid2, _) = journal.take_character(54).unwrap();

        // fid1 fails -> absorbed under fid2, pending stays empty!
        let requeued = journal.finish_flush(fid1, &[54]);
        assert!(!requeued);
        assert_eq!(journal.pending_count(), 0);

        let snap2 = journal.snapshot_flush(fid2);
        assert_eq!(snap2.len(), 1);
        assert_eq!(snap2[0].fields.loc_x, Some(FieldInt::Valid(5)));
        assert_eq!(snap2[0].fields.pvp, Some(FieldInt::Valid(1)));
    }

    #[test]
    fn failed_flush_absorbs_into_earliest_subsequent_in_flight_batch() {
        let mut journal = HotCharacterJournal::new();
        journal.record_item_amount(1, 101, FieldInt::Valid(500));
        let (fid1, _) = journal.take_character(1).unwrap();

        journal.record_location(1, Some(FieldInt::Valid(10)), None, None, None);
        let (fid2, _) = journal.take_character(1).unwrap();

        journal.record_location(1, Some(FieldInt::Valid(20)), None, None, None);
        let (fid3, _) = journal.take_character(1).unwrap();

        // Failing fid1 MUST absorb into fid2 (earliest subsequent batch), NOT fid3!
        assert!(!journal.finish_flush(fid1, &[1]));

        let snap2 = journal.snapshot_flush(fid2);
        assert_eq!(snap2.len(), 1);
        assert_eq!(snap2[0].items.get(&101), Some(&FieldInt::Valid(500)));
        assert_eq!(snap2[0].fields.loc_x, Some(FieldInt::Valid(10)));

        let snap3 = journal.snapshot_flush(fid3);
        assert_eq!(snap3.len(), 1);
        assert!(snap3[0].items.is_empty());
        assert_eq!(snap3[0].fields.loc_x, Some(FieldInt::Valid(20)));
    }

    #[test]
    fn drain_all_for_close_merges_in_flight_and_pending_in_order() {
        let mut journal = HotCharacterJournal::new();
        journal.record_karma(1, Some(FieldInt::Valid(5)), None, None);
        journal.record_location(1, Some(FieldInt::Valid(10)), None, None, None);
        let (_fid1, _) = journal.take_character(1).unwrap();

        journal.record_location(1, Some(FieldInt::Valid(99)), None, None, None);
        journal.record_experience(2, Some(FieldInt::Valid(40)), None, None);

        assert_eq!(journal.in_flight_count(), 1);
        assert_eq!(journal.pending_count(), 2);

        let (deltas, _max_seq) = journal.drain_all_for_close();
        assert_eq!(journal.in_flight_count(), 0);
        assert_eq!(journal.pending_count(), 0);
        assert_eq!(deltas.len(), 2);

        let d1 = deltas.iter().find(|d| d.character_id == 1).unwrap();
        assert_eq!(d1.fields.pvp, Some(FieldInt::Valid(5)));
        assert_eq!(d1.fields.loc_x, Some(FieldInt::Valid(99)));
        let d2 = deltas.iter().find(|d| d.character_id == 2).unwrap();
        assert_eq!(d2.fields.level, Some(FieldInt::Valid(40)));
    }

    #[test]
    fn corrupt_closed_earlier_segment_is_rejected_not_truncated() {
        let dir = unique_test_dir("corrupt_closed_seg");
        write_world_token(&dir, "tok-corrupt").unwrap();
        let f1 = encode_hot_wal_frame(&HotWalFrame {
            seq: 1,
            ops: vec![HotWalOp::ItemAmount {
                character_id: 1,
                item_id: 10,
                amount: 5,
            }],
        })
        .unwrap();
        let f2 = encode_hot_wal_frame(&HotWalFrame {
            seq: 2,
            ops: vec![HotWalOp::ItemAmount {
                character_id: 1,
                item_id: 10,
                amount: 6,
            }],
        })
        .unwrap();
        let mut seg1 = f1;
        seg1.extend_from_slice(b"CORRUPT_MID_LOG");
        fs::write(hot_seg_path(&dir, 1), &seg1).unwrap();
        fs::write(hot_seg_path(&dir, 2), &f2).unwrap();

        let err = recover_hot_wal_dir(&dir, "tok-corrupt", 0, &HashMap::new()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("hot_wal_corrupt_closed_segment"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_phantom_empty_deltas_and_zero_empty_segments_on_clean_close() {
        let dir = unique_test_dir("lazy_seg");
        let mut journal = HotCharacterJournal::new();
        journal.record_experience(1, None, None, None);
        journal.record_location(1, None, None, None, None);
        journal.record_vitals(1, None, None, None, None);
        journal.record_karma(1, None, None, None);
        assert_eq!(journal.pending_count(), 0);

        journal.attach_wal(&dir, "tok-lazy", 0).unwrap();
        journal.detach_wal(None);
        assert!(list_sorted_hot_segments(&dir).unwrap().is_empty());

        journal.attach_wal(&dir, "tok-lazy", 0).unwrap();
        journal.record_karma(1, Some(FieldInt::Valid(3)), None, None);
        let seq = journal.commit_wal(true).unwrap();
        assert_eq!(seq, 1);
        journal.detach_wal(Some(seq));
        assert!(list_sorted_hot_segments(&dir).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
