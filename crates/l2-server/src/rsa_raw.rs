//! Pure-safe 1024-bit raw RSA (`#![forbid(unsafe_code)]`, zero external deps)
//! matching Lineage 2 Chronicle 4 LoginServer (`rsa-raw`) and `src/AccountName.js`.

use std::cmp::Ordering;

/// Fixed 1024-bit RSA modulus byte length.
pub const RSA_MODULUS_BYTES: usize = 128;
/// Standard RSA public exponent (`65537`).
pub const RSA_PUBLIC_EXPONENT: u32 = 65_537;
/// Maximum account name length in Lineage 2 C4 (`src/AccountName.js`).
pub const MAX_ACCOUNT_NAME_LEN: usize = 14;
/// Offset of the 14-byte account name field inside the decrypted 128-byte login block.
pub const LOGIN_USERNAME_OFFSET: usize = 0x62;
/// Offset of the 16-byte password field inside the decrypted 128-byte login block.
pub const LOGIN_PASSWORD_OFFSET: usize = 0x70;
/// Length of the password field inside the decrypted 128-byte login block.
pub const LOGIN_PASSWORD_LEN: usize = 16;

/// Genuine 1024-bit RSA modulus (`n = p * q`, MSB `0xe4`, exact 1024 bits, `e = 65537`).
const DEFAULT_MODULUS_BYTES: [u8; RSA_MODULUS_BYTES] = [
    0xe4, 0xf1, 0x8d, 0xfb, 0x10, 0xbc, 0xca, 0x9f, 0x6c, 0x3e, 0xc4, 0x79, 0x3a, 0x39, 0x70, 0xea,
    0x61, 0x76, 0x5a, 0x2d, 0x5b, 0xf9, 0xfd, 0x2a, 0x59, 0x5b, 0x26, 0xeb, 0x7c, 0xe7, 0xc3, 0xb9,
    0x2e, 0x91, 0x6b, 0x9d, 0x4e, 0x84, 0x02, 0xe2, 0x16, 0xe9, 0xb0, 0xbf, 0x70, 0x38, 0xbf, 0xff,
    0xfe, 0x90, 0x50, 0x00, 0x0c, 0x89, 0x35, 0xf1, 0xe1, 0x2d, 0x6a, 0xf7, 0x57, 0xaf, 0x87, 0x3a,
    0xf7, 0x98, 0x3e, 0x5c, 0xd6, 0x00, 0xf2, 0x0c, 0x8d, 0x84, 0xb8, 0x35, 0x09, 0x0d, 0x24, 0xb4,
    0xe1, 0xf8, 0x2b, 0xef, 0xc4, 0xb6, 0x55, 0xba, 0x93, 0xfd, 0xe8, 0x72, 0xe7, 0x84, 0xe6, 0x23,
    0x96, 0x50, 0x8d, 0xa0, 0x86, 0x5b, 0x86, 0x3b, 0xe1, 0x78, 0x52, 0xc8, 0xbf, 0x5e, 0xe3, 0xdd,
    0x45, 0x07, 0xdf, 0xf6, 0x08, 0x61, 0x20, 0x69, 0x1d, 0x8e, 0xcd, 0x91, 0x08, 0x78, 0x61, 0xdf,
];

