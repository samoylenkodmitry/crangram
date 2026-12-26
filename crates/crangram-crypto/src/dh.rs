//! Diffie-Hellman key exchange, safe-prime validation, and MTProto auth key derivation.

use core::fmt;

use num_bigint::BigUint;
use num_integer::Integer;
use num_traits::{One, ToPrimitive, Zero};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{CryptoError, kdf};

const DH_PRIME_LEN: usize = 256;
const SAFETY_SHIFT_BITS: u64 = 2048 - 64;
const SMALL_PRIME_TABLE: [u32; 54] = [
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97,
    101, 103, 107, 109, 113, 127, 131, 137, 139, 149, 151, 157, 163, 167, 173, 179, 181, 191, 193,
    197, 199, 211, 223, 227, 229, 233, 239, 241, 251,
];
const MILLER_RABIN_BASES: [u32; 16] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53];
// Official Telegram 2048-bit DH safe prime from core.telegram.org/mtproto/samples-auth_key.
const KNOWN_DH_PRIME: [u8; DH_PRIME_LEN] = [
    0xC7, 0x1C, 0xAE, 0xB9, 0xC6, 0xB1, 0xC9, 0x04, 0x8E, 0x6C, 0x52, 0x2F, 0x70, 0xF1, 0x3F, 0x73,
    0x98, 0x0D, 0x40, 0x23, 0x8E, 0x3E, 0x21, 0xC1, 0x49, 0x34, 0xD0, 0x37, 0x56, 0x3D, 0x93, 0x0F,
    0x48, 0x19, 0x8A, 0x0A, 0xA7, 0xC1, 0x40, 0x58, 0x22, 0x94, 0x93, 0xD2, 0x25, 0x30, 0xF4, 0xDB,
    0xFA, 0x33, 0x6F, 0x6E, 0x0A, 0xC9, 0x25, 0x13, 0x95, 0x43, 0xAE, 0xD4, 0x4C, 0xCE, 0x7C, 0x37,
    0x20, 0xFD, 0x51, 0xF6, 0x94, 0x58, 0x70, 0x5A, 0xC6, 0x8C, 0xD4, 0xFE, 0x6B, 0x6B, 0x13, 0xAB,
    0xDC, 0x97, 0x46, 0x51, 0x29, 0x69, 0x32, 0x84, 0x54, 0xF1, 0x8F, 0xAF, 0x8C, 0x59, 0x5F, 0x64,
    0x24, 0x77, 0xFE, 0x96, 0xBB, 0x2A, 0x94, 0x1D, 0x5B, 0xCD, 0x1D, 0x4A, 0xC8, 0xCC, 0x49, 0x88,
    0x07, 0x08, 0xFA, 0x9B, 0x37, 0x8E, 0x3C, 0x4F, 0x3A, 0x90, 0x60, 0xBE, 0xE6, 0x7C, 0xF9, 0xA4,
    0xA4, 0xA6, 0x95, 0x81, 0x10, 0x51, 0x90, 0x7E, 0x16, 0x27, 0x53, 0xB5, 0x6B, 0x0F, 0x6B, 0x41,
    0x0D, 0xBA, 0x74, 0xD8, 0xA8, 0x4B, 0x2A, 0x14, 0xB3, 0x14, 0x4E, 0x0E, 0xF1, 0x28, 0x47, 0x54,
    0xFD, 0x17, 0xED, 0x95, 0x0D, 0x59, 0x65, 0xB4, 0xB9, 0xDD, 0x46, 0x58, 0x2D, 0xB1, 0x17, 0x8D,
    0x16, 0x9C, 0x6B, 0xC4, 0x65, 0xB0, 0xD6, 0xFF, 0x9C, 0xA3, 0x92, 0x8F, 0xEF, 0x5B, 0x9A, 0xE4,
    0xE4, 0x18, 0xFC, 0x15, 0xE8, 0x3E, 0xBE, 0xA0, 0xF8, 0x7F, 0xA9, 0xFF, 0x5E, 0xED, 0x70, 0x05,
    0x0D, 0xED, 0x28, 0x49, 0xF4, 0x7B, 0xF9, 0x59, 0xD9, 0x56, 0x85, 0x0C, 0xE9, 0x29, 0x85, 0x1F,
    0x0D, 0x81, 0x15, 0xF6, 0x35, 0xB1, 0x05, 0xEE, 0x2E, 0x4E, 0x15, 0xD0, 0x4B, 0x24, 0x54, 0xBF,
    0x6F, 0x4F, 0xAD, 0xF0, 0x34, 0xB1, 0x04, 0x03, 0x11, 0x9C, 0xD8, 0xE3, 0xB9, 0x2F, 0xCC, 0x5B,
];

