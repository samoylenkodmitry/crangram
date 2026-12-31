//! Pure-Rust Telegram Passport cryptography (`https://core.telegram.org/passport`):
//! - AES-256-CBC encryption and decryption
//! - Per-value / per-file secret framing (`SHA-256`, `SHA-512`, `sum % 255 == 239`)
//! - 2FA cloud password PBKDF2-HMAC-SHA512 master secret derivation & protection
//! - RSA-OAEP-SHA1 (`MGF1-SHA1`) public-key encryption from PEM SPKI / PKCS#1 keys

use aes::{
    Aes256,
    cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit},
};
use hmac::Hmac;
use num_bigint::BigUint;
use sha1::{Digest as Sha1Digest, Sha1};
use sha2::{Sha256, Sha512};
use zeroize::Zeroize;

use crate::{CryptoError, constant_time_eq};

/// Telegram Passport secret byte-sum invariant (`sum(secret) % 255 == 239`).
pub const PASSPORT_SECRET_MOD: usize = 255;
/// Expected remainder for valid Telegram Passport 32-byte secrets.
pub const PASSPORT_SECRET_REM: usize = 239;
/// PBKDF2-HMAC-SHA512 iteration count specified by Telegram Passport.
pub const PASSPORT_PBKDF2_ITERS: u32 = 100_000;

/// Encrypted Telegram Passport value or credentials payload (`SecureData` / `SecureCredentialsEncrypted`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptedPassportData {
    /// AES-256-CBC ciphertext of `[padding || plaintext]`.
    pub data: Vec<u8>,
    /// `SHA-256(padding || plaintext)` integrity hash.
    pub data_hash: [u8; 32],
    /// Encrypted 32-byte secret (XORed with master-secret hash or RSA-OAEP encrypted for a bot).
    pub secret: Vec<u8>,
}

/// Computes `SHA-512(data)`.
#[must_use]
pub fn sha512(data: &[u8]) -> [u8; 64] {
    let mut h = Sha512::new();
    h.update(data);
    h.finalize().into()
}

/// Computes `PBKDF2-HMAC-SHA512(password, salt, iterations)` producing 64 derived bytes.
#[must_use]
pub fn pbkdf2_hmac_sha512(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 64] {
    let mut out = [0u8; 64];
    let _ = pbkdf2::pbkdf2::<Hmac<Sha512>>(password, salt, iterations, &mut out);
    out
}

/// Adjusts a 32-byte random secret so `sum(bytes) % 255 == 239` per Telegram Passport spec.
#[must_use]
pub fn normalize_passport_secret(mut secret: [u8; 32]) -> [u8; 32] {
    let sum: usize = secret.iter().map(|&b| usize::from(b)).sum();
    let rem = sum % PASSPORT_SECRET_MOD;
    let delta = (PASSPORT_SECRET_REM + PASSPORT_SECRET_MOD - rem) % PASSPORT_SECRET_MOD;
    let first = (usize::from(secret[0]) + delta) % PASSPORT_SECRET_MOD;
    secret[0] = u8::try_from(first).unwrap_or(0);
    secret
}

/// Returns `true` when `secret` satisfies Telegram Passport's checksum invariant.
#[must_use]
pub fn is_valid_passport_secret(secret: &[u8; 32]) -> bool {
    let sum: usize = secret.iter().map(|&b| usize::from(b)).sum();
    sum % PASSPORT_SECRET_MOD == PASSPORT_SECRET_REM
}

/// Computes Telegram's 64-bit `secure_secret_id` from a 32-byte Passport master secret.
#[must_use]
pub fn passport_secret_id(secret: &[u8; 32]) -> i64 {
    let hash: [u8; 32] = Sha256::digest(secret).into();
    i64::from_le_bytes([
        hash[0], hash[1], hash[2], hash[3], hash[4], hash[5], hash[6], hash[7],
    ])
}