/// Private exponent `d = e^-1 mod lcm(p - 1, q - 1)` paired with `DEFAULT_MODULUS_BYTES`.
const DEFAULT_PRIVATE_EXP_BYTES: [u8; RSA_MODULUS_BYTES] = [
    0x54, 0xec, 0x5d, 0x54, 0x42, 0x13, 0x25, 0xbe, 0x19, 0x32, 0xf7, 0x42, 0x58, 0x9c, 0xb2, 0x0b,
    0xde, 0xf7, 0x3d, 0xe0, 0x11, 0x7c, 0x1b, 0xb2, 0xb7, 0xce, 0x9e, 0x13, 0x40, 0x13, 0xe0, 0x80,
    0x32, 0x8b, 0xf2, 0xb5, 0x39, 0x48, 0xb2, 0xa1, 0x17, 0x0a, 0xbc, 0x6b, 0x66, 0xbf, 0x46, 0x49,
    0x39, 0x2e, 0x62, 0xde, 0x81, 0xc7, 0xeb, 0xe0, 0xbb, 0x3c, 0x53, 0xaf, 0x48, 0x31, 0x6e, 0x21,
    0x77, 0x9c, 0xcf, 0xba, 0xa2, 0x4f, 0x38, 0x12, 0xa9, 0xd3, 0x8e, 0xfe, 0xe2, 0x08, 0xbd, 0x0c,
    0x91, 0xb0, 0x21, 0xe8, 0xf7, 0x07, 0x08, 0x1f, 0x65, 0x26, 0x3b, 0x02, 0xb5, 0x76, 0x3e, 0xbd,
    0xd0, 0x5f, 0x15, 0xb8, 0xb5, 0x2e, 0xa7, 0xcb, 0x62, 0xd2, 0xdd, 0xb0, 0x61, 0x02, 0x97, 0xb8,
    0xe5, 0x1e, 0x05, 0x7c, 0x52, 0xcb, 0x83, 0x3e, 0xfb, 0x2a, 0x26, 0x2e, 0x96, 0xd1, 0xd6, 0xa1,
];

