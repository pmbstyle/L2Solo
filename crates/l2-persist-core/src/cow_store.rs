use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crate::codec::{
    apply_wal_op, decode_bot_chunk, encode_bot_chunk, encode_wal_frame, parse_wal_stream,
    BotChunk, BotPersistRecord, WalBatch, WalOp,
};
use crate::crc32::{crc32_hash, Crc32Hasher};

pub const STREAM_SNAP_MAGIC: [u8; 4] = *b"L2SC";
pub const STREAM_SNAP_END: [u8; 4] = *b"END2";
pub const SCHEMA_V2: u32 = 2;
pub const CHUNK_SIZE: usize = 256;
pub const MAX_STREAM_CHUNKS: usize = 4096; // up to 1,048,576 bots
pub const MAX_STREAM_BOTS: u32 = (MAX_STREAM_CHUNKS * CHUNK_SIZE) as u32;
pub const MAX_CHUNK_BYTES: usize = 4 * 1024 * 1024;

const NO_BASE_SNAP: u64 = u64::MAX;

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

/// Chunked Copy-on-Write world persistence mirror owned by the simulation loop.
///
/// - `capture_full_cow(&self)` clones ONLY `Vec<Arc<BotChunk>>` (~1 us, 0 bot bytes copied).
/// - `capture_dirty_cow(&self)` is strictly **cumulative** against the current base snapshot:
///   it does NOT clear `dirty_since_base`, so overwriting `world_v2.delta` never drops chunks
///   dirtied by earlier deltas. Call `clear_dirty_after_full()` only after a full snapshot
///   is accepted by the writer.
pub struct ChunkedCowState {
    pub bot_count: usize,
    pub chunks: Vec<Arc<BotChunk>>,
    pub dirty_since_base: Vec<bool>,
}

impl ChunkedCowState {
    pub fn from_bots(bots: Vec<BotPersistRecord>) -> Self {
        let bot_count = bots.len();
        let mut chunks = Vec::with_capacity(bot_count.div_ceil(CHUNK_SIZE));
        for (cid, slice) in bots.chunks(CHUNK_SIZE).enumerate() {
            chunks.push(Arc::new(BotChunk {
                chunk_id: cid as u32,
                bots: slice.to_vec(),
            }));
        }
        let n_chunks = chunks.len();
        Self {
            bot_count,
            chunks,
            dirty_since_base: vec![false; n_chunks],
        }
    }

    pub fn capture_full_cow(&self) -> Vec<Arc<BotChunk>> {
        self.chunks.clone()
    }

    pub fn clear_dirty_after_full(&mut self) {
        self.dirty_since_base.fill(false);
    }

    pub fn capture_dirty_cow(&self) -> Vec<Arc<BotChunk>> {
        let mut out = Vec::new();
        for (cid, &dirty) in self.dirty_since_base.iter().enumerate() {
            if dirty {
                out.push(Arc::clone(&self.chunks[cid]));
            }
        }
        out
    }

    pub fn dirty_chunk_count(&self) -> usize {
        self.dirty_since_base.iter().filter(|&&d| d).count()
    }

    pub fn get(&self, bot_id: usize) -> Option<&BotPersistRecord> {
        let cid = bot_id / CHUNK_SIZE;
        let off = bot_id % CHUNK_SIZE;
        self.chunks.get(cid)?.bots.get(off)
    }

    pub fn total_adena(&self) -> u128 {
        let mut sum = 0u128;
        for chunk in &self.chunks {
            for b in &chunk.bots {
                sum += b.adena as u128;
            }
        }
        sum
    }

    /// Applies one `WalOp` directly to the Copy-on-Write chunks (copying ONLY affected
    /// 256-bot chunks) and marks those chunks dirty. Returns `false` if invalid/rejected.
    pub fn apply_op(&mut self, op: &WalOp) -> bool {
        match *op {
            WalOp::TransferAdena {
                from_bot_id,
                to_bot_id,
                amount,
            } => {
                let from_id = from_bot_id as usize;
                let to_id = to_bot_id as usize;
                if from_id == to_id || from_id >= self.bot_count || to_id >= self.bot_count {
                    return false;
                }
                let Some(from_rec) = self.get(from_id) else {
                    return false;
                };
                let Some(to_rec) = self.get(to_id) else {
                    return false;
                };
                let Some(l2_economy_verified::WalletPair {
                    from_adena: next_from,
                    to_adena: next_to,
                }) = l2_economy_verified::transfer_adena(from_rec.adena, to_rec.adena, amount)
                else {
                    return false;
                };
                if next_from > 0
                    && !from_rec
                        .inventory
                        .iter()
                        .any(|&(id, _)| id == crate::codec::ADENA_ITEM_ID)
                    && from_rec.inventory.len() >= crate::codec::MAX_INVENTORY_SLOTS
                {
                    return false;
                }
                if next_to > 0
                    && !to_rec
                        .inventory
                        .iter()
                        .any(|&(id, _)| id == crate::codec::ADENA_ITEM_ID)
                    && to_rec.inventory.len() >= crate::codec::MAX_INVENTORY_SLOTS
                {
                    return false;
                }
                let f_cid = from_id / CHUNK_SIZE;
                {
                    let fc = Arc::make_mut(&mut self.chunks[f_cid]);
                    let fb = &mut fc.bots[from_id % CHUNK_SIZE];
                    if !fb.set_item(crate::codec::ADENA_ITEM_ID, next_from) {
                        return false;
                    }
                    fb.revision = fb.revision.saturating_add(1);
                }
                self.dirty_since_base[f_cid] = true;

                let t_cid = to_id / CHUNK_SIZE;
                {
                    let tc = Arc::make_mut(&mut self.chunks[t_cid]);
                    let tb = &mut tc.bots[to_id % CHUNK_SIZE];
                    let _ = tb.set_item(crate::codec::ADENA_ITEM_ID, next_to);
                    tb.revision = tb.revision.saturating_add(1);
                }
                self.dirty_since_base[t_cid] = true;
                true
            }
            WalOp::UpdateVitals {
                bot_id,
                hp,
                mp,
                x,
                y,
                z,
                deaths,
                spot_id,
            } => {
                if !hp.is_finite() || !mp.is_finite() || hp < 0.0 || mp < 0.0 {
                    return false;
                }
                let id = bot_id as usize;
                if id >= self.bot_count {
                    return false;
                }
                let cid = id / CHUNK_SIZE;
                let chunk = Arc::make_mut(&mut self.chunks[cid]);
                let b = &mut chunk.bots[id % CHUNK_SIZE];
                b.hp = hp;
                b.mp = mp;
                b.x = x;
                b.y = y;
                b.z = z;
                b.deaths = deaths;
                b.spot_id = spot_id;
                b.revision = b.revision.saturating_add(1);
                self.dirty_since_base[cid] = true;
                true
            }
            WalOp::SetProgress {
                bot_id,
                class_id,
                level,
                exp,
                sp,
            } => {
                let id = bot_id as usize;
                if id >= self.bot_count {
                    return false;
                }
                let cid = id / CHUNK_SIZE;
                let chunk = Arc::make_mut(&mut self.chunks[cid]);
                let b = &mut chunk.bots[id % CHUNK_SIZE];
                b.class_id = class_id;
                b.level = level;
                b.exp = exp;
                b.sp = sp;
                b.revision = b.revision.saturating_add(1);
                self.dirty_since_base[cid] = true;
                true
            }
            WalOp::SetItem {
                bot_id,
                item_id,
                count,
            } => {
                let id = bot_id as usize;
                if id >= self.bot_count {
                    return false;
                }
                let cid = id / CHUNK_SIZE;
                let chunk = Arc::make_mut(&mut self.chunks[cid]);
                let b = &mut chunk.bots[id % CHUNK_SIZE];
                if !b.set_item(item_id, count) {
                    return false;
                }
                b.revision = b.revision.saturating_add(1);
                self.dirty_since_base[cid] = true;
                true
            }
        }
    }
}