/// Encrypts 16-byte-aligned `plaintext` with AES-256-CBC.
pub fn aes256_cbc_encrypt(
    key: &[u8; 32],
    iv: &[u8; 16],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if plaintext.is_empty() || !plaintext.len().is_multiple_of(16) {
        return Err(CryptoError::InvalidLength);
    }
    let cipher = Aes256::new(key.into());
    let mut out = vec![0u8; plaintext.len()];
    let mut prev = *iv;
    for (src, dst) in plaintext
        .as_chunks::<16>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<16>().0.iter_mut())
    {
        let mut block = [0u8; 16];
        for i in 0..16 {
            block[i] = src[i] ^ prev[i];
        }
        cipher.encrypt_block((&mut block).into());
        dst.copy_from_slice(&block);
        prev = block;
    }
    Ok(out)
}

/// Decrypts 16-byte-aligned `ciphertext` with AES-256-CBC.
pub fn aes256_cbc_decrypt(
    key: &[u8; 32],
    iv: &[u8; 16],
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(16) {
        return Err(CryptoError::InvalidLength);
    }
    let cipher = Aes256::new(key.into());
    let mut out = vec![0u8; ciphertext.len()];
    let mut prev = *iv;
    for (src, dst) in ciphertext
        .as_chunks::<16>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<16>().0.iter_mut())
    {
        let mut block = *src;
        cipher.decrypt_block((&mut block).into());
        for i in 0..16 {
            dst[i] = block[i] ^ prev[i];
        }
        prev = *src;
    }
    Ok(out)
}

/// Encrypts a 32-byte Passport master secret using PBKDF2-HMAC-SHA512 over `password` and `salt`.
pub fn encrypt_passport_master_secret(
    master_secret: &[u8; 32],
    password: &[u8],
    salt: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if !is_valid_passport_secret(master_secret) {
        return Err(CryptoError::InvalidKey);
    }
    let mut derived = pbkdf2_hmac_sha512(password, salt, PASSPORT_PBKDF2_ITERS);
    let mut key = [0u8; 32];
    let mut iv = [0u8; 16];
    key.copy_from_slice(&derived[..32]);
    iv.copy_from_slice(&derived[32..48]);
    let out = aes256_cbc_encrypt(&key, &iv, master_secret);
    derived.zeroize();
    key.zeroize();
    iv.zeroize();
    out
}

/// Decrypts and checksum-validates a 32-byte Passport master secret using `password` and `salt`.
pub fn decrypt_passport_master_secret(
    encrypted_secret: &[u8],
    password: &[u8],
    salt: &[u8],
) -> Result<[u8; 32], CryptoError> {
    if encrypted_secret.len() != 32 {
        return Err(CryptoError::InvalidLength);
    }
    let mut derived = pbkdf2_hmac_sha512(password, salt, PASSPORT_PBKDF2_ITERS);
    let mut key = [0u8; 32];
    let mut iv = [0u8; 16];
    key.copy_from_slice(&derived[..32]);
    iv.copy_from_slice(&derived[32..48]);
    let mut plain = aes256_cbc_decrypt(&key, &iv, encrypted_secret)?;
    derived.zeroize();
    key.zeroize();
    iv.zeroize();
    if plain.len() != 32 {
        plain.zeroize();
        return Err(CryptoError::InvalidLength);
    }
    let mut secret = [0u8; 32];
    secret.copy_from_slice(&plain);
    plain.zeroize();
    if !is_valid_passport_secret(&secret) {
        secret.zeroize();
        return Err(CryptoError::InvalidKey);
    }
    Ok(secret)
}

/// Encrypts a Passport value JSON payload with a fresh value secret and wraps that
/// value secret under `master_secret` for storage via `account.saveSecureValue`.
pub fn encrypt_passport_value(
    plaintext: &[u8],
    master_secret: &[u8; 32],
    raw_value_secret: [u8; 32],
    padding_rand: &[u8; 48],
) -> Result<EncryptedPassportData, CryptoError> {
    let mut value_secret = normalize_passport_secret(raw_value_secret);
    let (ciphertext, data_hash) = encrypt_padded_payload(plaintext, &value_secret, padding_rand)?;
    let encrypted_secret = xor_value_secret(&value_secret, master_secret, &data_hash);
    value_secret.zeroize();
    Ok(EncryptedPassportData {
        data: ciphertext,
        data_hash,
        secret: encrypted_secret.to_vec(),
    })
}

