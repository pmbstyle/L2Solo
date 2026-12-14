use crate::crc32::crc32_hash;
use l2_economy_verified::transfer_adena;

pub const WAL_MAGIC: [u8; 4] = *b"L2WL";
pub const MAX_WAL_PAYLOAD: usize = 64 * 1024 * 1024;
pub const MAX_OPS_PER_BATCH: usize = 65_536;
pub const MAX_INVENTORY_SLOTS: usize = 256;
pub const ADENA_ITEM_ID: u32 = 57;

#[derive(Clone, Debug, PartialEq)]
pub struct BotPersistRecord {
    pub bot_id: u32,
    pub class_id: u16,
    pub level: u16,
    pub spot_id: u16,
    pub hp: f32,
    pub mp: f32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub exp: u64,
    pub sp: u64,
    pub adena: u64,
    pub deaths: u32,
    pub revision: u64,
    pub inventory: Vec<(u32, u64)>,
}

impl BotPersistRecord {
    pub fn new(bot_id: u32, class_id: u16, level: u16, adena: u64) -> Self {
        let clamped_adena = adena.min(l2_economy_verified::MAX_ADENA);
        let mut inventory = Vec::new();
        if clamped_adena > 0 {
            inventory.push((ADENA_ITEM_ID, clamped_adena));
        }
        Self {
            bot_id,
            class_id,
            level,
            spot_id: 0,
            hp: 100.0,
            mp: 100.0,
            x: 0,
            y: 0,
            z: 0,
            exp: 0,
            sp: 0,
            adena: clamped_adena,
            deaths: 0,
            revision: 0,
            inventory,
        }
    }