struct CrcWriter<W: Write> {
    inner: W,
    hasher: Crc32Hasher,
    bytes_written: usize,
}

impl<W: Write> CrcWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Crc32Hasher::new(),
            bytes_written: 0,
        }
    }

    fn finish_with_trailer(mut self) -> io::Result<(W, usize)> {
        let crc = self.hasher.finalize();
        self.inner.write_all(&STREAM_SNAP_END)?;
        self.inner.write_all(&crc.to_le_bytes())?;
        self.inner.flush()?;
        Ok((self.inner, self.bytes_written.saturating_add(8)))
    }
}

impl<W: Write> Write for CrcWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.bytes_written = self.bytes_written.saturating_add(n);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn temp_path_for(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

fn validate_streaming_snapshot_header(
    total_bots: u32,
    is_delta: bool,
    chunks: &[Arc<BotChunk>],
) -> io::Result<()> {
    if total_bots == 0 || total_bots > MAX_STREAM_BOTS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "total_bots out of range",
        ));
    }
    if is_delta && chunks.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to write empty delta snapshot",
        ));
    }
    Ok(())
}

fn write_streaming_snapshot_v2_into<W: Write>(
    writer: W,
    snapshot_seq: u64,
    base_seq: u64,
    total_bots: u32,
    is_delta: bool,
    chunks: &[Arc<BotChunk>],
) -> io::Result<(W, usize)> {
    validate_streaming_snapshot_header(total_bots, is_delta, chunks)?;
    let mut chunk_buf = Vec::with_capacity(32 * 1024);
    let mut cw = CrcWriter::new(writer);
    cw.write_all(&STREAM_SNAP_MAGIC)?;
    cw.write_all(&SCHEMA_V2.to_le_bytes())?;
    cw.write_all(&[if is_delta { 1 } else { 0 }, 0, 0, 0])?;
    cw.write_all(&snapshot_seq.to_le_bytes())?;
    cw.write_all(&base_seq.to_le_bytes())?;
    cw.write_all(&total_bots.to_le_bytes())?;
    cw.write_all(&(chunks.len() as u32).to_le_bytes())?;

    for chunk in chunks {
        chunk_buf.clear();
        encode_bot_chunk(chunk.as_ref(), &mut chunk_buf)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if chunk_buf.is_empty() || chunk_buf.len() > MAX_CHUNK_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "encoded chunk size out of bounds",
            ));
        }
        cw.write_all(&(chunk_buf.len() as u32).to_le_bytes())?;
        cw.write_all(&chunk_buf)?;
    }
    cw.finish_with_trailer()
}

/// Pure in-memory streaming V2 snapshot encoder (identical byte layout & CRC32 trailer
/// to `write_streaming_snapshot_v2`, with zero disk I/O).
pub fn encode_streaming_snapshot_v2_bytes(
    snapshot_seq: u64,
    base_seq: u64,
    total_bots: u32,
    is_delta: bool,
    chunks: &[Arc<BotChunk>],
) -> io::Result<Vec<u8>> {
    let (buf, _) = write_streaming_snapshot_v2_into(
        Vec::new(),
        snapshot_seq,
        base_seq,
        total_bots,
        is_delta,
        chunks,
    )?;
    Ok(buf)
}

/// Streams chunk-by-chunk binary snapshot directly to a temp file + IEEE CRC32 trailer
/// + `sync_all()` + atomic `rename` + parent dir sync.
pub fn write_streaming_snapshot_v2(
    target_path: &Path,
    snapshot_seq: u64,
    base_seq: u64,
    total_bots: u32,
    is_delta: bool,
    chunks: &[Arc<BotChunk>],
) -> io::Result<usize> {
    validate_streaming_snapshot_header(total_bots, is_delta, chunks)?;
    let tmp_path = temp_path_for(target_path);
    let total_bytes = {
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp_path)?;
        let (buf_writer, total_bytes) = write_streaming_snapshot_v2_into(
            BufWriter::with_capacity(64 * 1024, file),
            snapshot_seq,
            base_seq,
            total_bots,
            is_delta,
            chunks,
        )?;
        let file = buf_writer
            .into_inner()
            .map_err(|e| e.into_error())?;
        file.sync_all()?;
        total_bytes
    };
    fs::rename(&tmp_path, target_path)?;
    if let Some(parent) = target_path.parent() {
        sync_parent_dir(parent)?;
    }
    Ok(total_bytes)
}

#[derive(Debug)]
pub struct DecodedStreamSnap {
    pub schema_version: u32,
    pub is_delta: bool,
    pub snapshot_seq: u64,
    pub base_seq: u64,
    pub total_bots: u32,
    pub chunks: Vec<BotChunk>,
}