/// A 2048-bit MTProto authorization key that zeroizes its contents on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct AuthKey([u8; DH_PRIME_LEN]);

impl AuthKey {
    /// Wraps a raw 256-byte authorization key.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; DH_PRIME_LEN]) -> Self {
        Self(bytes)
    }

    /// Borrows the raw 256-byte authorization key material.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DH_PRIME_LEN] {
        &self.0
    }

    /// Returns the 64-bit `auth_key_id` (`SHA-1(auth_key)[12..20]` interpreted as little-endian).
    #[must_use]
    pub fn id(&self) -> i64 {
        let digest = kdf::sha1(&self.0);
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&digest[12..20]);
        i64::from_le_bytes(raw)
    }

    /// Returns the 64-bit `auth_key_aux_hash` (`SHA-1(auth_key)[0..8]`).
    #[must_use]
    pub fn aux_hash(&self) -> [u8; 8] {
        let digest = kdf::sha1(&self.0);
        let mut aux = [0u8; 8];
        aux.copy_from_slice(&digest[..8]);
        aux
    }
}

impl fmt::Debug for AuthKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthKey")
            .field("id", &format_args!("{:#018x}", self.id().cast_unsigned()))
            .finish()
    }
}

/// Validates that `p` is a safe 2048-bit prime and `g` generates the prime-order subgroup.
pub fn validate_dh_prime(p: &[u8], g: u32) -> Result<(), CryptoError> {
    if p.len() != DH_PRIME_LEN || p[0] & 0x80 == 0 || p[DH_PRIME_LEN - 1] & 1 == 0 {
        return Err(CryptoError::InvalidDhPrime);
    }
    let prime = BigUint::from_bytes_be(p);
    validate_generator_residue(&prime, g)?;
    if kdf::constant_time_eq(p, &KNOWN_DH_PRIME) {
        return Ok(());
    }
    if !is_probable_prime(&prime) {
        return Err(CryptoError::InvalidDhPrime);
    }
    let one = BigUint::one();
    let q = (&prime - &one) >> 1;
    if !is_probable_prime(&q) {
        return Err(CryptoError::InvalidDhPrime);
    }
    Ok(())
}

/// Validates that `value` satisfies `1 < value < p - 1` and `2^1984 < value < p - 2^1984`.
pub fn validate_dh_public(value: &[u8], p: &[u8]) -> Result<(), CryptoError> {
    if value.is_empty() || p.len() != DH_PRIME_LEN || p[0] & 0x80 == 0 {
        return Err(CryptoError::InvalidDhExponent);
    }
    let prime = BigUint::from_bytes_be(p);
    let val = BigUint::from_bytes_be(value);
    let one = BigUint::one();
    let prime_minus_one = &prime - &one;
    if val <= one || val >= prime_minus_one {
        return Err(CryptoError::InvalidDhExponent);
    }
    let safety_min = BigUint::one() << SAFETY_SHIFT_BITS;
    let safety_max = &prime - &safety_min;
    if val <= safety_min || val >= safety_max {
        return Err(CryptoError::InvalidDhExponent);
    }
    Ok(())
}

/// Computes `g^private mod p` as a zero-padded 256-byte big-endian public value.
pub fn dh_compute_public(
    g: u32,
    private: &[u8; DH_PRIME_LEN],
    p: &[u8],
) -> Result<[u8; DH_PRIME_LEN], CryptoError> {
    if p.len() != DH_PRIME_LEN || p[0] & 0x80 == 0 {
        return Err(CryptoError::InvalidDhPrime);
    }
    let exp = BigUint::from_bytes_be(private);
    if g < 2 || exp.is_zero() {
        return Err(CryptoError::InvalidDhExponent);
    }
    let prime = BigUint::from_bytes_be(p);
    let public = BigUint::from(g).modpow(&exp, &prime);
    let out = biguint_to_256(&public)?;
    validate_dh_public(&out, p)?;
    Ok(out)
}

/// Computes the 256-byte shared Diffie-Hellman `AuthKey` from `peer_public^private mod p`.
pub fn dh_compute_shared(
    peer_public: &[u8],
    private: &[u8; DH_PRIME_LEN],
    p: &[u8],
) -> Result<AuthKey, CryptoError> {
    validate_dh_public(peer_public, p)?;
    let exp = BigUint::from_bytes_be(private);
    if exp.is_zero() {
        return Err(CryptoError::InvalidDhExponent);
    }
    let prime = BigUint::from_bytes_be(p);
    let peer = BigUint::from_bytes_be(peer_public);
    let shared = peer.modpow(&exp, &prime);
    let mut bytes = biguint_to_256(&shared)?;
    let key = AuthKey::from_bytes(bytes);
    bytes.zeroize();
    Ok(key)
}

