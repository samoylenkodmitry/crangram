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
const MILLER_RABIN_BASES: [u32; 32] = [
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97,
    101, 103, 107, 109, 113, 127, 131,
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
