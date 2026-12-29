//! Telegram 2FA SRP-6a (`PBKDF2-HMAC-SHA512` with 100,000 iterations and safe-prime ModPow).

use num_bigint::BigUint;
use num_traits::One;
use pbkdf2::pbkdf2_hmac;
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroize;

use crate::{CryptoError, dh};

const PBKDF2_ITERATIONS: u32 = 100_000;

/// Server-supplied parameters for Telegram's SRP-6a 2FA password check.
#[derive(Debug, Clone)]
pub struct SrpParams {
    /// First password salt (`salt1`, client salt).
    pub salt1: Vec<u8>,
    /// Second password salt (`salt2`, server salt).
    pub salt2: Vec<u8>,
    /// Generator `g` (must be in `2..=7` and satisfy quadratic-residue constraints for `p`).
    pub g: i32,
    /// Safe 2048-bit prime modulus `p` (big-endian).
    pub p: Vec<u8>,
    /// Server ephemeral public value `srp_B` (big-endian).
    pub srp_b: Vec<u8>,
    /// Server-assigned identifier echoed back in `inputCheckPasswordSRP`.
    pub srp_id: i64,
}

/// Client proof generated for Telegram's `inputCheckPasswordSRP`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrpProof {
    /// Client ephemeral public value `A = g^a mod p` (256-byte big-endian).
    pub a: [u8; 256],
    /// Client verification digest `M1`.
    pub m1: [u8; 32],
}

/// Computes the Telegram SRP-6a proof `(A, M1)` from `params`, `password`, and 256-byte `random_a`.
pub fn compute_srp_proof(
    params: &SrpParams,
    password: &[u8],
    random_a: &[u8; 256],
) -> Result<SrpProof, CryptoError> {
    let g_u32 = u32::try_from(params.g).map_err(|_| CryptoError::SrpInvalidParam)?;
    dh::validate_dh_prime(&params.p, g_u32).map_err(|_| CryptoError::SrpInvalidParam)?;

    let p = BigUint::from_bytes_be(&params.p);
    let g = BigUint::from(g_u32);
    let mut g_bytes = [0u8; 256];
    g_bytes[252..].copy_from_slice(&g_u32.to_be_bytes());

    let gb_raw = BigUint::from_bytes_be(&params.srp_b);
    let one = BigUint::one();
    if gb_raw <= one || gb_raw >= &p - &one {
        return Err(CryptoError::SrpInvalidParam);
    }
    let g_b = dh::biguint_to_256(&gb_raw).map_err(|_| CryptoError::SrpInvalidParam)?;

    let a = BigUint::from_bytes_be(random_a);
    if a == BigUint::from(0u32) {
        return Err(CryptoError::SrpInvalidParam);
    }

    let ga_big = g.modpow(&a, &p);
    let g_a = dh::biguint_to_256(&ga_big).map_err(|_| CryptoError::SrpInvalidParam)?;

    let u_bytes = hash_parts(&[&g_a, &g_b]);
    let u = BigUint::from_bytes_be(&u_bytes);
    if u == BigUint::from(0u32) {
        return Err(CryptoError::SrpInvalidParam);
    }

    let mut x_bytes = compute_ph2(password, &params.salt1, &params.salt2);
    let x = BigUint::from_bytes_be(&x_bytes);
    x_bytes.zeroize();

    let v = g.modpow(&x, &p);
    let k_bytes = hash_parts(&[&params.p, &g_bytes]);
    let k = BigUint::from_bytes_be(&k_bytes);
    let kv = (k * v) % &p;

    let t = if gb_raw >= kv {
        &gb_raw - &kv
    } else {
        (&gb_raw + &p) - &kv
    };
    if t == BigUint::from(0u32) {
        return Err(CryptoError::SrpInvalidParam);
    }

    let exp = &a + (&u * &x);
    let sa_big = t.modpow(&exp, &p);
    let mut s_a = dh::biguint_to_256(&sa_big).map_err(|_| CryptoError::SrpInvalidParam)?;
    let mut k_a = hash_parts(&[&s_a]);
    s_a.zeroize();

    let hp = hash_parts(&[&params.p]);
    let hg = hash_parts(&[&g_bytes]);
    let mut hp_xor_hg = [0u8; 32];
    for ((out, &bp), &bg) in hp_xor_hg.iter_mut().zip(hp.iter()).zip(hg.iter()) {
        *out = bp ^ bg;
    }
    let h_salt1 = hash_parts(&[&params.salt1]);
    let h_salt2 = hash_parts(&[&params.salt2]);
    let m1 = hash_parts(&[&hp_xor_hg, &h_salt1, &h_salt2, &g_a, &g_b, &k_a]);
    k_a.zeroize();

    Ok(SrpProof { a: g_a, m1 })
}

/// Computes the Telegram 2FA verifier `v = g^x mod p` (256-byte big-endian) for setting
/// or changing a two-step verification password (`account.passwordInputSettings`).
pub fn compute_new_password_hash(
    salt1: &[u8],
    salt2: &[u8],
    g: i32,
    p_bytes: &[u8],
    password: &[u8],
) -> Result<[u8; 256], CryptoError> {
    let g_u32 = u32::try_from(g).map_err(|_| CryptoError::SrpInvalidParam)?;
    dh::validate_dh_prime(p_bytes, g_u32).map_err(|_| CryptoError::SrpInvalidParam)?;
    let p = BigUint::from_bytes_be(p_bytes);
    let g = BigUint::from(g_u32);
    let mut x_bytes = compute_ph2(password, salt1, salt2);
    let x = BigUint::from_bytes_be(&x_bytes);
    x_bytes.zeroize();
    let v = g.modpow(&x, &p);
    dh::biguint_to_256(&v).map_err(|_| CryptoError::SrpInvalidParam)
}

fn compute_ph2(password: &[u8], salt1: &[u8], salt2: &[u8]) -> [u8; 32] {
    let mut inner = salted_hash(password, salt1);
    let mut ph1 = salted_hash(&inner, salt2);
    inner.zeroize();

    let mut derived = [0u8; 64];
    pbkdf2_hmac::<Sha512>(&ph1, salt1, PBKDF2_ITERATIONS, &mut derived);
    ph1.zeroize();

    let ph2 = salted_hash(&derived, salt2);
    derived.zeroize();
    ph2
}

fn salted_hash(data: &[u8], salt: &[u8]) -> [u8; 32] {
    hash_parts(&[salt, data, salt])
}

fn hash_parts(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}
