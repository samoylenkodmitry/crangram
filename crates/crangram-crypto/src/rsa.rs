//! Telegram RSA-2048 public keys, fingerprint matching, raw RSA, and MTProto 2.0 `rsa_pad`.

use num_bigint::BigUint;
use zeroize::Zeroize;

use crate::{CryptoError, ige, kdf};

const RSA_MODULUS_LEN: usize = 256;
const RSA_PAD_MAX_DATA: usize = 144;
const RSA_PAD_PADDED_LEN: usize = 192;
const RSA_PAD_TEMP_KEY_LEN: usize = 32;
const RSA_LEGACY_MAX_DATA: usize = 235;

/// An RSA-2048 public key identified by its MTProto 64-bit fingerprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsaPublicKey {
    /// Lower 64 bits (little-endian) of `SHA-1(TL_bytes(n) || TL_bytes(e))`.
    pub fingerprint: i64,
    /// Hex-encoded big-endian 2048-bit modulus `n`.
    pub n_hex: &'static str,
    /// Public exponent `e`.
    pub e: u64,
}

/// Official Telegram production DC RSA-2048 public keys (sourced from `telegramdesktop/tdesktop`).
pub const PRODUCTION_RSA_KEYS: &[RsaPublicKey] = &[RsaPublicKey {
    fingerprint: 0xd09d_1d85_de64_fd85_u64.cast_signed(),
    n_hex: concat!(
        "e8bb3305c0b52c6cf2afdf7637313489e63e05268e5badb601af417786472e5f",
        "93b85438968e20e6729a301c0afc121bf7151f834436f7fda680847a66bf64ac",
        "cec78ee21c0b316f0edafe2f41908da7bd1f4a5107638eeb67040ace472a14f9",
        "0d9f7c2b7def99688ba3073adb5750bb02964902a359fe745d8170e36876d4fd",
        "8a5d41b2a76cbff9a13267eb9580b2d06d10357448d20d9da2191cb5d8c93982",
        "961cdfdeda629e37f1fb09a0722027696032fe61ed663db7a37f6f263d370f69",
        "db53a0dc0a1748bdaaff6209d5645485e6e001d1953255757e4b8e42813347b1",
        "1da6ab500fd0ace7e6dfa3736199ccaf9397ed0745a427dcfa6cd67bcb1acff3",
    ),
    e: 65_537,
}];

/// Official Telegram test DC RSA-2048 public keys (sourced from `telegramdesktop/tdesktop`).
pub const TEST_RSA_KEYS: &[RsaPublicKey] = &[RsaPublicKey {
    fingerprint: 0xb258_98df_208d_2603_u64.cast_signed(),
    n_hex: concat!(
        "c8c11d635691fac091dd9489aedced2932aa8a0bcefef05fa800892d9b52ed03",
        "200865c9e97211cb2ee6c7ae96d3fb0e15aeffd66019b44a08a240cfdd2868a8",
        "5e1f54d6fa5deaa041f6941ddf302690d61dc476385c2fa655142353cb4e4b59",
        "f6e5b6584db76fe8b1370263246c010c93d011014113ebdf987d093f9d37c2be",
        "48352d69a1683f8f6e6c2167983c761e3ab169fde5daaa12123fa1beab621e4d",
        "a5935e9c198f82f35eae583a99386d8110ea6bd1abb0f568759f62694419ea5f",
        "69847c43462abef858b4cb5edc84e7b9226cd7bd7e183aa974a712c079dde85b",
        "9dc063b8a5c08e8f859c0ee5dcd824c7807f20153361a7f63cfd2a433a1be7f5",
    ),
    e: 65_537,
}];

/// Returns the first embedded Telegram production or test RSA key matching `fingerprints`.
#[must_use]
pub fn find_rsa_key(fingerprints: &[i64]) -> Option<&'static RsaPublicKey> {
    fingerprints.iter().find_map(|&fp| {
        PRODUCTION_RSA_KEYS
            .iter()
            .chain(TEST_RSA_KEYS.iter())
            .find(|key| key.fingerprint == fp)
    })
}

