//! 2-byte little-endian L2 C4 TCP packet framing and incremental stream splitter.

use std::fmt;

pub const HEADER_SIZE: usize = 2;
pub const MAX_FRAME: usize = 0xFFFF;
pub const MAX_PAYLOAD: usize = MAX_FRAME - HEADER_SIZE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    InvalidSize { declared: usize, actual: usize },
    PayloadTooLarge { payload_len: usize },
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            FrameError::InvalidSize { declared, actual } => {
                write!(f, "packet frame of {declared} B in {actual} B")
            }
            FrameError::PayloadTooLarge { payload_len } => {
                write!(
                    f,
                    "packet payload of {payload_len} B exceeds max frame {MAX_FRAME} B"
                )
            }
        }
    }
}

impl std::error::Error for FrameError {}

/// Checks if `payload` fits inside a single 2-byte-length L2 frame (`len + 2 <= 65535`).
#[inline]
pub fn fits_frame(payload: &[u8]) -> bool {
    payload.len() <= MAX_PAYLOAD
}

/// Frames `payload` with its 2-byte LE total length (`payload.len() + 2`).
/// Returns `None` if `payload.len() + 2 > 65535` (matching `Frame.pack`).
pub fn frame_packet(payload: &[u8]) -> Option<Vec<u8>> {
    let total = payload.len().checked_add(HEADER_SIZE)?;
    if total > MAX_FRAME {
        return None;
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&(total as u16).to_le_bytes());
    out.extend_from_slice(payload);
    Some(out)
}

/// Extracts the packet body from a framed buffer (matching `Frame.body`).
pub fn unframe_body(frame: &[u8]) -> Result<&[u8], FrameError> {
    if frame.len() < HEADER_SIZE {
        return Err(FrameError::InvalidSize {
            declared: 0,
            actual: frame.len(),
        });
    }
    let size = u16::from_le_bytes([frame[0], frame[1]]) as usize;
    if size < HEADER_SIZE || size > frame.len() {
        return Err(FrameError::InvalidSize {
            declared: size,
            actual: frame.len(),
        });
    }
    Ok(&frame[HEADER_SIZE..size])
}

/// Incremental TCP chunk splitter matching `src/Server.js::packetReceiver`.
#[derive(Clone, Debug, Default)]
pub struct TcpStreamFramer {
    pending: Vec<u8>,
    read_pos: usize,
}

