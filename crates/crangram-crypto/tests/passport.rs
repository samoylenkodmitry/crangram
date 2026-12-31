//! Integration tests for pure-Rust Telegram Passport cryptography (`README.md:1137`).

use crangram_crypto::{
    CryptoError, decrypt_passport_master_secret, decrypt_passport_value,
    encrypt_passport_credentials, encrypt_passport_master_secret, encrypt_passport_value,
    is_valid_passport_secret, normalize_passport_secret, passport_secret_id,
    rsa_oaep_sha1_encrypt_pem,
};
use num_bigint::BigUint;
use sha1::{Digest as Sha1Digest, Sha1};

fn sample_rsa_2048_pem_and_private() -> (String, BigUint, BigUint) {
    // Deterministic 1024-bit RSA keypair from two verified 512-bit primes for round-trip OAEP proof.
    let p = BigUint::parse_bytes(
        b"80000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000123456789abd2b1",
        16,
    )
    .expect("p");
    let q = BigUint::parse_bytes(
        b"80000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000fedcba987654339",
        16,
    )
    .expect("q");
    let n = &p * &q;
    let e = BigUint::from(65537u32);
    let phi = (&p - 1u32) * (&q - 1u32);
    let d = modinv(&e, &phi).expect("invertible e");

    // Encode PKCS#1 RSAPublicKey DER inside PEM.
    let mod_der = der_integer(&n.to_bytes_be());
    let exp_der = der_integer(&e.to_bytes_be());
    let mut seq_body = Vec::new();
    seq_body.extend_from_slice(&mod_der);
    seq_body.extend_from_slice(&exp_der);
    let der = der_tlv(0x30, &seq_body);
    let pem = format!(
        "-----BEGIN RSA PUBLIC KEY-----\n{}\n-----END RSA PUBLIC KEY-----",
        encode_b64(&der)
    );
    (pem, n, d)
}

fn der_integer(be: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    if be.first().is_some_and(|&b| b & 0x80 != 0) {
        body.push(0);
    }
    body.extend_from_slice(be);
    der_tlv(0x02, &body)
}

fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if body.len() < 0x80 {
        out.push(body.len() as u8);
    } else if body.len() <= 0xFF {
        out.push(0x81);
        out.push(body.len() as u8);
    } else {
        out.push(0x82);
        out.push((body.len() >> 8) as u8);
        out.push((body.len() & 0xFF) as u8);
    }
    out.extend_from_slice(body);
    out
}

fn encode_b64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn modinv(a: &BigUint, m: &BigUint) -> Option<BigUint> {
    use num_bigint::BigInt;
    use num_traits::{One, Zero};
    let (mut old_r, mut r) = (BigInt::from(a.clone()), BigInt::from(m.clone()));
    let (mut old_s, mut s) = (BigInt::one(), BigInt::zero());
    while !r.is_zero() {
        let q = &old_r / &r;
        let next_r = &old_r - &q * &r;
        old_r = r;
        r = next_r;
        let next_s = &old_s - &q * &s;
        old_s = s;
        s = next_s;
    }
    if old_r != BigInt::one() {
        return None;
    }
    let m_signed = BigInt::from(m.clone());
    let pos = ((old_s % &m_signed) + &m_signed) % &m_signed;
    pos.to_biguint()
}

fn mgf1_sha1(seed: &[u8], out_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(out_len);
    let mut c = 0u32;
    while out.len() < out_len {
        let mut h = Sha1::new();
        h.update(seed);
        h.update(c.to_be_bytes());
        let d = h.finalize();
        let take = (out_len - out.len()).min(d.len());
        out.extend_from_slice(&d[..take]);
        c += 1;
    }
    out
}

#[test]
fn passport_master_secret_and_value_encryption_roundtrip_and_tamper_detection() {
    let master = normalize_passport_secret([0x42; 32]);
    assert!(is_valid_passport_secret(&master));
    assert_ne!(passport_secret_id(&master), 0);

    let enc_master =
        encrypt_passport_master_secret(&master, b"cloud-pass-2026", b"salt-bytes-123456")
            .expect("encrypt master secret");
    let dec_master =
        decrypt_passport_master_secret(&enc_master, b"cloud-pass-2026", b"salt-bytes-123456")
            .expect("decrypt master secret");
    assert_eq!(dec_master, master);
    assert_eq!(
        decrypt_passport_master_secret(&enc_master, b"wrong-password", b"salt-bytes-123456"),
        Err(CryptoError::InvalidKey)
    );

    let payload = br#"{"first_name":"Ada","last_name":"Lovelace","country_code":"GB"}"#;
    let encrypted = encrypt_passport_value(payload, &master, [0x11; 32], &[0x7A; 48])
        .expect("encrypt passport value");
    assert_eq!(encrypted.secret.len(), 32);

    let (decrypted, val_secret) = decrypt_passport_value(
        &encrypted.data,
        &encrypted.data_hash,
        &encrypted.secret,
        &master,
    )
    .expect("decrypt passport value");
    assert_eq!(decrypted, payload);
    assert!(is_valid_passport_secret(&val_secret));

    // Tampered ciphertext must fail SHA-256 verification.
    let mut bad_ct = encrypted.data.clone();
    bad_ct[0] ^= 0xFF;
    assert_eq!(
        decrypt_passport_value(&bad_ct, &encrypted.data_hash, &encrypted.secret, &master),
        Err(CryptoError::MsgKeyMismatch)
    );
}

#[test]
fn passport_rsa_oaep_sha1_encrypts_credentials_secret_for_bot_public_key() {
    let (pem, n, d) = sample_rsa_2048_pem_and_private();
    let msg = [0xAB; 32];
    let seed = [0x55; 20];
    let ct = rsa_oaep_sha1_encrypt_pem(&pem, &msg, &seed).expect("RSA-OAEP encrypt");
    assert_eq!(ct.len(), n.to_bytes_be().len());

    // Decrypt using private exponent d and verify OAEP unpadding recovers exact msg.
    let c = BigUint::from_bytes_be(&ct);
    let m = c.modpow(&d, &n);
    let raw = m.to_bytes_be();
    let k = n.to_bytes_be().len();
    let mut em = vec![0u8; k - raw.len()];
    em.extend_from_slice(&raw);
    assert_eq!(em[0], 0);
    let mut seed_out = em[1..21].to_vec();
    let mut db = em[21..].to_vec();
    let seed_mask = mgf1_sha1(&db, 20);
    for (b, m) in seed_out.iter_mut().zip(&seed_mask) {
        *b ^= *m;
    }
    assert_eq!(seed_out, seed);
    let db_mask = mgf1_sha1(&seed_out, db.len());
    for (b, m) in db.iter_mut().zip(&db_mask) {
        *b ^= *m;
    }
    let sep = db[20..]
        .iter()
        .position(|&b| b == 0x01)
        .expect("0x01 separator");
    assert_eq!(&db[20 + sep + 1..], &msg);

    // End-to-end credentials bundle encryption succeeds with valid PEM key.
    let bundle = encrypt_passport_credentials(
        br#"{"secure_data":{},"nonce":"n-1"}"#,
        &pem,
        [0x33; 32],
        &[0x99; 48],
        &seed,
    )
    .expect("encrypt credentials");
    assert_eq!(bundle.secret.len(), k);
    assert!(!bundle.data.is_empty());
}