/// Validates IEEE CRC32 trailer BEFORE decoding any chunk, enforcing strict bounds.
pub fn decode_streaming_snapshot_v2(data: &[u8]) -> Result<DecodedStreamSnap, &'static str> {
    if data.len() < 36 + 8 {
        return Err("stream_snap_too_short");
    }
    if data[0..4] != STREAM_SNAP_MAGIC {
        return Err("stream_snap_bad_magic");
    }
    let body_end = data.len() - 8;
    if data[body_end..body_end + 4] != STREAM_SNAP_END {
        return Err("stream_snap_missing_trailer");
    }
    let expected_crc = u32::from_le_bytes(data[body_end + 4..].try_into().unwrap());
    if crc32_hash(&data[..body_end]) != expected_crc {
        return Err("stream_snap_crc_mismatch");
    }

    let schema_version = u32::from_le_bytes(data[4..8].try_into().unwrap());
    if schema_version != SCHEMA_V2 {
        return Err("stream_snap_bad_schema");
    }
    let flags = u32::from_le_bytes(data[8..12].try_into().unwrap());
    if (flags & !1) != 0 {
        return Err("stream_snap_bad_flags");
    }
    let is_delta = (flags & 1) != 0;
    let snapshot_seq = u64::from_le_bytes(data[12..20].try_into().unwrap());
    let base_seq = u64::from_le_bytes(data[20..28].try_into().unwrap());
    let total_bots = u32::from_le_bytes(data[28..32].try_into().unwrap());
    let num_chunks = u32::from_le_bytes(data[32..36].try_into().unwrap()) as usize;

    if total_bots == 0 || total_bots > MAX_STREAM_BOTS {
        return Err("stream_snap_bad_total_bots");
    }
    let expected_full_chunks = (total_bots as usize).div_ceil(CHUNK_SIZE);
    if num_chunks > MAX_STREAM_CHUNKS || num_chunks > expected_full_chunks {
        return Err("stream_snap_too_many_chunks");
    }
    if !is_delta && num_chunks != expected_full_chunks {
        return Err("stream_snap_full_chunk_count_mismatch");
    }
    if is_delta && num_chunks == 0 {
        return Err("stream_snap_empty_delta");
    }

    let mut pos = 36usize;
    let mut chunks = Vec::with_capacity(num_chunks);
    let mut seen = vec![false; expected_full_chunks];
    let mut decoded_bot_total = 0usize;

    for idx in 0..num_chunks {
        if body_end - pos < 4 {
            return Err("stream_snap_truncated_chunk_len");
        }
        let chunk_len = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        if chunk_len == 0 || chunk_len > MAX_CHUNK_BYTES || body_end - pos < chunk_len {
            return Err("stream_snap_bad_chunk_len");
        }
        let chunk = decode_bot_chunk(&data[pos..pos + chunk_len], CHUNK_SIZE)?;
        pos += chunk_len;

        let cid = chunk.chunk_id as usize;
        if cid >= expected_full_chunks {
            return Err("stream_snap_chunk_id_oob");
        }
        if seen[cid] {
            return Err("stream_snap_duplicate_chunk_id");
        }
        seen[cid] = true;
        if !is_delta && cid != idx {
            return Err("stream_snap_full_chunk_order_mismatch");
        }
        let expected_len = if cid + 1 < expected_full_chunks {
            CHUNK_SIZE
        } else {
            let rem = (total_bots as usize) % CHUNK_SIZE;
            if rem == 0 {
                CHUNK_SIZE
            } else {
                rem
            }
        };
        if chunk.bots.len() != expected_len {
            return Err("stream_snap_chunk_len_mismatch");
        }
        let base_bot_id = cid.saturating_mul(CHUNK_SIZE);
        for (i, bot) in chunk.bots.iter().enumerate() {
            if bot.bot_id as usize != base_bot_id + i {
                return Err("stream_snap_bot_id_mismatch");
            }
        }
        decoded_bot_total = decoded_bot_total.saturating_add(chunk.bots.len());
        chunks.push(chunk);
    }

    if pos != body_end {
        return Err("stream_snap_trailing_body_bytes");
    }
    if !is_delta && decoded_bot_total != total_bots as usize {
        return Err("stream_snap_full_bot_count_mismatch");
    }

    Ok(DecodedStreamSnap {
        schema_version,
        is_delta,
        snapshot_seq,
        base_seq,
        total_bots,
        chunks,
    })
}

#[derive(Debug)]
pub struct RecoveryReport {
    pub has_base_snap: bool,
    pub snapshot_seq: u64,
    pub last_seq: u64,
    pub delta_applied: bool,
    pub replayed_batches: usize,
    pub torn_tails_trimmed: usize,
    pub bots: Vec<BotPersistRecord>,
}

