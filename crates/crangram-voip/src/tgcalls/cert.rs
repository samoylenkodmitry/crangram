use crangram_crypto::{constant_time_eq, sha256};
use dimpl::DtlsCertificate;
use p256::{
    ecdsa::{Signature, SigningKey, signature::Signer},
    pkcs8::EncodePrivateKey,
};
use zeroize::Zeroizing;

use crate::tgcalls::TgCallsError;

const SECONDS_PER_DAY: u64 = 86_400;
const CERT_BACKDATE_SECS: u64 = SECONDS_PER_DAY;
const CERT_VALIDITY_SECS: u64 = 30 * SECONDS_PER_DAY;
const MAX_KEY_DERIVE_ATTEMPTS: u32 = 16;

const OID_EC_PUBLIC_KEY: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
const OID_SECP256R1: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
const OID_ECDSA_WITH_SHA256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02];
const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const OID_KEY_USAGE: &[u8] = &[0x55, 0x1D, 0x0F];
const OID_BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1D, 0x13];

/// Generates a deterministic self-signed ECDSA P-256 X.509 v3 DER certificate and PKCS#8 v1
/// private key from caller-supplied `entropy` and `now_unix_secs`.
///
/// Validity spans `[now_unix_secs - 1 day, now_unix_secs + 30 days]` and signatures use RFC 6979.
pub fn generate_self_signed_cert(
    entropy: [u8; 32],
    now_unix_secs: u64,
) -> Result<DtlsCertificate, TgCallsError> {
    let signing_key = derive_p256_signing_key(&entropy)?;
    let pkcs8_doc = signing_key
        .to_pkcs8_der()
        .map_err(|_| TgCallsError::Certificate("failed to encode PKCS#8 private key"))?;
    let private_key = pkcs8_doc.as_bytes().to_vec();

    let pubkey_point = signing_key.verifying_key().to_sec1_point(false);
    let serial = derive_serial(&entropy);
    let not_before = now_unix_secs.saturating_sub(CERT_BACKDATE_SECS);
    let not_after = now_unix_secs.saturating_add(CERT_VALIDITY_SECS);

    let tbs = build_tbs_certificate(&serial, not_before, not_after, pubkey_point.as_bytes())?;
    let sig: Signature = signing_key.sign(&tbs);
    let sig_der = sig.to_der();

    let mut cert_body = Vec::with_capacity(tbs.len() + sig_der.as_bytes().len() + 32);
    cert_body.extend_from_slice(&tbs);
    cert_body.extend_from_slice(&der_sig_alg());
    cert_body.extend_from_slice(&der_bit_string(sig_der.as_bytes()));
    let certificate = der_tlv(0x30, &cert_body);

    Ok(DtlsCertificate {
        certificate,
        private_key,
    })
}