/// Unwraps a stored Passport value secret using `master_secret` and decrypts its payload.
pub fn decrypt_passport_value(
    ciphertext: &[u8],
    data_hash: &[u8; 32],
    encrypted_secret: &[u8],
    master_secret: &[u8; 32],
) -> Result<(Vec<u8>, [u8; 32]), CryptoError> {
    if encrypted_secret.len() != 32 {
        return Err(CryptoError::InvalidLength);
    }
    let mut enc = [0u8; 32];
    enc.copy_from_slice(encrypted_secret);
    let mut value_secret = xor_value_secret(&enc, master_secret, data_hash);
    if !is_valid_passport_secret(&value_secret) {
        value_secret.zeroize();
        return Err(CryptoError::InvalidKey);
    }
    let plaintext = decrypt_padded_payload(ciphertext, data_hash, &value_secret)?;
    Ok((plaintext, value_secret))
}

/// Encrypts `credentials_json` for a requesting Passport bot using a fresh credentials
/// secret wrapped under the bot's PEM RSA public key with RSA-OAEP-SHA1 (`SecureCredentialsEncrypted`).
pub fn encrypt_passport_credentials(
    credentials_json: &[u8],
    bot_public_key_pem: &str,
    raw_credentials_secret: [u8; 32],
    padding_rand: &[u8; 48],
    oaep_seed: &[u8; 20],
) -> Result<EncryptedPassportData, CryptoError> {
    let mut cred_secret = normalize_passport_secret(raw_credentials_secret);
    let (ciphertext, data_hash) =
        encrypt_padded_payload(credentials_json, &cred_secret, padding_rand)?;
    let rsa_secret = rsa_oaep_sha1_encrypt_pem(bot_public_key_pem, &cred_secret, oaep_seed)?;
    cred_secret.zeroize();
    Ok(EncryptedPassportData {
        data: ciphertext,
        data_hash,
        secret: rsa_secret,
    })
}

/// Parses an RSA public key from PEM (SPKI `PUBLIC KEY` or PKCS#1 `RSA PUBLIC KEY`)
/// and encrypts `message` using RFC 8017 RSAES-OAEP with SHA-1 and MGF1-SHA1.
pub fn rsa_oaep_sha1_encrypt_pem(
    pem: &str,
    message: &[u8],
    seed: &[u8; 20],
) -> Result<Vec<u8>, CryptoError> {
    let der = decode_pem_der(pem).ok_or(CryptoError::InvalidKey)?;
    let (n, e) = parse_rsa_public_key_der(&der).ok_or(CryptoError::InvalidKey)?;
    rsa_oaep_sha1_encrypt(&n, &e, message, seed)
}

/// Encrypts `message` under RSA public key `(n, e)` using RFC 8017 RSAES-OAEP (SHA-1 / MGF1-SHA1).
pub fn rsa_oaep_sha1_encrypt(
    n: &BigUint,
    e: &BigUint,
    message: &[u8],
    seed: &[u8; 20],
) -> Result<Vec<u8>, CryptoError> {
    const H_LEN: usize = 20;
    let k = n.to_bytes_be().len();
    if k < 2 * H_LEN + 2 || message.len() > k - 2 * H_LEN - 2 {
        return Err(CryptoError::InvalidLength);
    }

    let l_hash: [u8; H_LEN] = Sha1::digest(b"").into();
    let ps_len = k - message.len() - 2 * H_LEN - 2;
    let mut db = Vec::with_capacity(k - H_LEN - 1);
    db.extend_from_slice(&l_hash);
    db.resize(H_LEN + ps_len, 0);
    db.push(0x01);
    db.extend_from_slice(message);

    let db_mask = mgf1_sha1(seed, db.len());
    for (b, m) in db.iter_mut().zip(&db_mask) {
        *b ^= *m;
    }

    let seed_mask = mgf1_sha1(&db, H_LEN);
    let mut masked_seed = *seed;
    for (b, m) in masked_seed.iter_mut().zip(&seed_mask) {
        *b ^= *m;
    }

    let mut em = Vec::with_capacity(k);
    em.push(0x00);
    em.extend_from_slice(&masked_seed);
    em.extend_from_slice(&db);

    let m = BigUint::from_bytes_be(&em);
    if &m >= n {
        return Err(CryptoError::InvalidKey);
    }
    let c = m.modpow(e, n);
    let raw = c.to_bytes_be();
    if raw.len() > k {
        return Err(CryptoError::CipherError);
    }
    let mut out = vec![0u8; k - raw.len()];
    out.extend_from_slice(&raw);
    Ok(out)
}