/// Computes the MTProto 64-bit fingerprint (`SHA-1(TL_bytes(n) || TL_bytes(e))[12..20]` LE).
pub fn rsa_public_key_fingerprint(key: &RsaPublicKey) -> Result<i64, CryptoError> {
    let n_bytes = decode_hex_256(key.n_hex)?;
    let n_trimmed = strip_leading_zeros(&n_bytes);
    let e_be = key.e.to_be_bytes();
    let e_trimmed = strip_leading_zeros(&e_be);

    let mut tl = Vec::with_capacity(n_trimmed.len() + e_trimmed.len() + 12);
    append_tl_bytes(&mut tl, n_trimmed);
    append_tl_bytes(&mut tl, e_trimmed);

    let digest = kdf::sha1(&tl);
    let mut fp = [0u8; 8];
    fp.copy_from_slice(&digest[12..20]);
    Ok(i64::from_le_bytes(fp))
}

/// Encrypts a 255-byte big-endian message block using raw textbook RSA (`data^e mod n`).
pub fn rsa_encrypt_raw(key: &RsaPublicKey, data: &[u8; 255]) -> Result<[u8; 256], CryptoError> {
    let modulus = parse_modulus(key)?;
    mod_pow_fixed(data, key.e, &modulus)
}

/// Encrypts `data` (at most 144 bytes) using Telegram's MTProto 2.0 `rsa_pad` construction.
///
/// Consumes `192 - data.len()` bytes of `random_padding` for `data_with_padding`, followed by
/// 32-byte chunks as `temp_key` candidates until `temp_key_xor || aes_encrypted < n`.
pub fn rsa_pad_encrypt(
    key: &RsaPublicKey,
    data: &[u8],
    random_padding: &[u8],
) -> Result<[u8; 256], CryptoError> {
    if data.len() > RSA_PAD_MAX_DATA {
        return Err(CryptoError::InvalidLength);
    }
    let pad_len = RSA_PAD_PADDED_LEN - data.len();
    if random_padding.len() < pad_len + RSA_PAD_TEMP_KEY_LEN {
        return Err(CryptoError::InvalidPadding);
    }

    let n_bytes = decode_hex_256(key.n_hex)?;
    let modulus = BigUint::from_bytes_be(&n_bytes);

    let mut data_with_padding = [0u8; RSA_PAD_PADDED_LEN];
    data_with_padding[..data.len()].copy_from_slice(data);
    data_with_padding[data.len()..].copy_from_slice(&random_padding[..pad_len]);

    let mut data_pad_reversed = data_with_padding;
    data_pad_reversed.reverse();

    let mut temp_key = [0u8; RSA_PAD_TEMP_KEY_LEN];
    let mut hash_input = [0u8; RSA_PAD_TEMP_KEY_LEN + RSA_PAD_PADDED_LEN];
    let mut aes_buf = [0u8; RSA_PAD_PADDED_LEN + 32];
    let mut candidate = [0u8; RSA_MODULUS_LEN];
    let zero_iv = [0u8; 32];

    let mut result = Err(CryptoError::InvalidPadding);
    let (temp_keys, _) = random_padding[pad_len..].as_chunks::<RSA_PAD_TEMP_KEY_LEN>();
    for chunk in temp_keys {
        temp_key = *chunk;

        hash_input[..RSA_PAD_TEMP_KEY_LEN].copy_from_slice(&temp_key);
        hash_input[RSA_PAD_TEMP_KEY_LEN..].copy_from_slice(&data_with_padding);
        let digest = kdf::sha256(&hash_input);

        aes_buf[..RSA_PAD_PADDED_LEN].copy_from_slice(&data_pad_reversed);
        aes_buf[RSA_PAD_PADDED_LEN..].copy_from_slice(&digest);
        ige::ige_encrypt_aligned(&temp_key, &zero_iv, &mut aes_buf);

        let aes_hash = kdf::sha256(&aes_buf);
        for ((out, &k), &h) in candidate[..RSA_PAD_TEMP_KEY_LEN]
            .iter_mut()
            .zip(temp_key.iter())
            .zip(aes_hash.iter())
        {
            *out = k ^ h;
        }
        candidate[RSA_PAD_TEMP_KEY_LEN..].copy_from_slice(&aes_buf);

        if candidate < n_bytes {
            result = mod_pow_fixed(&candidate, key.e, &modulus);
            break;
        }
    }

    data_with_padding.zeroize();
    data_pad_reversed.zeroize();
    temp_key.zeroize();
    hash_input.zeroize();
    aes_buf.zeroize();
    candidate.zeroize();
    result
}

