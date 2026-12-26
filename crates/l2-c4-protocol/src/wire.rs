//! Single-buffer L2 C4 wire encoder (`PacketWriter`) and zero-panic bounds-checked
//! decoder (`PacketReader`), plus `wire_d_bounded` / `wire_h_bounded`.

use std::fmt;

pub const MAX_UNSIGNED_D: u32 = u32::MAX;
pub const MAX_SIGNED_H: i16 = i16::MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    UnexpectedEof { offset: usize, needed: usize },
    UnterminatedString { offset: usize },
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            WireError::UnexpectedEof { offset, needed } => {
                write!(f, "unexpected EOF at offset {offset} (needed {needed} bytes)")
            }
            WireError::UnterminatedString { offset } => {
                write!(f, "string at {offset} has no terminator")
            }
        }
    }
}

impl std::error::Error for WireError {}

/// Clamps any finite `f64` to `[0, 0xFFFF_FFFF]` matching `src/Packet/WireD.js::bounded`.
#[inline]
pub fn wire_d_bounded(value: f64) -> u32 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    let floored = value.floor();
    if floored >= u32::MAX as f64 {
        u32::MAX
    } else {
        floored as u32
    }
}

/// Clamps any finite `f64` to `[0, 0x7FFF]` matching `src/Packet/WireH.js::bounded`.
#[inline]
pub fn wire_h_bounded(value: f64) -> i16 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    let floored = value.floor();
    if floored >= i16::MAX as f64 {
        i16::MAX
    } else {
        floored as i16
    }
}

/// Converts a JS numeric value to 32-bit little-endian wire representation matching
/// `src/Packet/Send.js::write(value, 4)` (`value > 0x7fffffff ? value - 0x100000000 : value`).
#[inline]
pub fn js_num_to_wire_i32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let trunc = value.trunc();
    if trunc > i32::MAX as f64 && trunc <= u32::MAX as f64 {
        (trunc as u32) as i32
    } else if trunc >= i32::MIN as f64 && trunc <= i32::MAX as f64 {
        trunc as i32
    } else {
        // Wrap modularly into 32-bit two's complement just like JS ToInt32.
        (trunc.rem_euclid(4_294_967_296.0) as u32) as i32
    }
}

/// Converts a JS numeric value to signed 16-bit LE matching `Send.js::write(value, 2)`.
#[inline]
pub fn js_num_to_wire_i16(value: f64) -> i16 {
    if !value.is_finite() {
        return 0;
    }
    let trunc = value.trunc();
    if trunc >= i16::MIN as f64 && trunc <= i16::MAX as f64 {
        trunc as i16
    } else {
        (trunc.rem_euclid(65_536.0) as u16) as i16
    }
}

/// Converts a JS numeric value to unsigned 8-bit matching `Send.js::write(value, 1)`.
#[inline]
pub fn js_num_to_wire_u8(value: f64) -> u8 {
    if !value.is_finite() {
        return 0;
    }
    (value.trunc().rem_euclid(256.0)) as u8
}

/// Single-allocation L2 C4 packet writer.
#[derive(Clone, Debug)]
pub struct PacketWriter {
    buf: Vec<u8>,
}

impl PacketWriter {
    #[inline]
    pub fn new(opcode: u8) -> Self {
        Self::with_capacity(opcode, 64)
    }

    #[inline]
    pub fn with_capacity(opcode: u8, capacity: usize) -> Self {
        let mut buf = Vec::with_capacity(capacity.max(16));
        buf.push(opcode);
        Self { buf }
    }

    #[inline]
    pub fn write_c(&mut self, value: u8) -> &mut Self {
        self.buf.push(value);
        self
    }

    #[inline]
    pub fn write_h(&mut self, value: i16) -> &mut Self {
        self.buf.extend_from_slice(&value.to_le_bytes());
        self
    }

    #[inline]
    pub fn write_h_u16(&mut self, value: u16) -> &mut Self {
        self.buf.extend_from_slice(&value.to_le_bytes());
        self
    }

    #[inline]
    pub fn write_d(&mut self, value: i32) -> &mut Self {
        self.buf.extend_from_slice(&value.to_le_bytes());
        self
    }