/// Computes the SHA-256 digest of `cert_der` as uppercase colon-separated hex.
#[must_use]
pub fn sha256_fingerprint_colon_hex(cert_der: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let digest = sha256(cert_der);
    let mut out = String::with_capacity(32 * 3 - 1);
    for (idx, byte) in digest.iter().enumerate() {
        if idx > 0 {
            out.push(':');
        }
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    out
}

/// Verifies `cert_der`'s SHA-256 fingerprint against `expected_hex` in constant time.
///
/// Accepts uppercase or lowercase hex bytes with or without `:` separators.
#[must_use]
pub fn verify_cert_fingerprint(cert_der: &[u8], expected_hex: &str) -> bool {
    let Some(expected) = parse_fingerprint_hex(expected_hex) else {
        return false;
    };
    let actual = sha256(cert_der);
    constant_time_eq(&actual, &expected)
}

fn derive_p256_signing_key(entropy: &[u8; 32]) -> Result<SigningKey, TgCallsError> {
    let mut input = Zeroizing::new([0u8; 22 + 32 + 4]);
    input[..22].copy_from_slice(b"crangram-dtls-p256-key");
    input[22..54].copy_from_slice(entropy);
    for counter in 0..MAX_KEY_DERIVE_ATTEMPTS {
        input[54..58].copy_from_slice(&counter.to_le_bytes());
        let scalar = Zeroizing::new(sha256(&*input));
        if let Ok(key) = SigningKey::from_bytes((&*scalar).into()) {
            return Ok(key);
        }
    }
    Err(TgCallsError::Certificate(
        "could not derive valid P-256 scalar from entropy",
    ))
}

fn derive_serial(entropy: &[u8; 32]) -> [u8; 16] {
    let mut input = [0u8; 20 + 32];
    input[..20].copy_from_slice(b"crangram-dtls-serial");
    input[20..].copy_from_slice(entropy);
    let digest = sha256(&input);
    let mut serial = [0u8; 16];
    serial.copy_from_slice(&digest[..16]);
    serial[0] &= 0x7F;
    if serial.iter().all(|&b| b == 0) {
        serial[15] = 0x01;
    }
    serial
}

fn build_tbs_certificate(
    serial: &[u8; 16],
    not_before: u64,
    not_after: u64,
    pubkey_uncompressed: &[u8],
) -> Result<Vec<u8>, TgCallsError> {
    let mut body = Vec::with_capacity(256);
    // [0] EXPLICIT Version (v3 = 2)
    body.extend_from_slice(&[0xA0, 0x03, 0x02, 0x01, 0x02]);
    body.extend_from_slice(&der_integer_pos(serial));
    body.extend_from_slice(&der_sig_alg());

    let name = der_common_name("CranGram");
    body.extend_from_slice(&name);

    let mut validity = Vec::with_capacity(36);
    validity.extend_from_slice(&der_x509_time(not_before)?);
    validity.extend_from_slice(&der_x509_time(not_after)?);
    body.extend_from_slice(&der_tlv(0x30, &validity));

    body.extend_from_slice(&name);

    let mut ec_alg = Vec::with_capacity(24);
    ec_alg.extend_from_slice(&der_oid(OID_EC_PUBLIC_KEY));
    ec_alg.extend_from_slice(&der_oid(OID_SECP256R1));
    let mut spki = Vec::with_capacity(pubkey_uncompressed.len() + 32);
    spki.extend_from_slice(&der_tlv(0x30, &ec_alg));
    spki.extend_from_slice(&der_bit_string(pubkey_uncompressed));
    body.extend_from_slice(&der_tlv(0x30, &spki));

    let exts = build_extensions();
    body.extend_from_slice(&der_tlv(0xA3, &exts));

    Ok(der_tlv(0x30, &body))
}

fn build_extensions() -> Vec<u8> {
    let mut basic_val = Vec::with_capacity(16);
    basic_val.extend_from_slice(&der_oid(OID_BASIC_CONSTRAINTS));
    basic_val.extend_from_slice(&[0x01, 0x01, 0xFF]);
    basic_val.extend_from_slice(&der_tlv(0x04, &[0x30, 0x00]));
    let basic_ext = der_tlv(0x30, &basic_val);

    let mut ku_val = Vec::with_capacity(16);
    ku_val.extend_from_slice(&der_oid(OID_KEY_USAGE));
    ku_val.extend_from_slice(&[0x01, 0x01, 0xFF]);
    // KeyUsage digitalSignature (bit 0) -> 7 unused bits, 0x80.
    ku_val.extend_from_slice(&der_tlv(0x04, &[0x03, 0x02, 0x07, 0x80]));
    let ku_ext = der_tlv(0x30, &ku_val);

    let mut all = Vec::with_capacity(basic_ext.len() + ku_ext.len());
    all.extend_from_slice(&basic_ext);
    all.extend_from_slice(&ku_ext);
    der_tlv(0x30, &all)
}

fn der_sig_alg() -> Vec<u8> {
    // RFC 5758 §3.2: ecdsa-with-SHA256 omits AlgorithmIdentifier parameters.
    der_tlv(0x30, &der_oid(OID_ECDSA_WITH_SHA256))
}

fn der_common_name(cn: &str) -> Vec<u8> {
    let mut attr = Vec::with_capacity(cn.len() + 8);
    attr.extend_from_slice(&der_oid(OID_COMMON_NAME));
    attr.extend_from_slice(&der_tlv(0x0C, cn.as_bytes()));
    let atv = der_tlv(0x30, &attr);
    let rdn = der_tlv(0x31, &atv);
    der_tlv(0x30, &rdn)
}

fn der_oid(content: &[u8]) -> Vec<u8> {
    der_tlv(0x06, content)
}

fn der_bit_string(bytes: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(bytes.len() + 1);
    payload.push(0x00);
    payload.extend_from_slice(bytes);
    der_tlv(0x03, &payload)
}

fn der_integer_pos(bytes: &[u8]) -> Vec<u8> {
    let first_nz = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    let trimmed = if first_nz == bytes.len() {
        &[0u8][..]
    } else {
        &bytes[first_nz..]
    };
    if trimmed[0] & 0x80 != 0 {
        let mut padded = Vec::with_capacity(trimmed.len() + 1);
        padded.push(0x00);
        padded.extend_from_slice(trimmed);
        der_tlv(0x02, &padded)
    } else {
        der_tlv(0x02, trimmed)
    }
}

fn der_tlv(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len() + 6);
    out.push(tag);
    push_der_len(&mut out, value.len());
    out.extend_from_slice(value);
    out
}