fn encrypt_padded_payload(
    plaintext: &[u8],
    secret: &[u8; 32],
    padding_rand: &[u8; 48],
) -> Result<(Vec<u8>, [u8; 32]), CryptoError> {
    let rem = plaintext.len() % 16;
    let mut pad_len = 32 + ((16 - rem) % 16);
    if pad_len < 32 {
        pad_len += 16;
    }
    let mut padded = Vec::with_capacity(pad_len + plaintext.len());
    padded.push(u8::try_from(pad_len).map_err(|_| CryptoError::InvalidPadding)?);
    padded.extend_from_slice(&padding_rand[..pad_len - 1]);
    padded.extend_from_slice(plaintext);

    let data_hash: [u8; 32] = Sha256::digest(&padded).into();
    let mut secret_input = [0u8; 64];
    secret_input[..32].copy_from_slice(secret);
    secret_input[32..].copy_from_slice(&data_hash);
    let mut secret_hash = sha512(&secret_input);
    let mut key = [0u8; 32];
    let mut iv = [0u8; 16];
    key.copy_from_slice(&secret_hash[..32]);
    iv.copy_from_slice(&secret_hash[32..48]);

    let ciphertext = aes256_cbc_encrypt(&key, &iv, &padded);
    padded.zeroize();
    secret_input.zeroize();
    secret_hash.zeroize();
    key.zeroize();
    iv.zeroize();
    Ok((ciphertext?, data_hash))
}

fn decrypt_padded_payload(
    ciphertext: &[u8],
    expected_hash: &[u8; 32],
    secret: &[u8; 32],
) -> Result<Vec<u8>, CryptoError> {
    let mut secret_input = [0u8; 64];
    secret_input[..32].copy_from_slice(secret);
    secret_input[32..].copy_from_slice(expected_hash);
    let mut secret_hash = sha512(&secret_input);
    let mut key = [0u8; 32];
    let mut iv = [0u8; 16];
    key.copy_from_slice(&secret_hash[..32]);
    iv.copy_from_slice(&secret_hash[32..48]);

    let mut padded = aes256_cbc_decrypt(&key, &iv, ciphertext)?;
    secret_input.zeroize();
    secret_hash.zeroize();
    key.zeroize();
    iv.zeroize();

    let actual_hash: [u8; 32] = Sha256::digest(&padded).into();
    if !constant_time_eq(&actual_hash, expected_hash) {
        padded.zeroize();
        return Err(CryptoError::MsgKeyMismatch);
    }
    let pad_len = usize::from(*padded.first().ok_or(CryptoError::InvalidPadding)?);
    if pad_len < 32 || pad_len > padded.len() {
        padded.zeroize();
        return Err(CryptoError::InvalidPadding);
    }
    let plain = padded[pad_len..].to_vec();
    padded.zeroize();
    Ok(plain)
}

fn xor_value_secret(
    input_secret: &[u8; 32],
    master_secret: &[u8; 32],
    data_hash: &[u8; 32],
) -> [u8; 32] {
    let mut buf = [0u8; 64];
    buf[..32].copy_from_slice(master_secret);
    buf[32..].copy_from_slice(data_hash);
    let mut mask: [u8; 32] = Sha256::digest(buf).into();
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = input_secret[i] ^ mask[i];
    }
    buf.zeroize();
    mask.zeroize();
    out
}

