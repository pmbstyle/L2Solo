//! Pure-safe IEEE 802.3 CRC32 (polynomial `0xEDB88320`), zero external dependencies.

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            if (c & 1) != 0 {
                c = 0xEDB8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// Incremental streaming IEEE CRC32 hasher.
#[derive(Clone, Debug)]
pub struct Crc32Hasher {
    state: u32,
}

impl Crc32Hasher {
    #[inline]
    pub const fn new() -> Self {
        Self { state: 0xFFFF_FFFF }
    }

    #[inline]
    pub fn update(&mut self, bytes: &[u8]) {
        let mut crc = self.state;
        for &b in bytes {
            let idx = ((crc ^ (b as u32)) & 0xFF) as usize;
            crc = CRC32_TABLE[idx] ^ (crc >> 8);
        }
        self.state = crc;
    }

    #[inline]
    pub const fn finalize(&self) -> u32 {
        !self.state
    }
}

impl Default for Crc32Hasher {
    fn default() -> Self {
        Self::new()
    }
}

/// One-shot IEEE CRC32 checksum.
#[inline]
pub fn crc32_hash(bytes: &[u8]) -> u32 {
    let mut hasher = Crc32Hasher::new();
    hasher.update(bytes);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ieee_crc32_standard_check_vector() {
        // Canonical IEEE 802.3 CRC32 check value for ASCII "123456789" is 0xCBF43926.
        assert_eq!(crc32_hash(b"123456789"), 0xCBF4_3926);
        let mut h = Crc32Hasher::new();
        h.update(b"1234");
        h.update(b"56789");
        assert_eq!(h.finalize(), 0xCBF4_3926);
    }
}
