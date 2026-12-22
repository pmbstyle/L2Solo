//! Pure-safe Blowfish-ECB (L2 LoginServer 32-bit LE word layout) and L2 C4 rolling XOR cipher.

use std::fmt;

use crate::blowfish_tables::{INITIAL_P, INITIAL_S};

pub const BLOWFISH_BLOCK_SIZE: usize = 8;
pub const BLOWFISH_MAX_KEY_LEN: usize = 56;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoError {
    InvalidKeyLength(usize),
    UnalignedBlockLength(usize),
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            CryptoError::InvalidKeyLength(n) => {
                write!(f, "Blowfish key length {n} out of valid range 1..={BLOWFISH_MAX_KEY_LEN}")
            }
            CryptoError::UnalignedBlockLength(n) => {
                write!(f, "Blowfish data length {n} must be a multiple of 8 bytes")
            }
        }
    }
}

impl std::error::Error for CryptoError {}

/// Standard 16-round Blowfish key schedule (`#![forbid(unsafe_code)]`, zero OpenSSL dependency).
#[derive(Clone)]
pub struct BlowfishCipher {
    p: [u32; 18],
    s: [[u32; 256]; 4],
}

impl BlowfishCipher {
    pub fn new(key: &[u8]) -> Result<Self, CryptoError> {
        if key.is_empty() || key.len() > BLOWFISH_MAX_KEY_LEN {
            return Err(CryptoError::InvalidKeyLength(key.len()));
        }
        let mut p = INITIAL_P;
        let s = INITIAL_S;

        let mut j = 0usize;
        for pi in &mut p {
            let mut word = 0u32;
            for _ in 0..4 {
                word = (word << 8) | (key[j] as u32);
                j += 1;
                if j >= key.len() {
                    j = 0;
                }
            }
            *pi ^= word;
        }

        let mut cipher = Self { p, s };
        let mut l = 0u32;
        let mut r = 0u32;
        for i in (0..18).step_by(2) {
            (l, r) = cipher.encrypt_pair(l, r);
            cipher.p[i] = l;
            cipher.p[i + 1] = r;
        }
        for box_idx in 0..4 {
            for i in (0..256).step_by(2) {
                (l, r) = cipher.encrypt_pair(l, r);
                cipher.s[box_idx][i] = l;
                cipher.s[box_idx][i + 1] = r;
            }
        }
        Ok(cipher)
    }

    #[inline]
    fn f(&self, x: u32) -> u32 {
        let a = ((x >> 24) & 0xFF) as usize;
        let b = ((x >> 16) & 0xFF) as usize;
        let c = ((x >> 8) & 0xFF) as usize;
        let d = (x & 0xFF) as usize;
        (self.s[0][a].wrapping_add(self.s[1][b]) ^ self.s[2][c]).wrapping_add(self.s[3][d])
    }

    #[inline]
    fn encrypt_pair(&self, mut l: u32, mut r: u32) -> (u32, u32) {
        for i in (0..16).step_by(2) {
            l ^= self.p[i];
            r ^= self.f(l);
            r ^= self.p[i + 1];
            l ^= self.f(r);
        }
        l ^= self.p[16];
        r ^= self.p[17];
        (r, l)
    }

    #[inline]
    fn decrypt_pair(&self, mut l: u32, mut r: u32) -> (u32, u32) {
        for i in (2..=16).rev().step_by(2) {
            l ^= self.p[i + 1];
            r ^= self.f(l);
            r ^= self.p[i];
            l ^= self.f(r);
        }
        l ^= self.p[1];
        r ^= self.p[0];
        (r, l)
    }

    /// Encrypts L2 LoginServer payload in-place using 32-bit LE word ordering
    /// (byte-for-byte identical to `swap32 -> OpenSSL bf-ecb -> swap32`).
    pub fn encipher_l2_in_place(&self, data: &mut [u8]) -> Result<(), CryptoError> {
        if !data.len().is_multiple_of(BLOWFISH_BLOCK_SIZE) {
            return Err(CryptoError::UnalignedBlockLength(data.len()));
        }
        for block in data.as_chunks_mut::<BLOWFISH_BLOCK_SIZE>().0 {
            let l = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
            let r = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
            let (ol, or) = self.encrypt_pair(l, r);
            block[0..4].copy_from_slice(&ol.to_le_bytes());
            block[4..8].copy_from_slice(&or.to_le_bytes());
        }
        Ok(())
    }