    #[inline]
    pub fn write_d_u32(&mut self, value: u32) -> &mut Self {
        self.buf.extend_from_slice(&value.to_le_bytes());
        self
    }

    #[inline]
    pub fn write_q(&mut self, value: i64) -> &mut Self {
        self.buf.extend_from_slice(&value.to_le_bytes());
        self
    }

    #[inline]
    pub fn write_f(&mut self, value: f64) -> &mut Self {
        self.buf.extend_from_slice(&value.to_le_bytes());
        self
    }

    #[inline]
    pub fn write_b(&mut self, bytes: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(bytes);
        self
    }

    /// Writes a UTF-16LE (UCS-2) NUL-terminated string matching `SendPacket::writeS`,
    /// omitting embedded NUL code units so receivers cannot truncate early and desync fields.
    #[inline]
    pub fn write_s(&mut self, text: &str) -> &mut Self {
        for code_unit in text.encode_utf16() {
            if code_unit != 0 {
                self.buf.extend_from_slice(&code_unit.to_le_bytes());
            }
        }
        self.buf.extend_from_slice(&[0u8, 0u8]);
        self
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Finalizes the packet with exact `SendPacket::fetchBuffer(checksum)` padding:
    /// 1. Pads to a 4-byte multiple with `0x00`.
    /// 2. If `checksum` is `true`, appends `4 + (len + 4) % 8` zero bytes.
    pub fn finish(mut self, checksum: bool) -> Vec<u8> {
        let rem4 = self.buf.len() % 4;
        if rem4 != 0 {
            self.buf.resize(self.buf.len() + (4 - rem4), 0);
        }
        if checksum {
            let extra = 4 + ((self.buf.len() + 4) % 8);
            self.buf.resize(self.buf.len() + extra, 0);
        }
        self.buf
    }
}

/// Strictly bounds-checked L2 C4 packet reader (skips leading opcode byte at offset 0).
#[derive(Clone, Debug)]
pub struct PacketReader<'a> {
    buf: &'a [u8],
    offset: usize,
}