fn push_der_len(out: &mut Vec<u8>, len: usize) {
    if len < 0x80 {
        out.push(len as u8);
    } else if len <= 0xFF {
        out.push(0x81);
        out.push(len as u8);
    } else if len <= 0xFFFF {
        out.push(0x82);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        let bytes = len.to_be_bytes();
        let start = bytes
            .iter()
            .position(|&b| b != 0)
            .unwrap_or(bytes.len() - 1);
        let slice = &bytes[start..];
        out.push(0x80 | slice.len() as u8);
        out.extend_from_slice(slice);
    }
}

fn der_x509_time(unix_secs: u64) -> Result<Vec<u8>, TgCallsError> {
    let (year, month, day, hour, minute, second) = unix_to_utc(unix_secs)?;
    if (1950..=2049).contains(&year) {
        let s = format!(
            "{:02}{month:02}{day:02}{hour:02}{minute:02}{second:02}Z",
            year % 100
        );
        Ok(der_tlv(0x17, s.as_bytes()))
    } else if (0..=9999).contains(&year) {
        let s = format!("{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}Z");
        Ok(der_tlv(0x18, s.as_bytes()))
    } else {
        Err(TgCallsError::Certificate(
            "timestamp year out of X.509 range",
        ))
    }
}

fn unix_to_utc(unix_secs: u64) -> Result<(i64, u32, u32, u32, u32, u32), TgCallsError> {
    let days_u64 = unix_secs / SECONDS_PER_DAY;
    let secs_of_day = (unix_secs % SECONDS_PER_DAY) as u32;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    let z = i64::try_from(days_u64)
        .map_err(|_| TgCallsError::Certificate("timestamp overflows civil date"))?
        + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    if month <= 2 {
        year += 1;
    }
    Ok((year, month, day, hour, minute, second))
}

fn parse_fingerprint_hex(hex: &str) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    let mut byte_idx = 0usize;
    let mut high: Option<u8> = None;

    for ch in hex.trim().bytes() {
        if ch == b':' {
            if high.is_some() {
                return None;
            }
            continue;
        }
        let nibble = match ch {
            b'0'..=b'9' => ch - b'0',
            b'a'..=b'f' => ch - b'a' + 10,
            b'A'..=b'F' => ch - b'A' + 10,
            _ => return None,
        };
        if byte_idx >= 32 {
            return None;
        }
        match high {
            None => high = Some(nibble),
            Some(hi) => {
                out[byte_idx] = (hi << 4) | nibble;
                byte_idx += 1;
                high = None;
            }
        }
    }
    (byte_idx == 32 && high.is_none()).then_some(out)
}