/// Arbitrary-precision unsigned integer stored as little-endian `u32` limbs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BigUint {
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
    /// Returns zero (`0`).
    pub fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    /// Constructs a `BigUint` from a `u32`.
    pub fn from_u32(v: u32) -> Self {
        if v == 0 {
            Self::zero()
        } else {
            Self { limbs: vec![v] }
        }
    }

    /// Returns `true` if `self == 0`.
    pub fn is_zero(&self) -> bool {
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

    /// Decodes a big-endian byte slice into a `BigUint`.
    pub fn from_be_bytes(bytes: &[u8]) -> Self {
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

    /// Encodes `self` into a big-endian byte vector of exact length `len` (left-padded with `0x00`).
    pub fn to_be_bytes_padded(&self, len: usize) -> Vec<u8> {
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

    /// Computes `self + other`.
    pub fn add(&self, other: &Self) -> Self {
        let max_len = self.limbs.len().max(other.limbs.len());
        let mut limbs = Vec::with_capacity(max_len + 1);
        let mut carry = 0u64;
        for i in 0..max_len {
            let a = u64::from(self.limbs.get(i).copied().unwrap_or(0));
            let b = u64::from(other.limbs.get(i).copied().unwrap_or(0));
            let sum = a + b + carry;
            limbs.push(sum as u32);
            carry = sum >> 32;
        }
        if carry != 0 {
            limbs.push(carry as u32);
        }
        let mut out = Self { limbs };
        out.trim();
        out
    }

    /// Computes `self - other`, saturating at `0` if `self < other`.
    pub fn sub(&self, other: &Self) -> Self {
        if self <= other {
            return Self::zero();
        }
        let mut out = self.clone();
        out.sub_assign(other);
        out
    }

    /// Computes `self * other`.
    pub fn mul(&self, other: &Self) -> Self {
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

    /// Computes `(quotient, remainder)` of `self / divisor`, or `None` when `divisor == 0`.
    pub fn div_rem(&self, divisor: &Self) -> Option<(Self, Self)> {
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

    /// Computes `(base ^ exp) mod modulus`, returning `None` when `modulus == 0`.
    pub fn mod_pow(base: &Self, exp: &Self, modulus: &Self) -> Option<Self> {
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
                let prod = result.mul(&cur);
                let (_, rem) = prod.div_rem(modulus)?;
                result = rem;
            }
            if bit_idx + 1 < exp_bits {
                let sq = cur.mul(&cur);
                let (_, rem) = sq.div_rem(modulus)?;
                cur = rem;
            }
        }
        Some(result)
    }
}

/// Applies the 4-step Lineage 2 C4 RSA modulus scrambler before sending `InitLS`.
pub fn scramble_modulus(modulus: &[u8; RSA_MODULUS_BYTES]) -> [u8; RSA_MODULUS_BYTES] {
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

/// Exact inverse of [`scramble_modulus`], restoring the raw 128-byte RSA modulus.
pub fn unscramble_modulus(scrambled: &[u8; RSA_MODULUS_BYTES]) -> [u8; RSA_MODULUS_BYTES] {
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

/// 1024-bit raw RSA keypair for Lineage 2 Chronicle 4 LoginServer credential blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthKeypair {
    pub modulus: [u8; RSA_MODULUS_BYTES],
    pub public_exp: u32,
    pub private_exp: [u8; RSA_MODULUS_BYTES],
    pub scrambled_modulus: [u8; RSA_MODULUS_BYTES],
}

impl Default for AuthKeypair {
    fn default() -> Self {
        Self::default_c4_keypair()
    }
}

impl AuthKeypair {
    /// Returns the verified built-in 1024-bit C4 RSA keypair (`e = 65537`).
    pub fn default_c4_keypair() -> Self {
        Self {
            modulus: DEFAULT_MODULUS_BYTES,
            public_exp: RSA_PUBLIC_EXPONENT,
            private_exp: DEFAULT_PRIVATE_EXP_BYTES,
            scrambled_modulus: scramble_modulus(&DEFAULT_MODULUS_BYTES),
        }
    }

    /// Raw RSA public-key transform (`m^e mod n`, zero padding).
    pub fn encrypt_raw(&self, plaintext: &[u8; RSA_MODULUS_BYTES]) -> [u8; RSA_MODULUS_BYTES] {
        let m = BigUint::from_be_bytes(plaintext);
        let e = BigUint::from_u32(self.public_exp);
        let n = BigUint::from_be_bytes(&self.modulus);
        let bytes = BigUint::mod_pow(&m, &e, &n)
            .map(|res| res.to_be_bytes_padded(RSA_MODULUS_BYTES))
            .unwrap_or_else(|| vec![0u8; RSA_MODULUS_BYTES]);
        let mut out = [0u8; RSA_MODULUS_BYTES];
        let copy_len = out.len().min(bytes.len());
        out[..copy_len].copy_from_slice(&bytes[..copy_len]);
        out
    }

    /// Raw RSA private-key transform (`c^d mod n`, zero padding).
    pub fn decrypt_raw(&self, ciphertext: &[u8; RSA_MODULUS_BYTES]) -> [u8; RSA_MODULUS_BYTES] {
        let c = BigUint::from_be_bytes(ciphertext);
        let d = BigUint::from_be_bytes(&self.private_exp);
        let n = BigUint::from_be_bytes(&self.modulus);
        let bytes = BigUint::mod_pow(&c, &d, &n)
            .map(|res| res.to_be_bytes_padded(RSA_MODULUS_BYTES))
            .unwrap_or_else(|| vec![0u8; RSA_MODULUS_BYTES]);
        let mut out = [0u8; RSA_MODULUS_BYTES];
        let copy_len = out.len().min(bytes.len());
        out[..copy_len].copy_from_slice(&bytes[..copy_len]);
        out
    }
}

/// Validates an L2 account name against `/^[A-Za-z0-9_]{1,14}$/` (`src/AccountName.js`).
pub fn is_valid_account_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ACCOUNT_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Extracts `(username, password)` from a decrypted 128-byte `AuthLogin` RSA block.
pub fn extract_credentials(decrypted: &[u8; RSA_MODULUS_BYTES]) -> Option<(String, String)> {
    let user_raw = &decrypted[LOGIN_USERNAME_OFFSET..LOGIN_USERNAME_OFFSET + MAX_ACCOUNT_NAME_LEN];
    let user_end = user_raw
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(user_raw.len());
    let username = std::str::from_utf8(&user_raw[..user_end]).ok()?;
    if !is_valid_account_name(username) {
        return None;
    }

    let pass_raw = &decrypted[LOGIN_PASSWORD_OFFSET..LOGIN_PASSWORD_OFFSET + LOGIN_PASSWORD_LEN];
    let pass_end = pass_raw
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(pass_raw.len());
    let password = std::str::from_utf8(&pass_raw[..pass_end])
        .ok()?
        .trim_matches(|c: char| c.is_ascii_whitespace());

    Some((username.to_string(), password.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_login_block(user: &[u8], pass: &[u8]) -> [u8; RSA_MODULUS_BYTES] {
        let mut block = [0u8; RSA_MODULUS_BYTES];
        let ulen = user.len().min(MAX_ACCOUNT_NAME_LEN);
        let plen = pass.len().min(LOGIN_PASSWORD_LEN);
        block[LOGIN_USERNAME_OFFSET..LOGIN_USERNAME_OFFSET + ulen].copy_from_slice(&user[..ulen]);
        block[LOGIN_PASSWORD_OFFSET..LOGIN_PASSWORD_OFFSET + plen].copy_from_slice(&pass[..plen]);
        block
    }

    #[test]
    fn scramble_and_unscramble_roundtrip_exactly() {
        let keypair = AuthKeypair::default_c4_keypair();
        assert_eq!(keypair.modulus[0] & 0x80, 0x80, "modulus must be full 1024-bit");
        let scrambled = scramble_modulus(&keypair.modulus);
        assert_ne!(scrambled, keypair.modulus);
        assert_eq!(unscramble_modulus(&scrambled), keypair.modulus);

        let pattern: [u8; RSA_MODULUS_BYTES] = std::array::from_fn(|i| (i as u8).wrapping_mul(17));
        assert_eq!(unscramble_modulus(&scramble_modulus(&pattern)), pattern);
    }

    #[test]
    fn biguint_arithmetic_and_div_rem_edge_cases() {
        let a = BigUint::from_u32(0xFFFF_FFFF);
        let b = BigUint::from_u32(2);
        let sum = a.add(&b);
        assert_eq!(sum.to_be_bytes_padded(8), vec![0, 0, 0, 1, 0, 0, 0, 1]);
        assert_eq!(sum.sub(&b), a);
        assert_eq!(b.sub(&a), BigUint::zero());
        let prod = a.mul(&b);
        let (q, r) = prod.div_rem(&a).unwrap();
        assert_eq!(q, b);
        assert!(r.is_zero());
        assert!(a.div_rem(&BigUint::zero()).is_none());
    }

    #[test]
    fn rsa_raw_roundtrips_multiple_credential_blocks() {
        let kp = AuthKeypair::default_c4_keypair();
        let cases = [
            (b"headless_1".as_slice(), b"pass1234".as_slice()),
            (b"A".as_slice(), b"x".as_slice()),
            (b"User_Name_1234".as_slice(), b"p@ss_w0rd_123456".as_slice()),
        ];

        for (user, pass) in cases {
            let mut block = make_login_block(user, pass);
            block[0x00] = 0x17;
            block[0x15] = 0x99;
            block[0x61] = 0x42;

            let cipher = kp.encrypt_raw(&block);
            assert_ne!(cipher, block);
            let decrypted = kp.decrypt_raw(&cipher);
            assert_eq!(decrypted, block);

            let (u, p) = extract_credentials(&decrypted).unwrap();
            assert_eq!(u.as_bytes(), user);
            assert_eq!(p.as_bytes(), pass);
        }
    }

    #[test]
    fn account_name_and_credential_validation_matches_c4_rules() {
        assert!(is_valid_account_name("headless_1"));
        assert!(is_valid_account_name("A_z_09_1234567"));
        assert!(!is_valid_account_name(""));
        assert!(!is_valid_account_name("123456789012345"));
        assert!(!is_valid_account_name("bad-name"));
        assert!(!is_valid_account_name("bad name"));
        assert!(!is_valid_account_name("user@host"));

        let ok_block = make_login_block(b"headless_1", b"  secret_pw \t");
        assert_eq!(
            extract_credentials(&ok_block),
            Some(("headless_1".to_string(), "secret_pw".to_string()))
        );

        let empty_user = make_login_block(b"", b"secret");
        assert_eq!(extract_credentials(&empty_user), None);

        let bad_sym = make_login_block(b"bad-name", b"secret");
        assert_eq!(extract_credentials(&bad_sym), None);

        let bad_space = make_login_block(b"bad name", b"secret");
        assert_eq!(extract_credentials(&bad_space), None);

        let mut non_utf8 = make_login_block(b"headless_1", b"secret");
        non_utf8[LOGIN_USERNAME_OFFSET] = 0xFF;
        assert_eq!(extract_credentials(&non_utf8), None);
    }
}