impl<'a> PacketReader<'a> {
    #[inline]
    pub fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            offset: usize::from(!buf.is_empty()),
        }
    }

    #[inline]
    pub fn new_from_offset(buf: &'a [u8], offset: usize) -> Self {
        Self { buf, offset }
    }

    #[inline]
    pub fn opcode(&self) -> Option<u8> {
        self.buf.first().copied()
    }

    #[inline]
    pub fn offset(&self) -> usize {
        self.offset
    }

    #[inline]
    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.offset)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], WireError> {
        let end = self.offset.checked_add(N).ok_or(WireError::UnexpectedEof {
            offset: self.offset,
            needed: N,
        })?;
        if end > self.buf.len() {
            return Err(WireError::UnexpectedEof {
                offset: self.offset,
                needed: N,
            });
        }
        let mut arr = [0u8; N];
        arr.copy_from_slice(&self.buf[self.offset..end]);
        self.offset = end;
        Ok(arr)
    }

    #[inline]
    pub fn read_c(&mut self) -> Result<u8, WireError> {
        Ok(self.take::<1>()?[0])
    }

    #[inline]
    pub fn read_h(&mut self) -> Result<i16, WireError> {
        Ok(i16::from_le_bytes(self.take::<2>()?))
    }

    #[inline]
    pub fn read_d(&mut self) -> Result<i32, WireError> {
        Ok(i32::from_le_bytes(self.take::<4>()?))
    }

    #[inline]
    pub fn read_q(&mut self) -> Result<i64, WireError> {
        Ok(i64::from_le_bytes(self.take::<8>()?))
    }

    #[inline]
    pub fn read_f(&mut self) -> Result<f64, WireError> {
        Ok(f64::from_le_bytes(self.take::<8>()?))
    }

    #[inline]
    pub fn read_b(&mut self, len: usize) -> Result<&'a [u8], WireError> {
        let end = self.offset.checked_add(len).ok_or(WireError::UnexpectedEof {
            offset: self.offset,
            needed: len,
        })?;
        if end > self.buf.len() {
            return Err(WireError::UnexpectedEof {
                offset: self.offset,
                needed: len,
            });
        }
        let slice = &self.buf[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    /// Reads a NUL-terminated UTF-16LE string matching `ReceivePacket::readS` + `utils.stripNull`.
    pub fn read_s(&mut self) -> Result<String, WireError> {
        let start = self.offset;
        let mut i = start;
        let mut term = None;
        while i < self.buf.len().saturating_sub(1) {
            if self.buf[i] == 0x00 && self.buf[i + 1] == 0x00 {
                term = Some(i);
                break;
            }
            i += 2;
        }
        let end = term.ok_or(WireError::UnterminatedString { offset: start })?;
        let mut units = Vec::with_capacity((end - start) / 2);
        for pair in self.buf[start..end].as_chunks::<2>().0 {
            let u = u16::from_le_bytes([pair[0], pair[1]]);
            if u != 0 {
                units.push(u);
            }
        }
        self.offset = end + 2;
        Ok(String::from_utf16_lossy(&units))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_padding_matches_js_send_packet() {
        // ActionFailed: opcode 0x25 (1 byte) -> pad4 => 4 bytes -> + 4 + (4+4)%8 = 8 bytes
        let af = PacketWriter::new(0x25).finish(true);
        assert_eq!(af.len(), 8);
        assert_eq!(af[0], 0x25);
        assert!(af[1..].iter().all(|&b| b == 0));

        // AutoAttackStart(id=42): 1 + 4 = 5 -> pad4 => 8 -> + 4 + (8+4)%8 = 8 => 16 bytes
        let mut w = PacketWriter::new(0x2b);
        w.write_d(42);
        let buf = w.finish(true);
        assert_eq!(buf.len(), 16);
        assert_eq!(buf[0], 0x2b);
        assert_eq!(i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]), 42);

        // InitLS(checksum=false): 1 + 4 + 4 + 128 = 137 -> pad4 => 140 bytes
        let mut init = PacketWriter::new(0x00);
        init.write_d(1).write_d(0xc621).write_b(&[0xAA; 128]);
        assert_eq!(init.finish(false).len(), 140);
    }

    #[test]
    fn reader_roundtrip_and_unterminated_string() {
        let mut w = PacketWriter::new(0x4a);
        w.write_d(77)
            .write_h(-5)
            .write_c(0xFE)
            .write_f(123.5)
            .write_s("L2Solo")
            .write_b(&[1, 2, 3]);
        let raw = w.finish(true);
        let mut r = PacketReader::new(&raw);
        assert_eq!(r.opcode(), Some(0x4a));
        assert_eq!(r.read_d().unwrap(), 77);
        assert_eq!(r.read_h().unwrap(), -5);
        assert_eq!(r.read_c().unwrap(), 0xFE);
        assert_eq!(r.read_f().unwrap(), 123.5);
        assert_eq!(r.read_s().unwrap(), "L2Solo");
        assert_eq!(r.read_b(3).unwrap(), &[1, 2, 3]);

        // Unterminated UTF-16LE string must fail with exact offset.
        let bad = [0x4a, b'A', 0x00, b'B', 0x00];
        let mut br = PacketReader::new(&bad);
        assert_eq!(br.read_s(), Err(WireError::UnterminatedString { offset: 1 }));

        // Out-of-bounds and usize::MAX offsets must never panic or wrap.
        let mut max_off = PacketReader::new_from_offset(b"abc", usize::MAX);
        assert_eq!(
            max_off.read_s(),
            Err(WireError::UnterminatedString { offset: usize::MAX })
        );
        let mut oob_off = PacketReader::new_from_offset(b"abc", 99);
        assert_eq!(
            oob_off.read_s(),
            Err(WireError::UnterminatedString { offset: 99 })
        );
    }

    #[test]
    fn wire_bounded_clamping() {
        assert_eq!(wire_d_bounded(-10.0), 0);
        assert_eq!(wire_d_bounded(f64::NAN), 0);
        assert_eq!(wire_d_bounded(f64::INFINITY), 0);
        assert_eq!(wire_d_bounded(5_000_000_000.0), u32::MAX);
        assert_eq!(wire_d_bounded(42.9), 42);

        assert_eq!(wire_h_bounded(-5.0), 0);
        assert_eq!(wire_h_bounded(f64::NAN), 0);
        assert_eq!(wire_h_bounded(99_999.0), i16::MAX);
        assert_eq!(wire_h_bounded(123.8), 123);
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(18)]
    fn packet_reader_primitives_and_bounds() {
        let buf: [u8; 16] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let start: usize = kani::any();
        let slice = &buf[..len];

        let mut r = PacketReader::new_from_offset(slice, start);
        assert_eq!(r.opcode(), slice.first().copied());
        assert_eq!(r.offset(), start);
        assert_eq!(r.remaining(), len.saturating_sub(start));

        let kind: u8 = kani::any();
        match kind % 5 {
            0 => {
                let res = r.read_c();
                if let Some(end) = start.checked_add(1).filter(|&e| e <= len) {
                    assert_eq!(res, Ok(slice[start]));
                    assert_eq!(r.offset(), end);
                    kani::cover!(true, "valid read_c");
                } else {
                    assert_eq!(
                        res,
                        Err(WireError::UnexpectedEof {
                            offset: start,
                            needed: 1,
                        })
                    );
                    assert_eq!(r.offset(), start);
                    kani::cover!(start == usize::MAX, "read_c overflow");
                }
            }
            1 => {
                let res = r.read_h();
                if let Some(end) = start.checked_add(2).filter(|&e| e <= len) {
                    assert_eq!(res, Ok(i16::from_le_bytes([slice[start], slice[start + 1]])));
                    assert_eq!(r.offset(), end);
                    kani::cover!(true, "valid read_h");
                } else {
                    assert_eq!(
                        res,
                        Err(WireError::UnexpectedEof {
                            offset: start,
                            needed: 2,
                        })
                    );
                    assert_eq!(r.offset(), start);
                }
            }
            2 => {
                let res = r.read_d();
                if let Some(end) = start.checked_add(4).filter(|&e| e <= len) {
                    assert_eq!(
                        res,
                        Ok(i32::from_le_bytes([
                            slice[start],
                            slice[start + 1],
                            slice[start + 2],
                            slice[start + 3],
                        ]))
                    );
                    assert_eq!(r.offset(), end);
                    kani::cover!(true, "valid read_d");
                } else {
                    assert_eq!(
                        res,
                        Err(WireError::UnexpectedEof {
                            offset: start,
                            needed: 4,
                        })
                    );
                    assert_eq!(r.offset(), start);
                }
            }
            3 => {
                let res = r.read_f();
                if let Some(end) = start.checked_add(8).filter(|&e| e <= len) {
                    let expected = f64::from_le_bytes([
                        slice[start],
                        slice[start + 1],
                        slice[start + 2],
                        slice[start + 3],
                        slice[start + 4],
                        slice[start + 5],
                        slice[start + 6],
                        slice[start + 7],
                    ]);
                    assert_eq!(res.unwrap().to_bits(), expected.to_bits());
                    assert_eq!(r.offset(), end);
                    kani::cover!(true, "valid read_f");
                } else {
                    assert_eq!(
                        res,
                        Err(WireError::UnexpectedEof {
                            offset: start,
                            needed: 8,
                        })
                    );
                    assert_eq!(r.offset(), start);
                }
            }
            _ => {
                let n: usize = kani::any();
                let res = r.read_b(n);
                if let Some(end) = start.checked_add(n).filter(|&e| e <= len) {
                    assert_eq!(res, Ok(&slice[start..end]));
                    assert_eq!(r.offset(), end);
                    kani::cover!(n == 0, "valid read_b empty");
                    kani::cover!(n > 0, "valid read_b non-empty");
                } else {
                    assert_eq!(
                        res,
                        Err(WireError::UnexpectedEof {
                            offset: start,
                            needed: n,
                        })
                    );
                    assert_eq!(r.offset(), start);
                    kani::cover!(start.checked_add(n).is_none(), "read_b overflow");
                }
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn packet_reader_read_s_total_and_bounds() {
        let buf: [u8; 4] = kani::any();
        let len_choice: u8 = kani::any();
        let start_choice: u8 = kani::any();
        let len = match len_choice % 5 {
            0 => 0,
            1 => 1,
            2 => 2,
            3 => 3,
            _ => 4,
        };
        let start = match start_choice % 4 {
            0 => 0,
            1 => 1,
            2 => len,
            _ => usize::MAX,
        };
        // Exclude terminated buffers here so CBMC avoids symbolic String::from_utf16_lossy;
        // valid terminated strings are verified in `packet_reader_read_s_terminated_and_empty`.
        if start == 0 && len >= 2 {
            kani::assume(!(buf[0] == 0x00 && buf[1] == 0x00));
        }
        if start == 0 && len >= 4 {
            kani::assume(!(buf[2] == 0x00 && buf[3] == 0x00));
        }
        if start == 1 && len >= 3 {
            kani::assume(!(buf[1] == 0x00 && buf[2] == 0x00));
        }
        let slice = &buf[..len];

        let mut r = PacketReader::new_from_offset(slice, start);
        let res = r.read_s();
        assert_eq!(res, Err(WireError::UnterminatedString { offset: start }));
        assert_eq!(r.offset(), start);
        kani::cover!(len == 0, "empty slice unterminated");
        kani::cover!(len == 1, "odd 1-byte slice unterminated");
        kani::cover!(len == 2 && buf[0] == 0x01 && buf[1] == 0x00, "single zero byte not terminator");
        kani::cover!(start == usize::MAX, "usize::MAX offset unterminated");
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn packet_reader_read_s_terminated_and_empty() {
        let empty: bool = kani::any();
        if empty {
            let buf = [0x4au8, 0x00, 0x00];
            let mut r = PacketReader::new(&buf);
            let s = r.read_s().expect("empty NUL-terminated UTF-16LE string");
            assert!(s.is_empty());
            assert_eq!(r.offset(), 3);
            kani::cover!(true, "empty string advances past terminator");
        } else {
            let buf = [0x4au8, b'L', 0x00, 0x00, 0x00];
            let mut r = PacketReader::new(&buf);
            let s = r.read_s().expect("single-char UTF-16LE string");
            assert_eq!(s.as_bytes(), b"L");
            assert_eq!(r.offset(), 5);
            kani::cover!(true, "ASCII string decoded and advances past terminator");
        }
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn packet_writer_primitives_roundtrip() {
        let opcode: u8 = kani::any();
        let c: u8 = kani::any();
        let h: i16 = kani::any();
        let hu: u16 = kani::any();
        let d: i32 = kani::any();
        let du: u32 = kani::any();
        let f_bits: u64 = kani::any();
        let f = f64::from_bits(f_bits);
        let raw_b: [u8; 3] = kani::any();
        let checksum: bool = kani::any();

        let mut w = PacketWriter::new(opcode);
        w.write_c(c)
            .write_h(h)
            .write_h_u16(hu)
            .write_d(d)
            .write_d_u32(du)
            .write_f(f)
            .write_b(&raw_b);
        let raw_len = w.len();
        assert_eq!(raw_len, 25);
        assert!(!w.is_empty());

        let finished = w.finish(checksum);
        assert_eq!(finished.len() % 4, 0);
        if checksum {
            assert_eq!(finished.len(), 32);
            assert_eq!(finished.len() % 8, 0);
        } else {
            assert_eq!(finished.len(), 28);
        }
        for i in 25..finished.len() {
            assert_eq!(finished[i], 0);
        }

        let mut r = PacketReader::new(&finished);
        assert_eq!(r.opcode(), Some(opcode));
        assert_eq!(r.read_c(), Ok(c));
        assert_eq!(r.read_h(), Ok(h));
        assert_eq!(r.read_h().map(|v| v as u16), Ok(hu));
        assert_eq!(r.read_d(), Ok(d));
        assert_eq!(r.read_d().map(|v| v as u32), Ok(du));
        assert_eq!(r.read_f().unwrap().to_bits(), f_bits);
        assert_eq!(r.read_b(3), Ok(&raw_b[..]));

        kani::cover!(checksum, "writer roundtrip with checksum");
        kani::cover!(!checksum, "writer roundtrip without checksum");
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn packet_writer_finish_alignment() {
        let opcode: u8 = kani::any();
        let pad_case: u8 = kani::any();
        let checksum: bool = kani::any();
        let mut w = PacketWriter::new(opcode);
        // Covers both pad4 % 8 == 4 (extra = 4) and pad4 % 8 == 0 (extra = 8),
        // with both unaligned (rem4 = 1) and already 4-aligned (rem4 = 0) inputs.
        let (raw_len, pad4) = match pad_case % 4 {
            0 => (1, 4),
            1 => {
                w.write_c(1).write_h(1);
                (4, 4)
            }
            2 => {
                w.write_d(1);
                (5, 8)
            }
            _ => {
                w.write_d(1).write_h(1).write_c(1);
                (8, 8)
            }
        };
        assert_eq!(w.len(), raw_len);
        let finished = w.finish(checksum);
        assert_eq!(finished.len() % 4, 0);
        if checksum {
            let expected = if pad4 == 4 { 8 } else { 16 };
            assert_eq!(finished.len(), expected);
            assert_eq!(finished.len() % 8, 0);
            assert_eq!(&finished[finished.len() - 4..], &[0, 0, 0, 0]);
        } else {
            assert_eq!(finished.len(), pad4);
        }
        if raw_len < finished.len() {
            assert_eq!(finished[raw_len], 0);
        }
        kani::cover!(checksum && pad4 == 4, "checksum extra=4 from pad4=4");
        kani::cover!(checksum && pad4 == 8, "checksum extra=8 from pad4=8");
        kani::cover!(!checksum && raw_len == 1, "pad4 from 1 byte");
        kani::cover!(!checksum && raw_len == 5, "pad8 from 5 bytes");
    }

    #[kani::proof]
    #[kani::unwind(10)]
    fn packet_writer_write_s_roundtrip() {
        let empty: bool = kani::any();
        let mut w = PacketWriter::new(0x4a);
        if empty {
            w.write_s("");
            let raw = w.finish(false);
            assert_eq!(raw.len(), 4);
            assert_eq!(&raw[..4], &[0x4a, 0x00, 0x00, 0x00]);
            kani::cover!(true, "write_s empty");
        } else {
            w.write_s("L");
            let raw = w.finish(false);
            assert_eq!(raw.len(), 8);
            assert_eq!(&raw[..5], &[0x4a, b'L', 0x00, 0x00, 0x00]);
            kani::cover!(true, "write_s ASCII char");
        }
    }

    #[kani::proof]
    #[kani::unwind(1)]
    fn wire_bounded_clamps_all_f64() {
        let v: f64 = kani::any();

        let d = wire_d_bounded(v);
        if !v.is_finite() || v <= 0.0 {
            assert_eq!(d, 0);
        } else if v >= u32::MAX as f64 {
            assert_eq!(d, u32::MAX);
        } else {
            assert!((d as f64) <= v);
            assert!((d as f64) + 1.0 > v);
        }

        let h = wire_h_bounded(v);
        if !v.is_finite() || v <= 0.0 {
            assert_eq!(h, 0);
        } else if v >= i16::MAX as f64 {
            assert_eq!(h, i16::MAX);
        } else {
            assert!(h >= 0);
            assert!((h as f64) <= v);
            assert!((h as f64) + 1.0 > v);
        }

        kani::cover!(v.is_nan(), "NaN clamped to 0");
        kani::cover!(v == f64::INFINITY, "+Infinity clamped to 0");
        kani::cover!(v == f64::NEG_INFINITY, "-Infinity clamped to 0");
        kani::cover!(v < 0.0 && v.is_finite(), "negative finite clamped to 0");
        kani::cover!(v.is_finite() && v > 0.0 && v < i16::MAX as f64, "in-range value");
        kani::cover!(v.is_finite() && v > u32::MAX as f64, "overflow clamped to MAX");
    }
}