fn mgf1_sha1(seed: &[u8], out_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(out_len);
    let mut counter = 0u32;
    while out.len() < out_len {
        let mut h = Sha1::new();
        h.update(seed);
        h.update(counter.to_be_bytes());
        let digest = h.finalize();
        let take = (out_len - out.len()).min(digest.len());
        out.extend_from_slice(&digest[..take]);
        counter = counter.wrapping_add(1);
    }
    out
}

fn decode_pem_der(pem: &str) -> Option<Vec<u8>> {
    let mut b64 = String::new();
    for line in pem.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("-----") {
            continue;
        }
        b64.push_str(trimmed);
    }
    if b64.is_empty() {
        return None;
    }
    decode_base64(&b64)
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let trimmed = input.trim().trim_end_matches('=');
    let mut vals = Vec::with_capacity(trimmed.len());
    for b in trimmed.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        vals.push(v);
    }
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    for chunk in vals.chunks(4) {
        let v0 = chunk[0];
        let v1 = chunk[1];
        out.push((v0 << 2) | (v1 >> 4));
        if let Some(&v2) = chunk.get(2) {
            out.push(((v1 & 0x0F) << 4) | (v2 >> 2));
            if let Some(&v3) = chunk.get(3) {
                out.push(((v2 & 0x03) << 6) | v3);
            }
        }
    }
    Some(out)
}

fn parse_rsa_public_key_der(der: &[u8]) -> Option<(BigUint, BigUint)> {
    let (tag, seq, _) = read_der_tlv(der)?;
    if tag != 0x30 {
        return None;
    }
    let (first_tag, first_val, rest) = read_der_tlv(seq)?;
    if first_tag == 0x02 {
        // PKCS#1 RSAPublicKey ::= SEQUENCE { modulus INTEGER, publicExponent INTEGER }
        let (exp_tag, exp_val, _) = read_der_tlv(rest)?;
        if exp_tag != 0x02 {
            return None;
        }
        return parse_modulus_exponent(first_val, exp_val);
    }
    if first_tag == 0x30 {
        // SubjectPublicKeyInfo ::= SEQUENCE { algorithm AlgorithmIdentifier, subjectPublicKey BIT STRING }
        let (bit_tag, bit_val, _) = read_der_tlv(rest)?;
        if bit_tag != 0x03 || bit_val.is_empty() || bit_val[0] != 0 {
            return None;
        }
        let inner = &bit_val[1..];
        let (inner_tag, inner_seq, _) = read_der_tlv(inner)?;
        if inner_tag != 0x30 {
            return None;
        }
        let (mod_tag, mod_val, inner_rest) = read_der_tlv(inner_seq)?;
        let (exp_tag, exp_val, _) = read_der_tlv(inner_rest)?;
        if mod_tag != 0x02 || exp_tag != 0x02 {
            return None;
        }
        return parse_modulus_exponent(mod_val, exp_val);
    }
    None
}

fn parse_modulus_exponent(mod_bytes: &[u8], exp_bytes: &[u8]) -> Option<(BigUint, BigUint)> {
    let n = BigUint::from_bytes_be(mod_bytes);
    let e = BigUint::from_bytes_be(exp_bytes);
    if n.bits() < 512 || e <= BigUint::from(1u8) {
        return None;
    }
    Some((n, e))
}

fn read_der_tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let &tag = input.first()?;
    let &len_byte = input.get(1)?;
    let (len, hdr) = if len_byte < 0x80 {
        (usize::from(len_byte), 2)
    } else {
        let count = usize::from(len_byte & 0x7F);
        if count == 0 || count > 4 || input.len() < 2 + count {
            return None;
        }
        let mut len = 0usize;
        for &b in &input[2..2 + count] {
            len = (len << 8) | usize::from(b);
        }
        (len, 2 + count)
    };
    let end = hdr.checked_add(len)?;
    if end > input.len() {
        return None;
    }
    Some((tag, &input[hdr..end], &input[end..]))
}