    /// Decrypts L2 LoginServer payload in-place using 32-bit LE word ordering.
    pub fn decipher_l2_in_place(&self, data: &mut [u8]) -> Result<(), CryptoError> {
        if !data.len().is_multiple_of(BLOWFISH_BLOCK_SIZE) {
            return Err(CryptoError::UnalignedBlockLength(data.len()));
        }
        for block in data.as_chunks_mut::<BLOWFISH_BLOCK_SIZE>().0 {
            let l = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
            let r = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
            let (ol, or) = self.decrypt_pair(l, r);
            block[0..4].copy_from_slice(&ol.to_le_bytes());
            block[4..8].copy_from_slice(&or.to_le_bytes());
        }
        Ok(())
    }
}

pub fn blowfish_l2_encipher(key: &[u8], data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let cipher = BlowfishCipher::new(key)?;
    let mut out = data.to_vec();
    cipher.encipher_l2_in_place(&mut out)?;
    Ok(out)
}

pub fn blowfish_l2_decipher(key: &[u8], data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let cipher = BlowfishCipher::new(key)?;
    let mut out = data.to_vec();
    cipher.decipher_l2_in_place(&mut out)?;
    Ok(out)
}

/// Canonical Lineage 2 Chronicle 4 GameServer 8-byte rolling XOR stream cipher.
#[derive(Clone, Debug)]
pub struct C4XorCipher {
    in_key: [u8; 8],
    out_key: [u8; 8],
    enabled: bool,
}

impl C4XorCipher {
    pub fn new(initial_key: [u8; 8]) -> Self {
        Self {
            in_key: initial_key,
            out_key: initial_key,
            enabled: false,
        }
    }