fn parse_wal_seg_id(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("wal_")?.strip_suffix(".log")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn wal_segment_path(dir: &Path, seg_id: u64) -> PathBuf {
    dir.join(format!("wal_{seg_id:012}.log"))
}

fn open_wal_segment(dir: &Path, seg_id: u64) -> io::Result<File> {
    let path = wal_segment_path(dir, seg_id);
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    sync_parent_dir(dir)?;
    Ok(file)
}

fn wal_op_out_of_bounds(op: &WalOp, bot_count: usize) -> bool {
    match *op {
        WalOp::TransferAdena {
            from_bot_id,
            to_bot_id,
            ..
        } => (from_bot_id as usize) >= bot_count || (to_bot_id as usize) >= bot_count,
        WalOp::UpdateVitals { bot_id, .. }
        | WalOp::SetProgress { bot_id, .. }
        | WalOp::SetItem { bot_id, .. } => (bot_id as usize) >= bot_count,
    }
}

/// Recovers full state from `world_v2.snap`, optional verified cumulative `world_v2.delta`,
/// and all sorted `wal_*.log` segments while safely truncating any torn crash tail.
pub fn recover_dir(dir: &Path, fallback_bots: Vec<BotPersistRecord>) -> io::Result<RecoveryReport> {
    recover_dir_inner(dir, fallback_bots, true)
}

/// Strictly read-only inspection variant of `recover_dir` that NEVER mutates or truncates
/// WAL files on disk.
pub fn recover_dir_readonly(
    dir: &Path,
    fallback_bots: Vec<BotPersistRecord>,
) -> io::Result<RecoveryReport> {
    recover_dir_inner(dir, fallback_bots, false)
}

fn recover_dir_inner(
    dir: &Path,
    fallback_bots: Vec<BotPersistRecord>,
    truncate_torn_tails: bool,
) -> io::Result<RecoveryReport> {
    let snap_path = dir.join("world_v2.snap");
    let (mut bots, mut last_seq, has_base_snap) = if snap_path.exists() {
        let bytes = fs::read(&snap_path)?;
        let decoded = decode_streaming_snapshot_v2(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if decoded.is_delta {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "world_v2.snap cannot be a delta snapshot",
            ));
        }
        let mut flat = Vec::with_capacity(decoded.total_bots as usize);
        for c in decoded.chunks {
            flat.extend(c.bots);
        }
        (flat, decoded.snapshot_seq, true)
    } else {
        (fallback_bots, 0u64, false)
    };

    let base_snap_seq = last_seq;
    let mut delta_applied = false;
    let delta_path = dir.join("world_v2.delta");
    if has_base_snap && delta_path.exists() {
        if let Ok(bytes) = fs::read(&delta_path) {
            if let Ok(delta) = decode_streaming_snapshot_v2(&bytes) {
                if delta.is_delta
                    && delta.base_seq == base_snap_seq
                    && delta.snapshot_seq > last_seq
                    && delta.total_bots as usize == bots.len()
                {
                    for chunk in delta.chunks {
                        let start = (chunk.chunk_id as usize).saturating_mul(CHUNK_SIZE);
                        for (i, bot) in chunk.bots.into_iter().enumerate() {
                            if let Some(slot) = bots.get_mut(start + i) {
                                *slot = bot;
                            }
                        }
                    }
                    last_seq = delta.snapshot_seq;
                    delta_applied = true;
                }
            }
        }
    }

    let mut segs: Vec<(u64, PathBuf)> = Vec::new();
    if dir.exists() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if let Some(s) = entry.file_name().to_str() {
                if let Some(id) = parse_wal_seg_id(s) {
                    segs.push((id, entry.path()));
                }
            }
        }
    }
    segs.sort_by_key(|(id, _)| *id);

    let base_recovered_seq = last_seq;
    let mut replayed_batches = 0usize;
    let mut torn_tails_trimmed = 0usize;
    for (_seg_id, path) in segs {
        let data = fs::read(&path)?;
        if data.is_empty() {
            continue;
        }
        let (batches, valid_len, had_torn) = parse_wal_stream(&data);
        if had_torn {
            torn_tails_trimmed += 1;
            if truncate_torn_tails {
                let f = OpenOptions::new().write(true).open(&path)?;
                f.set_len(valid_len as u64)?;
                f.sync_all()?;
            }
        }
        for batch in batches {
            if batch.seq <= base_recovered_seq {
                continue;
            }
            let expected_seq = last_seq.checked_add(1).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "wal_sequence_overflow")
            })?;
            if batch.seq != expected_seq {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "wal_sequence_gap_or_duplicate",
                ));
            }
            if !bots.is_empty() {
                for op in &batch.ops {
                    if wal_op_out_of_bounds(op, bots.len()) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "wal_op_bot_id_out_of_bounds",
                        ));
                    }
                    apply_wal_op(&mut bots, op);
                }
            }
            last_seq = batch.seq;
            replayed_batches += 1;
        }
    }

    Ok(RecoveryReport {
        has_base_snap,
        snapshot_seq: base_snap_seq,
        last_seq,
        delta_applied,
        replayed_batches,
        torn_tails_trimmed,
        bots,
    })
}

enum WriterCmd {
    Append {
        batch: WalBatch,
        ack_tx: Option<SyncSender<u64>>,
    },
    CowSnapshot {
        snapshot_seq: u64,
        base_seq: u64,
        total_bots: u32,
        is_delta: bool,
        chunks: Vec<Arc<BotChunk>>,
        ack_tx: Option<SyncSender<(u64, usize)>>,
    },
    Flush {
        ack_tx: SyncSender<bool>,
    },
    Shutdown,
}

/// Non-blocking `O_APPEND` WAL + Chunked CoW background snapshot store.
pub struct AsyncWalStore {
    cmd_tx: SyncSender<WriterCmd>,
    durable_seq: Arc<AtomicU64>,
    on_disk_base_seq: Arc<AtomicU64>,
    persist_faulted: Arc<AtomicBool>,
    next_seq: u64,
    expected_base_snap_seq: Option<u64>,
    writer_handle: Option<JoinHandle<()>>,
}