    pub fn set_item(&mut self, item_id: u32, count: u64) -> bool {
        if item_id == ADENA_ITEM_ID && count > l2_economy_verified::MAX_ADENA {
            return false;
        }
        if let Some(pos) = self.inventory.iter().position(|&(id, _)| id == item_id) {
            if count == 0 {
                self.inventory.remove(pos);
            } else {
                self.inventory[pos].1 = count;
            }
        } else if count > 0 {
            if self.inventory.len() >= MAX_INVENTORY_SLOTS {
                return false;
            }
            self.inventory.push((item_id, count));
        }
        if item_id == ADENA_ITEM_ID {
            self.adena = count;
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WalOp {
    TransferAdena {
        from_bot_id: u32,
        to_bot_id: u32,
        amount: u64,
    },
    UpdateVitals {
        bot_id: u32,
        hp: f32,
        mp: f32,
        x: i32,
        y: i32,
        z: i32,
        deaths: u32,
        spot_id: u16,
    },
    SetProgress {
        bot_id: u32,
        class_id: u16,
        level: u16,
        exp: u64,
        sp: u64,
    },
    SetItem {
        bot_id: u32,
        item_id: u32,
        count: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WalBatch {
    pub seq: u64,
    pub tick: u64,
    pub ops: Vec<WalOp>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BotChunk {
    pub chunk_id: u32,
    pub bots: Vec<BotPersistRecord>,
}

/// Apply one `WalOp` deterministically to a slice of bots indexed by `bot_id as usize`.
/// Returns `true` if the operation was valid and applied, `false` otherwise.
pub fn apply_wal_op(bots: &mut [BotPersistRecord], op: &WalOp) -> bool {
    match *op {
        WalOp::TransferAdena {
            from_bot_id,
            to_bot_id,
            amount,
        } => {
            let from_idx = from_bot_id as usize;
            let to_idx = to_bot_id as usize;
            if from_idx == to_idx || from_idx >= bots.len() || to_idx >= bots.len() {
                return false;
            }
            let from_cur = bots[from_idx].adena;
            let to_cur = bots[to_idx].adena;
            let Some(l2_economy_verified::WalletPair {
                from_adena: next_from,
                to_adena: next_to,
            }) = transfer_adena(from_cur, to_cur, amount)
            else {
                return false;
            };
            // Pre-check inventory slot availability for both sender and recipient before mutating.
            if next_from > 0
                && !bots[from_idx]
                    .inventory
                    .iter()
                    .any(|&(id, _)| id == ADENA_ITEM_ID)
                && bots[from_idx].inventory.len() >= MAX_INVENTORY_SLOTS
            {
                return false;
            }
            if next_to > 0
                && !bots[to_idx]
                    .inventory
                    .iter()
                    .any(|&(id, _)| id == ADENA_ITEM_ID)
                && bots[to_idx].inventory.len() >= MAX_INVENTORY_SLOTS
            {
                return false;
            }
            if !bots[from_idx].set_item(ADENA_ITEM_ID, next_from) {
                return false;
            }
            bots[from_idx].revision = bots[from_idx].revision.saturating_add(1);
            let _ = bots[to_idx].set_item(ADENA_ITEM_ID, next_to);
            bots[to_idx].revision = bots[to_idx].revision.saturating_add(1);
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
            let Some(b) = bots.get_mut(bot_id as usize) else {
                return false;
            };
            b.hp = hp;
            b.mp = mp;
            b.x = x;
            b.y = y;
            b.z = z;
            b.deaths = deaths;
            b.spot_id = spot_id;
            b.revision = b.revision.saturating_add(1);
            true
        }
        WalOp::SetProgress {
            bot_id,
            class_id,
            level,
            exp,
            sp,
        } => {
            let Some(b) = bots.get_mut(bot_id as usize) else {
                return false;
            };
            b.class_id = class_id;
            b.level = level;
            b.exp = exp;
            b.sp = sp;
            b.revision = b.revision.saturating_add(1);
            true
        }
        WalOp::SetItem {
            bot_id,
            item_id,
            count,
        } => {
            let Some(b) = bots.get_mut(bot_id as usize) else {
                return false;
            };
            if !b.set_item(item_id, count) {
                return false;
            }
            b.revision = b.revision.saturating_add(1);
            true
        }
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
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

    fn read_i32(&mut self) -> Result<i32, &'static str> {
        Ok(i32::from_le_bytes(self.read_bytes::<4>()?))
    }

    fn read_u64(&mut self) -> Result<u64, &'static str> {
        Ok(u64::from_le_bytes(self.read_bytes::<8>()?))
    }

    fn read_f32(&mut self) -> Result<f32, &'static str> {
        Ok(f32::from_le_bytes(self.read_bytes::<4>()?))
    }
}

pub fn encode_bot_record(rec: &BotPersistRecord, out: &mut Vec<u8>) -> Result<(), &'static str> {
    if rec.inventory.len() > MAX_INVENTORY_SLOTS {
        return Err("inventory exceeds MAX_INVENTORY_SLOTS");
    }
    out.extend_from_slice(&rec.bot_id.to_le_bytes());
    out.extend_from_slice(&rec.class_id.to_le_bytes());
    out.extend_from_slice(&rec.level.to_le_bytes());
    out.extend_from_slice(&rec.spot_id.to_le_bytes());
    out.extend_from_slice(&rec.hp.to_le_bytes());
    out.extend_from_slice(&rec.mp.to_le_bytes());
    out.extend_from_slice(&rec.x.to_le_bytes());
    out.extend_from_slice(&rec.y.to_le_bytes());
    out.extend_from_slice(&rec.z.to_le_bytes());
    out.extend_from_slice(&rec.exp.to_le_bytes());
    out.extend_from_slice(&rec.sp.to_le_bytes());
    out.extend_from_slice(&rec.adena.to_le_bytes());
    out.extend_from_slice(&rec.deaths.to_le_bytes());
    out.extend_from_slice(&rec.revision.to_le_bytes());
    out.extend_from_slice(&(rec.inventory.len() as u16).to_le_bytes());
    for &(item_id, count) in &rec.inventory {
        out.extend_from_slice(&item_id.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
    }
    Ok(())
}

fn decode_bot_record(r: &mut Reader<'_>) -> Result<BotPersistRecord, &'static str> {
    let bot_id = r.read_u32()?;
    let class_id = r.read_u16()?;
    let level = r.read_u16()?;
    let spot_id = r.read_u16()?;
    let hp = r.read_f32()?;
    let mp = r.read_f32()?;
    if !hp.is_finite() || !mp.is_finite() || hp < 0.0 || mp < 0.0 {
        return Err("invalid bot vitals");
    }
    let x = r.read_i32()?;
    let y = r.read_i32()?;
    let z = r.read_i32()?;
    let exp = r.read_u64()?;
    let sp = r.read_u64()?;
    let adena = r.read_u64()?;
    if adena > l2_economy_verified::MAX_ADENA {
        return Err("bot adena exceeds MAX_ADENA");
    }
    let deaths = r.read_u32()?;
    let revision = r.read_u64()?;
    let inv_len = r.read_u16()? as usize;
    if inv_len > MAX_INVENTORY_SLOTS {
        return Err("inventory length exceeds MAX_INVENTORY_SLOTS");
    }
    if inv_len.saturating_mul(12) > r.remaining() {
        return Err("eof");
    }
    let mut inventory: Vec<(u32, u64)> = Vec::with_capacity(inv_len);
    let mut inv_adena = 0u64;
    for _ in 0..inv_len {
        let item_id = r.read_u32()?;
        let count = r.read_u64()?;
        if count == 0 {
            return Err("inventory entry has zero count");
        }
        if inventory.iter().any(|&(id, _)| id == item_id) {
            return Err("duplicate inventory item_id");
        }
        if item_id == ADENA_ITEM_ID {
            inv_adena = count;
        }
        inventory.push((item_id, count));
    }
    if inv_adena != adena {
        return Err("bot adena inventory mismatch");
    }
    Ok(BotPersistRecord {
        bot_id,
        class_id,
        level,
        spot_id,
        hp,
        mp,
        x,
        y,
        z,
        exp,
        sp,
        adena,
        deaths,
        revision,
        inventory,
    })
}

pub fn encode_bot_chunk(chunk: &BotChunk, out: &mut Vec<u8>) -> Result<(), &'static str> {
    out.extend_from_slice(&chunk.chunk_id.to_le_bytes());
    out.extend_from_slice(&(chunk.bots.len() as u32).to_le_bytes());
    for bot in &chunk.bots {
        encode_bot_record(bot, out)?;
    }
    Ok(())
}

pub fn decode_bot_chunk(bytes: &[u8], max_chunk_bots: usize) -> Result<BotChunk, &'static str> {
    let mut r = Reader::new(bytes);
    let chunk_id = r.read_u32()?;
    let count = r.read_u32()? as usize;
    if count == 0 || count > max_chunk_bots {
        return Err("chunk bot count out of bounds");
    }
    // Minimum encoded BotPersistRecord is 68 bytes (0 inventory slots).
    if count.saturating_mul(68) > r.remaining() {
        return Err("eof");
    }
    let mut bots = Vec::with_capacity(count);
    for _ in 0..count {
        bots.push(decode_bot_record(&mut r)?);
    }
    if r.remaining() != 0 {
        return Err("trailing bytes in bot chunk");
    }
    Ok(BotChunk { chunk_id, bots })
}

/// Encodes one `WalBatch` into a self-framing CRC32 record:
/// `[magic:4][seq:8][payload_len:4][crc32:4][payload]`.
pub fn encode_wal_frame(batch: &WalBatch) -> Result<Vec<u8>, &'static str> {
    if batch.ops.len() > MAX_OPS_PER_BATCH {
        return Err("wal batch exceeds MAX_OPS_PER_BATCH");
    }
    let mut payload = Vec::with_capacity(20 + batch.ops.len() * 32);
    payload.extend_from_slice(&batch.seq.to_le_bytes());
    payload.extend_from_slice(&batch.tick.to_le_bytes());
    payload.extend_from_slice(&(batch.ops.len() as u32).to_le_bytes());
    for op in &batch.ops {
        match *op {
            WalOp::TransferAdena {
                from_bot_id,
                to_bot_id,
                amount,
            } => {
                payload.push(0);
                payload.extend_from_slice(&from_bot_id.to_le_bytes());
                payload.extend_from_slice(&to_bot_id.to_le_bytes());
                payload.extend_from_slice(&amount.to_le_bytes());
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
                payload.push(1);
                payload.extend_from_slice(&bot_id.to_le_bytes());
                payload.extend_from_slice(&hp.to_le_bytes());
                payload.extend_from_slice(&mp.to_le_bytes());
                payload.extend_from_slice(&x.to_le_bytes());
                payload.extend_from_slice(&y.to_le_bytes());
                payload.extend_from_slice(&z.to_le_bytes());
                payload.extend_from_slice(&deaths.to_le_bytes());
                payload.extend_from_slice(&spot_id.to_le_bytes());
            }
            WalOp::SetProgress {
                bot_id,
                class_id,
                level,
                exp,
                sp,
            } => {
                payload.push(2);
                payload.extend_from_slice(&bot_id.to_le_bytes());
                payload.extend_from_slice(&class_id.to_le_bytes());
                payload.extend_from_slice(&level.to_le_bytes());
                payload.extend_from_slice(&exp.to_le_bytes());
                payload.extend_from_slice(&sp.to_le_bytes());
            }
            WalOp::SetItem {
                bot_id,
                item_id,
                count,
            } => {
                payload.push(3);
                payload.extend_from_slice(&bot_id.to_le_bytes());
                payload.extend_from_slice(&item_id.to_le_bytes());
                payload.extend_from_slice(&count.to_le_bytes());
            }
        }
    }
    if payload.len() > MAX_WAL_PAYLOAD {
        return Err("wal payload exceeds MAX_WAL_PAYLOAD");
    }
    let crc = crc32_hash(&payload);
    let mut frame = Vec::with_capacity(20 + payload.len());
    frame.extend_from_slice(&WAL_MAGIC);
    frame.extend_from_slice(&batch.seq.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&crc.to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

fn decode_wal_payload(payload: &[u8]) -> Result<WalBatch, &'static str> {
    let mut r = Reader::new(payload);
    let seq = r.read_u64()?;
    let tick = r.read_u64()?;
    let op_count = r.read_u32()? as usize;
    if op_count > MAX_OPS_PER_BATCH {
        return Err("op_count exceeds MAX_OPS_PER_BATCH");
    }
    // Minimum encoded WalOp is 17 bytes (TransferAdena / SetItem).
    if op_count.saturating_mul(17) > r.remaining() {
        return Err("eof");
    }
    let mut ops = Vec::with_capacity(op_count);
    for _ in 0..op_count {
        let tag = r.read_u8()?;
        let op = match tag {
            0 => WalOp::TransferAdena {
                from_bot_id: r.read_u32()?,
                to_bot_id: r.read_u32()?,
                amount: r.read_u64()?,
            },
            1 => WalOp::UpdateVitals {
                bot_id: r.read_u32()?,
                hp: r.read_f32()?,
                mp: r.read_f32()?,
                x: r.read_i32()?,
                y: r.read_i32()?,
                z: r.read_i32()?,
                deaths: r.read_u32()?,
                spot_id: r.read_u16()?,
            },
            2 => WalOp::SetProgress {
                bot_id: r.read_u32()?,
                class_id: r.read_u16()?,
                level: r.read_u16()?,
                exp: r.read_u64()?,
                sp: r.read_u64()?,
            },
            3 => WalOp::SetItem {
                bot_id: r.read_u32()?,
                item_id: r.read_u32()?,
                count: r.read_u64()?,
            },
            _ => return Err("unknown wal op tag"),
        };
        ops.push(op);
    }
    if r.remaining() != 0 {
        return Err("trailing bytes in wal payload");
    }
    Ok(WalBatch { seq, tick, ops })
}

/// Panic-free WAL stream parser tolerating torn crash tails.
/// Returns `(valid_batches, valid_byte_prefix, had_torn_tail)`.
pub fn parse_wal_stream(data: &[u8]) -> (Vec<WalBatch>, usize, bool) {
    let mut batches = Vec::new();
    let mut offset = 0usize;
    let mut had_torn_tail = false;

    while offset < data.len() {
        if data.len() - offset < 20 {
            had_torn_tail = true;
            break;
        }
        if data[offset..offset + 4] != WAL_MAGIC {
            had_torn_tail = true;
            break;
        }
        let header_seq = u64::from_le_bytes(data[offset + 4..offset + 12].try_into().unwrap());
        let payload_len =
            u32::from_le_bytes(data[offset + 12..offset + 16].try_into().unwrap()) as usize;
        let expected_crc = u32::from_le_bytes(data[offset + 16..offset + 20].try_into().unwrap());

        if payload_len == 0 || payload_len > MAX_WAL_PAYLOAD {
            had_torn_tail = true;
            break;
        }
        let Some(frame_end) = offset.checked_add(20).and_then(|v| v.checked_add(payload_len)) else {
            had_torn_tail = true;
            break;
        };
        if frame_end > data.len() {
            had_torn_tail = true;
            break;
        }
        let payload = &data[offset + 20..frame_end];
        if crc32_hash(payload) != expected_crc {
            had_torn_tail = true;
            break;
        }
        let Ok(batch) = decode_wal_payload(payload) else {
            had_torn_tail = true;
            break;
        };
        if batch.seq != header_seq {
            had_torn_tail = true;
            break;
        }
        batches.push(batch);
        offset = frame_end;
    }

    (batches, offset, had_torn_tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_forged_counts_without_over_allocation() {
        // Forged 8-byte bot chunk claiming 1,000,000 bots must fail on remaining bytes check.
        let mut forged_chunk = Vec::new();
        forged_chunk.extend_from_slice(&0u32.to_le_bytes());
        forged_chunk.extend_from_slice(&1_000_000u32.to_le_bytes());
        assert_eq!(decode_bot_chunk(&forged_chunk, 2_000_000).unwrap_err(), "eof");

        // Forged 20-byte WAL payload claiming MAX_OPS_PER_BATCH ops must fail with eof.
        let mut forged_wal = Vec::new();
        forged_wal.extend_from_slice(&1u64.to_le_bytes());
        forged_wal.extend_from_slice(&1u64.to_le_bytes());
        forged_wal.extend_from_slice(&(MAX_OPS_PER_BATCH as u32).to_le_bytes());
        assert_eq!(decode_wal_payload(&forged_wal).unwrap_err(), "eof");
    }

    #[test]
    fn enforces_adena_inventory_consistency_vitals_and_caps() {
        // Desynced adena field vs inventory[57] must be rejected on decode.
        let mut bad = BotPersistRecord::new(0, 1, 10, 500);
        bad.adena = 1000;
        let mut buf = Vec::new();
        encode_bot_chunk(&BotChunk { chunk_id: 0, bots: vec![bad] }, &mut buf).unwrap();
        assert_eq!(decode_bot_chunk(&buf, 256).unwrap_err(), "bot adena inventory mismatch");

        // Duplicate item_id must be rejected on decode.
        let mut dup = BotPersistRecord::new(0, 1, 10, 0);
        dup.inventory.push((100, 1));
        dup.inventory.push((100, 2));
        buf.clear();
        encode_bot_chunk(&BotChunk { chunk_id: 0, bots: vec![dup] }, &mut buf).unwrap();
        assert_eq!(decode_bot_chunk(&buf, 256).unwrap_err(), "duplicate inventory item_id");

        // Zero-count inventory entry must be rejected on decode.
        let mut zero_item = BotPersistRecord::new(0, 1, 10, 0);
        zero_item.inventory.push((100, 0));
        buf.clear();
        encode_bot_chunk(&BotChunk { chunk_id: 0, bots: vec![zero_item] }, &mut buf).unwrap();
        assert_eq!(decode_bot_chunk(&buf, 256).unwrap_err(), "inventory entry has zero count");

        // Negative / NaN vitals must be rejected both on decode and apply_wal_op.
        let mut bad_vitals = BotPersistRecord::new(0, 1, 10, 0);
        bad_vitals.hp = -1.0;
        buf.clear();
        encode_bot_chunk(&BotChunk { chunk_id: 0, bots: vec![bad_vitals] }, &mut buf).unwrap();
        assert_eq!(decode_bot_chunk(&buf, 256).unwrap_err(), "invalid bot vitals");

        let mut bots = vec![
            BotPersistRecord::new(0, 1, 10, 1000),
            BotPersistRecord::new(1, 1, 10, 0),
        ];
        assert!(!apply_wal_op(&mut bots, &WalOp::UpdateVitals {
            bot_id: 0,
            hp: f32::NAN,
            mp: 50.0,
            x: 1,
            y: 2,
            z: 3,
            deaths: 5,
            spot_id: 9,
        }));
        assert_eq!(bots[0].revision, 0);
        assert!(!apply_wal_op(&mut bots, &WalOp::UpdateVitals {
            bot_id: 0,
            hp: -0.5,
            mp: 50.0,
            x: 1,
            y: 2,
            z: 3,
            deaths: 5,
            spot_id: 9,
        }));
        assert_eq!(bots[0].revision, 0);
        assert!(!apply_wal_op(&mut bots, &WalOp::SetItem {
            bot_id: 0,
            item_id: ADENA_ITEM_ID,
            count: l2_economy_verified::MAX_ADENA + 1,
        }));
        assert_eq!(bots[0].adena, 1000);

        // Sender with full 256 non-adena slots and adena field out of sync cannot duplicate adena.
        let mut full_sender = BotPersistRecord::new(0, 1, 10, 0);
        for i in 0..MAX_INVENTORY_SLOTS {
            full_sender.inventory.push((1000 + i as u32, 1));
        }
        full_sender.adena = 1000;
        let mut pair = vec![full_sender, BotPersistRecord::new(1, 1, 10, 0)];
        assert!(!apply_wal_op(&mut pair, &WalOp::TransferAdena {
            from_bot_id: 0,
            to_bot_id: 1,
            amount: 500,
        }));
        assert_eq!(pair[1].adena, 0);
    }
}