/// Derives `(tmp_aes_key, tmp_aes_iv)` for decrypting MTProto `server_DH_params_ok`.
#[must_use]
pub fn server_dh_temp_key_iv(
    new_nonce: &[u8; 32],
    server_nonce: &[u8; 16],
) -> ([u8; 32], [u8; 32]) {
    let mut buf_ns = [0u8; 48];
    buf_ns[..32].copy_from_slice(new_nonce);
    buf_ns[32..].copy_from_slice(server_nonce);
    let h1 = kdf::sha1(&buf_ns);

    let mut buf_sn = [0u8; 48];
    buf_sn[..16].copy_from_slice(server_nonce);
    buf_sn[16..].copy_from_slice(new_nonce);
    let h2 = kdf::sha1(&buf_sn);

    let mut buf_nn = [0u8; 64];
    buf_nn[..32].copy_from_slice(new_nonce);
    buf_nn[32..].copy_from_slice(new_nonce);
    let h3 = kdf::sha1(&buf_nn);

    let mut key = [0u8; 32];
    key[..20].copy_from_slice(&h1);
    key[20..32].copy_from_slice(&h2[..12]);

    let mut iv = [0u8; 32];
    iv[..8].copy_from_slice(&h2[12..20]);
    iv[8..28].copy_from_slice(&h3);
    iv[28..32].copy_from_slice(&new_nonce[..4]);

    buf_ns.zeroize();
    buf_sn.zeroize();
    buf_nn.zeroize();
    (key, iv)
}

/// Computes `new_nonce_hash{1,2,3} = SHA-1(new_nonce || number || auth_key_aux_hash)[4..20]`.
#[must_use]
pub fn new_nonce_hash(new_nonce: &[u8; 32], number: u8, auth_key: &AuthKey) -> [u8; 16] {
    let mut buf = [0u8; 41];
    buf[..32].copy_from_slice(new_nonce);
    buf[32] = number;
    buf[33..41].copy_from_slice(&auth_key.aux_hash());
    let digest = kdf::sha1(&buf);
    buf.zeroize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[4..20]);
    out
}

pub(crate) fn biguint_to_256(value: &BigUint) -> Result<[u8; DH_PRIME_LEN], CryptoError> {
    let mut raw = value.to_bytes_be();
    if raw.len() > DH_PRIME_LEN {
        raw.zeroize();
        return Err(CryptoError::InvalidDhExponent);
    }
    let mut out = [0u8; DH_PRIME_LEN];
    out[DH_PRIME_LEN - raw.len()..].copy_from_slice(&raw);
    raw.zeroize();
    Ok(out)
}

fn validate_generator_residue(prime: &BigUint, g: u32) -> Result<(), CryptoError> {
    let rem = |m: u32| (prime % BigUint::from(m)).to_u32();
    let ok = match g {
        2 => rem(8) == Some(7),
        3 => rem(3) == Some(2),
        4 => true,
        5 => matches!(rem(5), Some(1 | 4)),
        6 => matches!(rem(24), Some(19 | 23)),
        7 => matches!(rem(7), Some(3 | 5 | 6)),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(CryptoError::InvalidDhPrime)
    }
}

fn is_probable_prime(n: &BigUint) -> bool {
    let one = BigUint::one();
    if n <= &one {
        return false;
    }
    for prime in SMALL_PRIME_TABLE {
        let p = BigUint::from(prime);
        if n == &p {
            return true;
        }
        if (n % &p).is_zero() {
            return false;
        }
    }
    let n_minus_one = n - &one;
    let mut d = n_minus_one.clone();
    let mut s = 0u32;
    while d.is_even() {
        d >>= 1;
        s += 1;
    }
    let two = BigUint::from(2u32);
    for base in MILLER_RABIN_BASES {
        let a = BigUint::from(base);
        if &a >= n {
            continue;
        }
        let mut x = a.modpow(&d, n);
        if x == one || x == n_minus_one {
            continue;
        }
        let mut witness = true;
        for _ in 1..s {
            x = x.modpow(&two, n);
            if x == n_minus_one {
                witness = false;
                break;
            }
        }
        if witness {
            return false;
        }
    }
    true
}