/// Encrypts `data` (at most 235 bytes) using legacy MTProto 1.0 `SHA-1(data) || data || padding`.
pub fn rsa_legacy_sha1_encrypt(
    key: &RsaPublicKey,
    data: &[u8],
    random_padding: &[u8],
) -> Result<[u8; 256], CryptoError> {
    if data.len() > RSA_LEGACY_MAX_DATA {
        return Err(CryptoError::InvalidLength);
    }
    let pad_len = RSA_LEGACY_MAX_DATA - data.len();
    if random_padding.len() < pad_len {
        return Err(CryptoError::InvalidPadding);
    }
    let mut block = [0u8; 255];
    block[..20].copy_from_slice(&kdf::sha1(data));
    block[20..20 + data.len()].copy_from_slice(data);
    block[20 + data.len()..].copy_from_slice(&random_padding[..pad_len]);
    let res = rsa_encrypt_raw(key, &block);
    block.zeroize();
    res
}

fn parse_modulus(key: &RsaPublicKey) -> Result<BigUint, CryptoError> {
    let bytes = decode_hex_256(key.n_hex)?;
    if bytes[0] & 0x80 == 0 || key.e < 3 {
        return Err(CryptoError::InvalidKey);
    }
    Ok(BigUint::from_bytes_be(&bytes))
}

fn mod_pow_fixed(input: &[u8], exponent: u64, modulus: &BigUint) -> Result<[u8; 256], CryptoError> {
    if exponent < 3 {
        return Err(CryptoError::InvalidKey);
    }
    let m = BigUint::from_bytes_be(input);
    if &m >= modulus {
        return Err(CryptoError::InvalidPadding);
    }
    let e = BigUint::from(exponent);
    let c = m.modpow(&e, modulus);
    let bytes = c.to_bytes_be();
    if bytes.len() > RSA_MODULUS_LEN {
        return Err(CryptoError::CipherError);
    }
    let mut out = [0u8; RSA_MODULUS_LEN];
    out[RSA_MODULUS_LEN - bytes.len()..].copy_from_slice(&bytes);
    Ok(out)
}

fn decode_hex_256(hex: &str) -> Result<[u8; RSA_MODULUS_LEN], CryptoError> {
    let bytes = hex.as_bytes();
    if bytes.len() != RSA_MODULUS_LEN * 2 {
        return Err(CryptoError::InvalidKey);
    }
    let mut out = [0u8; RSA_MODULUS_LEN];
    let (pairs, _) = bytes.as_chunks::<2>();
    for (slot, pair) in out.iter_mut().zip(pairs) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        *slot = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Result<u8, CryptoError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(CryptoError::InvalidKey),
    }
}

fn strip_leading_zeros(bytes: &[u8]) -> &[u8] {
    let first = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    &bytes[first..]
}

fn append_tl_bytes(out: &mut Vec<u8>, data: &[u8]) {
    let len = data.len();
    if len <= 253 {
        out.push(len as u8);
    } else {
        out.push(254);
        out.push((len & 0xff) as u8);
        out.push(((len >> 8) & 0xff) as u8);
        out.push(((len >> 16) & 0xff) as u8);
    }
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}