impl AsyncWalStore {
    pub fn open(dir: &Path, start_seq: u64, on_disk_base_snap_seq: Option<u64>) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut max_existing_seg = 0u64;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str() {
                if let Some(id) = parse_wal_seg_id(name) {
                    max_existing_seg = max_existing_seg.max(id);
                }
            }
        }
        let initial_seg_id = start_seq
            .saturating_add(1)
            .max(max_existing_seg.saturating_add(1));
        let initial_file = open_wal_segment(dir, initial_seg_id)?;
        let initial_len = initial_file.metadata()?.len();

        let dir_buf = dir.to_path_buf();
        let (cmd_tx, cmd_rx) = sync_channel(4096);
        let durable_seq = Arc::new(AtomicU64::new(start_seq));
        let on_disk_base_seq = Arc::new(AtomicU64::new(
            on_disk_base_snap_seq.unwrap_or(NO_BASE_SNAP),
        ));
        let persist_faulted = Arc::new(AtomicBool::new(false));

        let durable_c = Arc::clone(&durable_seq);
        let base_c = Arc::clone(&on_disk_base_seq);
        let fault_c = Arc::clone(&persist_faulted);

        let writer_handle = thread::spawn(move || {
            writer_loop(
                dir_buf,
                initial_seg_id,
                initial_file,
                initial_len,
                cmd_rx,
                durable_c,
                base_c,
                fault_c,
            );
        });

        Ok(Self {
            cmd_tx,
            durable_seq,
            on_disk_base_seq,
            persist_faulted,
            next_seq: start_seq.saturating_add(1),
            expected_base_snap_seq: on_disk_base_snap_seq,
            writer_handle: Some(writer_handle),
        })
    }

    pub fn is_faulted(&self) -> bool {
        self.persist_faulted.load(Ordering::Acquire)
    }

    pub fn durable_seq(&self) -> u64 {
        self.durable_seq.load(Ordering::Acquire)
    }

    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    pub fn on_disk_base_seq(&self) -> Option<u64> {
        let v = self.on_disk_base_seq.load(Ordering::Acquire);
        if v == NO_BASE_SNAP {
            None
        } else {
            Some(v)
        }
    }

    pub fn enqueue_batch(
        &mut self,
        tick: u64,
        ops: Vec<WalOp>,
    ) -> Result<(u64, Receiver<u64>), (io::Error, Vec<WalOp>)> {
        if self.is_faulted() {
            return Err((io::Error::other("wal persistence faulted"), ops));
        }
        if ops.len() > crate::codec::MAX_OPS_PER_BATCH {
            return Err((
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "wal batch exceeds MAX_OPS_PER_BATCH",
                ),
                ops,
            ));
        }
        let seq = self.next_seq;
        let (ack_tx, ack_rx) = sync_channel(1);
        let batch = WalBatch { seq, tick, ops };
        match self.cmd_tx.try_send(WriterCmd::Append {
            batch,
            ack_tx: Some(ack_tx),
        }) {
            Ok(()) => {
                self.next_seq = seq.saturating_add(1);
                Ok((seq, ack_rx))
            }
            Err(TrySendError::Full(WriterCmd::Append { batch, .. })) => Err((
                io::Error::new(io::ErrorKind::WouldBlock, "wal queue full"),
                batch.ops,
            )),
            Err(TrySendError::Disconnected(WriterCmd::Append { batch, .. })) => Err((
                io::Error::new(io::ErrorKind::BrokenPipe, "wal writer closed"),
                batch.ops,
            )),
            Err(_) => Err((io::Error::other("unexpected wal channel error"), Vec::new())),
        }
    }

    pub fn trigger_full_snapshot(
        &mut self,
        total_bots: u32,
        chunks: Vec<Arc<BotChunk>>,
    ) -> io::Result<Receiver<(u64, usize)>> {
        if self.is_faulted() {
            return Err(io::Error::other("wal persistence faulted"));
        }
        let snapshot_seq = self.next_seq.saturating_sub(1);
        let (ack_tx, ack_rx) = sync_channel(1);
        match self.cmd_tx.try_send(WriterCmd::CowSnapshot {
            snapshot_seq,
            base_seq: snapshot_seq,
            total_bots,
            is_delta: false,
            chunks,
            ack_tx: Some(ack_tx),
        }) {
            Ok(()) => {
                self.expected_base_snap_seq = Some(snapshot_seq);
                Ok(ack_rx)
            }
            Err(TrySendError::Full(_)) => {
                Err(io::Error::new(io::ErrorKind::WouldBlock, "wal queue full"))
            }
            Err(TrySendError::Disconnected(_)) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "wal writer closed",
            )),
        }
    }

    pub fn trigger_delta_snapshot(
        &self,
        total_bots: u32,
        dirty_chunks: Vec<Arc<BotChunk>>,
    ) -> io::Result<Receiver<(u64, usize)>> {
        if self.is_faulted() {
            return Err(io::Error::other("wal persistence faulted"));
        }
        if dirty_chunks.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no dirty chunks for delta snapshot",
            ));
        }
        let Some(base_seq) = self.expected_base_snap_seq else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no full base snapshot yet",
            ));
        };
        let snapshot_seq = self.next_seq.saturating_sub(1);
        if snapshot_seq <= base_seq {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no new committed seq since base snapshot",
            ));
        }
        let (ack_tx, ack_rx) = sync_channel(1);
        match self.cmd_tx.try_send(WriterCmd::CowSnapshot {
            snapshot_seq,
            base_seq,
            total_bots,
            is_delta: true,
            chunks: dirty_chunks,
            ack_tx: Some(ack_tx),
        }) {
            Ok(()) => Ok(ack_rx),
            Err(TrySendError::Full(_)) => {
                Err(io::Error::new(io::ErrorKind::WouldBlock, "wal queue full"))
            }
            Err(TrySendError::Disconnected(_)) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "wal writer closed",
            )),
        }
    }

    /// Waits for all previously enqueued WAL batches and in-flight snapshots to complete.
    pub fn flush(&self) -> io::Result<bool> {
        let (ack_tx, ack_rx) = sync_channel(1);
        self.cmd_tx
            .send(WriterCmd::Flush { ack_tx })
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "wal writer closed"))?;
        ack_rx
            .recv()
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "wal writer closed"))
    }

    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(WriterCmd::Shutdown);
        if let Some(h) = self.writer_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for AsyncWalStore {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(WriterCmd::Shutdown);
        if let Some(h) = self.writer_handle.take() {
            let _ = h.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn writer_loop(
    dir: PathBuf,
    mut active_seg_id: u64,
    mut writer: File,
    mut durable_len: u64,
    cmd_rx: Receiver<WriterCmd>,
    durable_seq: Arc<AtomicU64>,
    on_disk_base_seq: Arc<AtomicU64>,
    persist_faulted: Arc<AtomicBool>,
) {
    let mut snap_join: Option<JoinHandle<()>> = None;
    let mut staged: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut pending_acks: Vec<(u64, Option<SyncSender<u64>>)> = Vec::with_capacity(64);

    while let Ok(first) = cmd_rx.recv() {
        staged.clear();
        pending_acks.clear();
        let mut pending_snap = None;
        let mut flush_ack: Option<SyncSender<bool>> = None;
        let mut shutdown = false;

        let mut cur_cmd = Some(first);
        while let Some(cmd) = cur_cmd {
            match cmd {
                WriterCmd::Append { batch, ack_tx } => {
                    if let Ok(frame) = encode_wal_frame(&batch) {
                        staged.extend_from_slice(&frame);
                        pending_acks.push((batch.seq, ack_tx));
                    } else {
                        persist_faulted.store(true, Ordering::Release);
                    }
                }
                WriterCmd::CowSnapshot {
                    snapshot_seq,
                    base_seq,
                    total_bots,
                    is_delta,
                    chunks,
                    ack_tx,
                } => {
                    pending_snap = Some((snapshot_seq, base_seq, total_bots, is_delta, chunks, ack_tx));
                }
                WriterCmd::Flush { ack_tx } => {
                    flush_ack = Some(ack_tx);
                }
                WriterCmd::Shutdown => shutdown = true,
            }
            if pending_snap.is_none()
                && flush_ack.is_none()
                && !shutdown
                && pending_acks.len() < 128
            {
                cur_cmd = cmd_rx.try_recv().ok();
            } else {
                cur_cmd = None;
            }
        }

        let mut commit_ok = !persist_faulted.load(Ordering::Acquire);
        if !commit_ok {
            pending_acks.clear();
        } else if !staged.is_empty() {
            commit_ok = writer.write_all(&staged).is_ok() && writer.sync_data().is_ok();
            if commit_ok {
                durable_len = durable_len.saturating_add(staged.len() as u64);
                let max_seq = pending_acks.iter().map(|(s, _)| *s).max().unwrap_or(0);
                durable_seq.fetch_max(max_seq, Ordering::Release);
                for (s, ack) in pending_acks.drain(..) {
                    if let Some(tx) = ack {
                        let _ = tx.send(s);
                    }
                }
            } else {
                let _ = writer.set_len(durable_len);
                let _ = writer.sync_data();
                persist_faulted.store(true, Ordering::Release);
                pending_acks.clear();
            }
        }

        if commit_ok {
            if let Some((snapshot_seq, base_seq, total_bots, is_delta, chunks, ack_tx)) =
                pending_snap
            {
                if let Some(prev) = snap_join.take() {
                    if prev.join().is_err() {
                        persist_faulted.store(true, Ordering::Release);
                    }
                }

                if !persist_faulted.load(Ordering::Acquire) {
                    if is_delta {
                        if on_disk_base_seq.load(Ordering::Acquire) == base_seq
                            && snapshot_seq > base_seq
                            && !chunks.is_empty()
                        {
                            let dir_c = dir.clone();
                            let fault_ref = Arc::clone(&persist_faulted);
                            snap_join = Some(thread::spawn(move || {
                                let target = dir_c.join("world_v2.delta");
                                match write_streaming_snapshot_v2(
                                    &target,
                                    snapshot_seq,
                                    base_seq,
                                    total_bots,
                                    true,
                                    &chunks,
                                ) {
                                    Ok(sz) => {
                                        if let Some(tx) = ack_tx {
                                            let _ = tx.send((snapshot_seq, sz));
                                        }
                                    }
                                    Err(_) => {
                                        fault_ref.store(true, Ordering::Release);
                                    }
                                }
                            }));
                        } else {
                            persist_faulted.store(true, Ordering::Release);
                        }
                    } else {
                        // Rotate WAL segment FIRST; if opening new segment fails, ABORT snapshot.
                        let old_seg_id = active_seg_id;
                        let next_seg_id = active_seg_id.max(snapshot_seq).saturating_add(1);
                        if let Ok(new_file) = open_wal_segment(&dir, next_seg_id) {
                            durable_len = new_file.metadata().map(|m| m.len()).unwrap_or(0);
                            writer = new_file;
                            active_seg_id = next_seg_id;

                            let dir_c = dir.clone();
                            let base_ref = Arc::clone(&on_disk_base_seq);
                            let fault_ref = Arc::clone(&persist_faulted);
                            snap_join = Some(thread::spawn(move || {
                                let target = dir_c.join("world_v2.snap");
                                match write_streaming_snapshot_v2(
                                    &target,
                                    snapshot_seq,
                                    base_seq,
                                    total_bots,
                                    false,
                                    &chunks,
                                ) {
                                    Ok(sz) => {
                                        base_ref.store(snapshot_seq, Ordering::Release);
                                        let _ = fs::remove_file(dir_c.join("world_v2.delta"));
                                        if let Ok(entries) = fs::read_dir(&dir_c) {
                                            for e in entries.flatten() {
                                                if let Some(name) = e.file_name().to_str() {
                                                    if let Some(id) = parse_wal_seg_id(name) {
                                                        if id <= old_seg_id {
                                                            let _ = fs::remove_file(e.path());
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(tx) = ack_tx {
                                            let _ = tx.send((snapshot_seq, sz));
                                        }
                                    }
                                    Err(_) => {
                                        fault_ref.store(true, Ordering::Release);
                                    }
                                }
                            }));
                        } else {
                            persist_faulted.store(true, Ordering::Release);
                        }
                    }
                }
            }
        }

        if let Some(tx) = flush_ack {
            if writer.sync_data().is_err() {
                persist_faulted.store(true, Ordering::Release);
            }
            if let Some(prev) = snap_join.take() {
                if prev.join().is_err() {
                    persist_faulted.store(true, Ordering::Release);
                }
            }
            let _ = tx.send(!persist_faulted.load(Ordering::Acquire));
        }

        if shutdown {
            break;
        }
    }

    let _ = writer.sync_data();
    if let Some(h) = snap_join.take() {
        let _ = h.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "l2solo-persist-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn full_cow_delta_wal_and_torn_tail_recovery_preserve_exact_state_and_adena_conservation() {
        let dir = temp_test_dir("recovery");
        let initial: Vec<BotPersistRecord> = (0..300u32)
            .map(|id| BotPersistRecord::new(id, 1, 40, 10_000))
            .collect();
        let initial_total_adena = 300u128 * 10_000u128;

        let mut cow = ChunkedCowState::from_bots(initial.clone());
        let mut store = AsyncWalStore::open(&dir, 0, None).unwrap();

        // Batch 1: conserved adena transfer + vitals update.
        let op1 = WalOp::TransferAdena {
            from_bot_id: 0,
            to_bot_id: 260,
            amount: 2_500,
        };
        let op2 = WalOp::UpdateVitals {
            bot_id: 1,
            hp: 850.5,
            mp: 220.0,
            x: 1000,
            y: -2000,
            z: -3100,
            deaths: 2,
            spot_id: 42,
        };
        assert!(cow.apply_op(&op1));
        assert!(cow.apply_op(&op2));
        // Overdraft transfer must fail without mutating state.
        assert!(!cow.apply_op(&WalOp::TransferAdena {
            from_bot_id: 0,
            to_bot_id: 1,
            amount: 999_999,
        }));
        assert_eq!(cow.total_adena(), initial_total_adena);

        let (seq1, rx1) = store.enqueue_batch(1, vec![op1, op2]).unwrap();
        assert_eq!(rx1.recv().unwrap(), seq1);

        // Full CoW snapshot at seq1.
        let full_rx = store
            .trigger_full_snapshot(cow.bot_count as u32, cow.capture_full_cow())
            .unwrap();
        cow.clear_dirty_after_full();
        let (snap_seq, snap_bytes) = full_rx.recv().unwrap();
        assert_eq!(snap_seq, seq1);
        assert!(snap_bytes > 44);
        assert_eq!(store.on_disk_base_seq(), Some(seq1));

        // Batch 2 + cumulative delta snapshot (modifies chunk 0 only).
        let op3 = WalOp::SetProgress {
            bot_id: 5,
            class_id: 12,
            level: 55,
            exp: 987_654_321,
            sp: 123_456,
        };
        assert!(cow.apply_op(&op3));
        let (seq2, rx2) = store.enqueue_batch(2, vec![op3]).unwrap();
        assert_eq!(rx2.recv().unwrap(), seq2);
        let delta_rx = store
            .trigger_delta_snapshot(cow.bot_count as u32, cow.capture_dirty_cow())
            .unwrap();
        let (delta_seq, _) = delta_rx.recv().unwrap();
        assert_eq!(delta_seq, seq2);

        // Batch 3 stays in WAL past delta snapshot.
        let op4 = WalOp::TransferAdena {
            from_bot_id: 260,
            to_bot_id: 10,
            amount: 1_000,
        };
        assert!(cow.apply_op(&op4));
        let (seq3, rx3) = store.enqueue_batch(3, vec![op4]).unwrap();
        assert_eq!(rx3.recv().unwrap(), seq3);
        assert!(store.flush().unwrap());
        store.shutdown();

        // Simulate a raw SIGKILL torn tail appended to the latest WAL segment.
        let mut latest_wal: Option<PathBuf> = None;
        for entry in fs::read_dir(&dir).unwrap() {
            let p = entry.unwrap().path();
            if p.file_name()
                .and_then(|s| s.to_str())
                .and_then(parse_wal_seg_id)
                .is_some()
            {
                latest_wal = Some(p);
            }
        }
        let wal_path = latest_wal.expect("active WAL segment must exist");
        {
            let mut f = OpenOptions::new().append(true).open(&wal_path).unwrap();
            f.write_all(b"L2WL\x01\x02\x03\x04GARBAGE_CRASH_TAIL").unwrap();
            f.sync_all().unwrap();
        }

        // Recover from scratch and assert 100% exact equality + adena conservation!
        let report = recover_dir(&dir, Vec::new()).unwrap();
        assert!(report.has_base_snap);
        assert!(report.delta_applied);
        assert_eq!(report.snapshot_seq, seq1);
        assert_eq!(report.last_seq, seq3);
        assert_eq!(report.replayed_batches, 1);
        assert_eq!(report.torn_tails_trimmed, 1);
        assert_eq!(report.bots.len(), 300);
        assert_eq!(report.bots[0].adena, 7_500);
        assert_eq!(report.bots[260].adena, 11_500);
        assert_eq!(report.bots[10].adena, 11_000);
        assert_eq!(report.bots[1].spot_id, 42);
        assert_eq!(report.bots[5].level, 55);
        assert_eq!(report.bots[5].exp, 987_654_321);
        let recovered_total: u128 = report.bots.iter().map(|b| b.adena as u128).sum();
        assert_eq!(recovered_total, initial_total_adena);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_snapshot_crc_is_rejected_before_decoding() {
        let dir = temp_test_dir("corrupt");
        let path = dir.join("world_v2.snap");
        let cow = ChunkedCowState::from_bots(vec![BotPersistRecord::new(0, 1, 10, 500)]);
        write_streaming_snapshot_v2(&path, 1, 1, 1, false, &cow.capture_full_cow()).unwrap();
        let mut bytes = fs::read(&path).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        assert_eq!(
            decode_streaming_snapshot_v2(&bytes).unwrap_err(),
            "stream_snap_crc_mismatch"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn background_snapshot_failure_faults_store_and_fails_flush_closed() {
        // Test full snapshot write failure.
        let dir = temp_test_dir("snap-fault-full");
        let mut cow = ChunkedCowState::from_bots(vec![
            BotPersistRecord::new(0, 1, 10, 1000),
            BotPersistRecord::new(1, 1, 10, 1000),
        ]);
        let mut store = AsyncWalStore::open(&dir, 0, None).unwrap();
        let op1 = WalOp::TransferAdena { from_bot_id: 0, to_bot_id: 1, amount: 100 };
        assert!(cow.apply_op(&op1));
        let (_s1, rx1) = store.enqueue_batch(1, vec![op1]).unwrap();
        rx1.recv().unwrap();
        let full_rx = store.trigger_full_snapshot(2, cow.capture_full_cow()).unwrap();
        cow.clear_dirty_after_full();
        full_rx.recv().unwrap();

        let op2 = WalOp::TransferAdena { from_bot_id: 0, to_bot_id: 1, amount: 50 };
        assert!(cow.apply_op(&op2));
        let (_s2, rx2) = store.enqueue_batch(2, vec![op2]).unwrap();
        rx2.recv().unwrap();

        // Block world_v2.snap.tmp with a directory to force write failure on async snapshot.
        fs::create_dir(dir.join("world_v2.snap.tmp")).unwrap();
        let _failed_rx = store.trigger_full_snapshot(2, cow.capture_full_cow()).unwrap();
        assert!(!store.flush().unwrap(), "flush must return false after background full snapshot failure");
        assert!(store.is_faulted(), "store must become sticky-faulted");
        assert!(store.enqueue_batch(3, vec![]).is_err(), "subsequent commits must fail closed");
        store.shutdown();
        let _ = fs::remove_dir_all(&dir);

        // Test delta snapshot write failure.
        let dir2 = temp_test_dir("snap-fault-delta");
        let mut cow2 = ChunkedCowState::from_bots(vec![
            BotPersistRecord::new(0, 1, 10, 1000),
            BotPersistRecord::new(1, 1, 10, 1000),
        ]);
        let mut store2 = AsyncWalStore::open(&dir2, 0, None).unwrap();
        let op1 = WalOp::TransferAdena { from_bot_id: 0, to_bot_id: 1, amount: 100 };
        assert!(cow2.apply_op(&op1));
        let (_s1, rx1) = store2.enqueue_batch(1, vec![op1]).unwrap();
        rx1.recv().unwrap();
        let full_rx = store2.trigger_full_snapshot(2, cow2.capture_full_cow()).unwrap();
        cow2.clear_dirty_after_full();
        full_rx.recv().unwrap();

        let op2 = WalOp::TransferAdena { from_bot_id: 0, to_bot_id: 1, amount: 50 };
        assert!(cow2.apply_op(&op2));
        let (_s2, rx2) = store2.enqueue_batch(2, vec![op2]).unwrap();
        rx2.recv().unwrap();

        fs::create_dir(dir2.join("world_v2.delta.tmp")).unwrap();
        let _failed_delta = store2.trigger_delta_snapshot(2, cow2.capture_dirty_cow()).unwrap();
        assert!(!store2.flush().unwrap(), "flush must return false after background delta snapshot failure");
        assert!(store2.is_faulted(), "store must become sticky-faulted");
        store2.shutdown();
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn rejects_malformed_delta_snapshots_and_bad_flags() {
        let dir = temp_test_dir("bad-delta");
        let path = dir.join("world_v2.delta");

        // Duplicate chunk_id in delta.
        let c0 = Arc::new(BotChunk {
            chunk_id: 0,
            bots: (0..256u32).map(|id| BotPersistRecord::new(id, 1, 1, 0)).collect(),
        });
        write_streaming_snapshot_v2(&path, 2, 1, 300, true, &[Arc::clone(&c0), Arc::clone(&c0)]).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(decode_streaming_snapshot_v2(&bytes).unwrap_err(), "stream_snap_duplicate_chunk_id");

        // Short chunk length in delta (1 bot instead of 256 for chunk 0 of 300 bots).
        let short_c0 = Arc::new(BotChunk {
            chunk_id: 0,
            bots: vec![BotPersistRecord::new(0, 1, 1, 0)],
        });
        write_streaming_snapshot_v2(&path, 2, 1, 300, true, &[short_c0]).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(decode_streaming_snapshot_v2(&bytes).unwrap_err(), "stream_snap_chunk_len_mismatch");

        // Wrong bot_id inside delta chunk.
        let mut wrong_id_bots: Vec<BotPersistRecord> = (0..44u32)
            .map(|i| BotPersistRecord::new(256 + i, 1, 1, 0))
            .collect();
        wrong_id_bots[0].bot_id = 999;
        let wrong_c1 = Arc::new(BotChunk { chunk_id: 1, bots: wrong_id_bots });
        write_streaming_snapshot_v2(&path, 2, 1, 300, true, &[wrong_c1]).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(decode_streaming_snapshot_v2(&bytes).unwrap_err(), "stream_snap_bot_id_mismatch");

        // Invalid upper flag bits with recomputed CRC must be rejected.
        let valid_c1 = Arc::new(BotChunk {
            chunk_id: 1,
            bots: (0..44u32).map(|i| BotPersistRecord::new(256 + i, 1, 1, 0)).collect(),
        });
        write_streaming_snapshot_v2(&path, 2, 1, 300, true, &[valid_c1]).unwrap();
        let mut bad_flags = fs::read(&path).unwrap();
        bad_flags[8] = 0x03;
        let body_end = bad_flags.len() - 8;
        let new_crc = crc32_hash(&bad_flags[..body_end]);
        bad_flags[body_end + 4..].copy_from_slice(&new_crc.to_le_bytes());
        assert_eq!(decode_streaming_snapshot_v2(&bad_flags).unwrap_err(), "stream_snap_bad_flags");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_wal_sequence_gaps_and_duplicates() {
        let dir = temp_test_dir("wal-gap");
        let cow = ChunkedCowState::from_bots(vec![
            BotPersistRecord::new(0, 1, 10, 1000),
            BotPersistRecord::new(1, 1, 10, 1000),
        ]);
        write_streaming_snapshot_v2(&dir.join("world_v2.snap"), 1, 1, 2, false, &cow.capture_full_cow()).unwrap();

        // Missing seq 2 (only seq 3 present after snapshot seq 1) -> must reject!
        let f3 = encode_wal_frame(&WalBatch {
            seq: 3,
            tick: 3,
            ops: vec![WalOp::TransferAdena { from_bot_id: 0, to_bot_id: 1, amount: 100 }],
        })
        .unwrap();
        fs::write(dir.join("wal_000000000003.log"), &f3).unwrap();
        let err = recover_dir_readonly(&dir, Vec::new()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("wal_sequence_gap_or_duplicate"));

        // Contiguous seq 2 followed by duplicate seq 2 -> must reject!
        let f2 = encode_wal_frame(&WalBatch {
            seq: 2,
            tick: 2,
            ops: vec![WalOp::TransferAdena { from_bot_id: 0, to_bot_id: 1, amount: 100 }],
        })
        .unwrap();
        let mut dup = f2.clone();
        dup.extend_from_slice(&f2);
        fs::write(dir.join("wal_000000000002.log"), &dup).unwrap();
        let err_dup = recover_dir_readonly(&dir, Vec::new()).unwrap_err();
        assert_eq!(err_dup.kind(), io::ErrorKind::InvalidData);
        assert!(err_dup.to_string().contains("wal_sequence_gap_or_duplicate"));

        // Clean seq 2 + seq 3 succeeds (positive control).
        fs::write(dir.join("wal_000000000002.log"), &f2).unwrap();
        let ok = recover_dir_readonly(&dir, Vec::new()).unwrap();
        assert_eq!(ok.last_seq, 3);
        assert_eq!(ok.replayed_batches, 2);
        assert_eq!(ok.bots[0].adena, 800);
        assert_eq!(ok.bots[1].adena, 1200);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_wal_seg_id_and_oversized_batch_and_empty_parent_dir_safe() {
        assert_eq!(parse_wal_seg_id("wal_000000000001.log"), Some(1));
        assert_eq!(parse_wal_seg_id("wal_+1.log"), None);
        assert_eq!(parse_wal_seg_id("wal_.log"), None);
        assert_eq!(parse_wal_seg_id("wal_-1.log"), None);
        assert!(sync_parent_dir(Path::new("")).is_ok());

        let dir = temp_test_dir("oversized-batch");
        let mut store = AsyncWalStore::open(&dir, 0, None).unwrap();
        let too_many = vec![
            WalOp::SetItem { bot_id: 0, item_id: 100, count: 1 };
            crate::codec::MAX_OPS_PER_BATCH + 1
        ];
        let (err, returned) = store.enqueue_batch(1, too_many).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(returned.len(), crate::codec::MAX_OPS_PER_BATCH + 1);
        assert!(!store.is_faulted());
        assert_eq!(store.next_seq(), 1);
        store.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