    pub fn enable(&mut self) {
        self.enabled = true;
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    #[inline]
    fn advance_key(key: &mut [u8; 8], len: usize) {
        let old = u32::from_le_bytes([key[0], key[1], key[2], key[3]]);
        let next = old.wrapping_add(len as u32);
        key[0..4].copy_from_slice(&next.to_le_bytes());
    }

    pub fn decrypt_in_place(&mut self, data: &mut [u8]) {
        if !self.enabled || data.is_empty() {
            return;
        }
        let mut prev = 0u8;
        for (i, b) in data.iter_mut().enumerate() {
            let cur = *b;
            *b = cur ^ self.in_key[i & 7] ^ prev;
            prev = cur;
        }
        Self::advance_key(&mut self.in_key, data.len());
    }

    pub fn encrypt_in_place(&mut self, data: &mut [u8]) {
        if !self.enabled || data.is_empty() {
            return;
        }
        let mut prev = 0u8;
        for (i, b) in data.iter_mut().enumerate() {
            let enc = *b ^ self.out_key[i & 7] ^ prev;
            *b = enc;
            prev = enc;
        }
        Self::advance_key(&mut self.out_key, data.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_to_bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn blowfish_l2_matches_openssl_bf_ecb_vectors_byte_for_byte() {
        // Canonical OpenSSL bf-ecb + swap32 vectors generated from Node blowfish-ecb.
        let zero_enc = blowfish_l2_encipher(&[0u8; 8], &[0u8; 8]).unwrap();
        assert_eq!(zero_enc, hex_to_bytes("4597f94e78dd9861"));

        let k2 = hex_to_bytes("6b60cb5b82ce90b1cc2b6c556c6c6c6c");
        let p3 = hex_to_bytes("0102030405060708");
        assert_eq!(
            blowfish_l2_encipher(&k2, &p3).unwrap(),
            hex_to_bytes("569a83df25c8816a")
        );

        let l2_key = b"[;']94-31==-%&@!^+]\0";
        let p1 = hex_to_bytes("0b010203040000000000000000000000");
        let e1 = blowfish_l2_encipher(l2_key, &p1).unwrap();
        assert_eq!(e1, hex_to_bytes("99a55f0dd86cea71183028f621087eaf"));
        assert_eq!(blowfish_l2_decipher(l2_key, &e1).unwrap(), p1);

        let p2 = hex_to_bytes(
            "0301020304050607080000000000000000ea03000000000000000000000200000000000000000000",
        );
        let e2 = blowfish_l2_encipher(l2_key, &p2).unwrap();
        assert_eq!(
            e2,
            hex_to_bytes(
                "d29548de4084b1b923626f2679c33da4887bcaff59933c58731629088322f49a183028f621087eaf"
            )
        );
        assert_eq!(blowfish_l2_decipher(l2_key, &e2).unwrap(), p2);
    }

    #[test]
    fn blowfish_rejects_bad_key_and_unaligned_data() {
        assert_eq!(
            BlowfishCipher::new(&[]).err(),
            Some(CryptoError::InvalidKeyLength(0))
        );
        assert_eq!(
            BlowfishCipher::new(&[1u8; 57]).err(),
            Some(CryptoError::InvalidKeyLength(57))
        );
        assert_eq!(
            blowfish_l2_encipher(&[1u8; 8], &[0u8; 7]).err(),
            Some(CryptoError::UnalignedBlockLength(7))
        );
    }

    #[test]
    fn c4_xor_roundtrip_and_rolling_key() {
        let key = [0x94, 0x35, 0x00, 0x00, 0xA1, 0x6C, 0x54, 0x87];
        let mut server = C4XorCipher::new(key);
        let mut client = C4XorCipher::new(key);
        server.enable();
        client.enable();

        // Independent 2-packet exact-bytes C4 vector proving key[0..4] advances by packet length
        // while static key[4..8] stays unchanged.
        let mut pkt1 = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08];
        server.encrypt_in_place(&mut pkt1);
        assert_eq!(pkt1, [0x95, 0xA2, 0xA1, 0xA5, 0x01, 0x6B, 0x38, 0xB7]);
        client.decrypt_in_place(&mut pkt1);
        assert_eq!(pkt1, [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]);

        let mut pkt2 = [0x00; 8];
        server.encrypt_in_place(&mut pkt2);
        assert_eq!(pkt2, [0x9C, 0xA9, 0xA9, 0xA9, 0x08, 0x64, 0x30, 0xB7]);
        client.decrypt_in_place(&mut pkt2);
        assert_eq!(pkt2, [0x00; 8]);

        // Carry across byte boundary in key[0..4] without mutating key[4..8].
        let mut carry = C4XorCipher::new([0xFC, 0xFF, 0x00, 0x00, 0xA1, 0x6C, 0x54, 0x87]);
        carry.enable();
        let mut dummy = [0u8; 8];
        carry.encrypt_in_place(&mut dummy);
        let mut probe = [0u8; 8];
        carry.encrypt_in_place(&mut probe);
        // Key is now [0x04, 0x00, 0x01, 0x00, 0xA1, 0x6C, 0x54, 0x87] -> running XOR on zeros:
        // [0x04, 0x04, 0x05, 0x05, 0xA4, 0xC8, 0x9C, 0x1B]
        assert_eq!(probe, [0x04, 0x04, 0x05, 0x05, 0xA4, 0xC8, 0x9C, 0x1B]);

        for round in 0..8 {
            let orig: Vec<u8> = (0..(13 + round * 7)).map(|i| (i * 19 + round) as u8).collect();
            let mut buf = orig.clone();
            server.encrypt_in_place(&mut buf);
            assert_ne!(buf, orig);
            client.decrypt_in_place(&mut buf);
            assert_eq!(buf, orig);
        }
    }
}

// Kani bounded verification proofs for crates/l2-c4-protocol/src/crypto.rs.
// Source read at 36ab0e5c8.
// Covers:
// - `C4XorCipher` struct and methods (lines 160-215): `new`, `enable`,
//   `is_enabled`, `advance_key`, `decrypt_in_place`, `encrypt_in_place`.
// Bounds and assumptions:
// - `c4_xor_disabled_is_noop`: arbitrary `[u8; 8]` key, `[u8; 12]` buffer, and
//   symbolic length `len <= 12`.
// - `c4_xor_roundtrip_and_rolling_key`: arbitrary `[u8; 8]` key, two sequential
//   packets of up to 10 bytes each (`len1 <= 10`, `len2 <= 10`) so `i & 7`
//   wrapping and empty packets are both covered, plus cover for `u32` wraparound
//   on `key[0..4]`.
// - No stubs are used; every harness calls `C4XorCipher` directly.
#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(14)]
    fn c4_xor_disabled_is_noop() {
        let key: [u8; 8] = kani::any();
        let raw: [u8; 12] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= raw.len());

        let mut cipher = C4XorCipher::new(key);
        assert!(!cipher.is_enabled());

        let mut buf_enc = raw;
        let mut buf_dec = raw;
        cipher.encrypt_in_place(&mut buf_enc[..len]);
        cipher.decrypt_in_place(&mut buf_dec[..len]);

        assert_eq!(buf_enc, raw);
        assert_eq!(buf_dec, raw);
        assert_eq!(cipher.in_key, key);
        assert_eq!(cipher.out_key, key);

        // Enabling afterwards must match a freshly constructed enabled cipher.
        cipher.enable();
        assert!(cipher.is_enabled());
        let mut fresh = C4XorCipher::new(key);
        fresh.enable();

        let mut check_a = raw;
        let mut check_b = raw;
        cipher.encrypt_in_place(&mut check_a[..len]);
        fresh.encrypt_in_place(&mut check_b[..len]);
        assert_eq!(check_a, check_b);
        assert_eq!(cipher.out_key, fresh.out_key);

        kani::cover!(len == 0, "disabled empty packet");
        kani::cover!(len > 0, "disabled non-empty packet");
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn c4_xor_roundtrip_and_rolling_key() {
        let key: [u8; 8] = kani::any();
        let orig1: [u8; 10] = kani::any();
        let orig2: [u8; 10] = kani::any();
        let len1: usize = kani::any();
        let len2: usize = kani::any();
        kani::assume(len1 <= orig1.len());
        kani::assume(len2 <= orig2.len());

        let mut enc = C4XorCipher::new(key);
        let mut dec = C4XorCipher::new(key);
        enc.enable();
        dec.enable();

        let w0 = u32::from_le_bytes([key[0], key[1], key[2], key[3]]);

        let mut pkt1 = orig1;
        enc.encrypt_in_place(&mut pkt1[..len1]);
        dec.decrypt_in_place(&mut pkt1[..len1]);
        assert_eq!(&pkt1[..len1], &orig1[..len1]);

        let w1 = w0.wrapping_add(len1 as u32);
        assert_eq!(enc.out_key[0..4], w1.to_le_bytes());
        assert_eq!(dec.in_key[0..4], w1.to_le_bytes());
        assert_eq!(enc.out_key[4..8], key[4..8]);
        assert_eq!(dec.in_key[4..8], key[4..8]);
        assert_eq!(enc.in_key, key);
        assert_eq!(dec.out_key, key);

        let mut pkt2 = orig2;
        enc.encrypt_in_place(&mut pkt2[..len2]);
        dec.decrypt_in_place(&mut pkt2[..len2]);
        assert_eq!(&pkt2[..len2], &orig2[..len2]);

        let w2 = w1.wrapping_add(len2 as u32);
        assert_eq!(enc.out_key[0..4], w2.to_le_bytes());
        assert_eq!(dec.in_key[0..4], w2.to_le_bytes());
        assert_eq!(enc.out_key[4..8], key[4..8]);
        assert_eq!(dec.in_key[4..8], key[4..8]);
        assert_eq!(enc.in_key, key);
        assert_eq!(dec.out_key, key);

        kani::cover!(len1 == 0, "empty first packet");
        kani::cover!(len2 == 0, "empty second packet");
        kani::cover!(len1 > 8, "first packet wraps 8-byte key");
        kani::cover!(len2 > 8, "second packet wraps 8-byte key");
        kani::cover!(w1 < w0, "u32 rolling key wraparound");
    }
}