impl TcpStreamFramer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pending_bytes(&self) -> usize {
        self.pending.len().saturating_sub(self.read_pos)
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.read_pos = 0;
    }

    /// Appends an incoming TCP `chunk` and drains all complete frames (including their 2-byte
    /// length headers) into `out`. Returns `Err(invalid_size)` if a frame declares `size < 2`,
    /// clearing the buffer just like `Server.packetReceiver`.
    pub fn push_chunk(&mut self, chunk: &[u8], out: &mut Vec<Vec<u8>>) -> Result<(), u16> {
        if self.read_pos > 0 && self.read_pos >= self.pending.len() {
            self.pending.clear();
            self.read_pos = 0;
        }
        self.pending.extend_from_slice(chunk);

        while self.pending.len().saturating_sub(self.read_pos) >= HEADER_SIZE {
            let lo = self.pending[self.read_pos];
            let hi = self.pending[self.read_pos + 1];
            let packet_size = u16::from_le_bytes([lo, hi]);
            if (packet_size as usize) < HEADER_SIZE {
                self.clear();
                return Err(packet_size);
            }
            if self.pending.len().saturating_sub(self.read_pos) < packet_size as usize {
                break;
            }
            let end = self.read_pos + packet_size as usize;
            out.push(self.pending[self.read_pos..end].to_vec());
            self.read_pos = end;
        }

        if self.read_pos >= self.pending.len() {
            self.pending.clear();
            self.read_pos = 0;
        } else if self.read_pos >= 4096 {
            self.pending.drain(..self.read_pos);
            self.read_pos = 0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_unframe_and_oversize_guard() {
        let framed = frame_packet(&[0x25, 0, 0, 0]).unwrap();
        assert_eq!(framed, vec![6, 0, 0x25, 0, 0, 0]);
        assert_eq!(unframe_body(&framed).unwrap(), &[0x25, 0, 0, 0]);

        let max_payload = vec![0xABu8; MAX_PAYLOAD];
        let max_framed = frame_packet(&max_payload).unwrap();
        assert_eq!(max_framed.len(), MAX_FRAME);
        assert_eq!(&max_framed[0..2], &[0xFF, 0xFF]);
        assert_eq!(unframe_body(&max_framed).unwrap(), max_payload.as_slice());

        let p256 = vec![0xCDu8; 256];
        let f256 = frame_packet(&p256).unwrap();
        assert_eq!(&f256[0..2], &[2, 1]);
        assert_eq!(unframe_body(&f256).unwrap(), p256.as_slice());

        assert!(frame_packet(&vec![0u8; MAX_PAYLOAD + 1]).is_none());
        assert!(unframe_body(&[1, 0, 0x25]).is_err());
        assert!(unframe_body(&[10, 0, 0x25]).is_err());
    }

    #[test]
    fn tcp_stream_framer_handles_split_coalesced_and_invalid_frames() {
        let f1 = frame_packet(&[0x01, 10, 20, 30]).unwrap();
        let f2 = frame_packet(&[0x02, 40]).unwrap();
        let mut combined = Vec::new();
        combined.extend_from_slice(&f1);
        combined.extend_from_slice(&f2);

        let mut framer = TcpStreamFramer::new();
        let mut frames = Vec::new();
        // Feed 1 byte at a time.
        for &b in &combined {
            framer.push_chunk(&[b], &mut frames).unwrap();
        }
        assert_eq!(frames, vec![f1, f2]);
        assert_eq!(framer.pending_bytes(), 0);

        // Invalid size < 2 must fail and clear state.
        assert_eq!(framer.push_chunk(&[1, 0, 0xFF], &mut frames), Err(1));
        assert_eq!(framer.pending_bytes(), 0);
    }
}

// Kani bounded verification proofs for crates/l2-c4-protocol/src/framing.rs.
// Source read at 36ab0e5c8.
// Covers:
// - `HEADER_SIZE`, `MAX_FRAME`, `MAX_PAYLOAD` (lines 5-7)
// - `fits_frame` (lines 35-37)
// - `frame_packet` (lines 41-50)
// - `unframe_body` (lines 53-68)
// Bounds and assumptions:
// - Roundtrip and unframe harnesses quantify over arbitrary `[u8; 16]` buffers
//   with symbolic prefix length `len: usize` constrained to `len <= 16`.
// - Boundary harness checks concrete static payloads of length `MAX_PAYLOAD`
//   (65533) and `MAX_PAYLOAD + 1` (65534) without allocating oversize frames,
//   covering both `fits_frame` sides and `frame_packet` oversize rejection.
// - No stubs are used; every harness calls the production functions directly.
#[cfg(kani)]
mod proofs {
    use super::*;

    const MAX_BOUNDED_LEN: usize = 16;

    #[kani::proof]
    #[kani::unwind(20)]
    fn frame_and_unframe_roundtrip() {
        let buf: [u8; MAX_BOUNDED_LEN] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());

        let payload = &buf[..len];
        let framed = frame_packet(payload).expect("bounded payload must fit frame");
        let expected_total = len + HEADER_SIZE;
        assert_eq!(framed.len(), expected_total);
        assert_eq!(framed[0], (expected_total & 0xFF) as u8);
        assert_eq!(framed[1], (expected_total >> 8) as u8);
        assert_eq!(
            u16::from_le_bytes([framed[0], framed[1]]) as usize,
            expected_total
        );
        assert_eq!(unframe_body(&framed), Ok(payload));

        kani::cover!(len == 0, "empty payload roundtrip");
        kani::cover!(len == MAX_BOUNDED_LEN, "max bounded payload roundtrip");
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn frame_packet_size_boundary() {
        static AT_LIMIT: [u8; MAX_PAYLOAD] = [0u8; MAX_PAYLOAD];
        static OVER_LIMIT: [u8; MAX_PAYLOAD + 1] = [0u8; MAX_PAYLOAD + 1];

        let over: bool = kani::any();
        if over {
            assert!(!fits_frame(&OVER_LIMIT));
            assert!(frame_packet(&OVER_LIMIT).is_none());
            kani::cover!(true, "oversize payload rejected");
        } else {
            assert!(fits_frame(&AT_LIMIT));
            kani::cover!(true, "at MAX_PAYLOAD limit accepted by fits_frame");
        }
    }

    #[kani::proof]
    #[kani::unwind(20)]
    fn unframe_body_rejects_malformed_and_accepts_valid() {
        let buf: [u8; MAX_BOUNDED_LEN] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());

        let frame = &buf[..len];
        let res = unframe_body(frame);

        if len < HEADER_SIZE {
            assert_eq!(
                res,
                Err(FrameError::InvalidSize {
                    declared: 0,
                    actual: len,
                })
            );
            kani::cover!(true, "short header len < HEADER_SIZE");
        } else {
            let declared = u16::from_le_bytes([frame[0], frame[1]]) as usize;
            if declared < HEADER_SIZE {
                assert_eq!(
                    res,
                    Err(FrameError::InvalidSize {
                        declared,
                        actual: len,
                    })
                );
                kani::cover!(true, "declared size < HEADER_SIZE");
            } else if declared > len {
                assert_eq!(
                    res,
                    Err(FrameError::InvalidSize {
                        declared,
                        actual: len,
                    })
                );
                kani::cover!(true, "declared size > frame length");
            } else {
                assert_eq!(res, Ok(&frame[HEADER_SIZE..declared]));
                kani::cover!(declared == HEADER_SIZE, "valid empty body");
                kani::cover!(declared > HEADER_SIZE && declared <= len, "valid non-empty body");
            }
        }
    }
}
