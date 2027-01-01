//! Pure-Rust cryptography for Telegram MTProto 2.0, Secret Chats, 2FA SRP, and VoIP.

#![deny(unsafe_code)]
#![deny(missing_docs)]

mod ctr;
mod dh;
mod emoji_table;
mod error;
mod file_crypto;
mod fingerprint;
mod ige;
mod kdf;
mod passport;
mod pq;
mod rsa;
mod srp;

pub use ctr::Aes256Ctr;
pub use dh::{
    AuthKey, dh_compute_public, dh_compute_shared, new_nonce_hash, server_dh_temp_key_iv,
    validate_dh_prime, validate_dh_public,
};
pub use error::CryptoError;
pub use file_crypto::{decrypt_file_bytes, encrypt_file_bytes, encrypted_file_key_fingerprint};
pub use fingerprint::{
    call_emoji_from_digest, format_hex_fingerprint, identicon_grid, secret_key_fingerprint,
    secret_key_visualization, voip_emoji_fingerprint,
};
pub use ige::{
    aes256_ige_decrypt, aes256_ige_decrypt_in_place, aes256_ige_encrypt,
    aes256_ige_encrypt_in_place,
};
pub use kdf::{
    Direction, auth_key_sha1, constant_time_eq, md5, mtproto2_decrypt, mtproto2_derive_aes,
    mtproto2_encrypt, mtproto2_msg_key, pbkdf2_hmac_sha256, secret_kdf_v1, secret_kdf_v2,
    secret_msg_key_v1, secret_msg_key_v2, sha1, sha256, voip_derive_aes, voip_msg_key,
};
pub use passport::{
    EncryptedPassportData, PASSPORT_PBKDF2_ITERS, PASSPORT_SECRET_MOD, PASSPORT_SECRET_REM,
    aes256_cbc_decrypt, aes256_cbc_encrypt, decrypt_passport_master_secret, decrypt_passport_value,
    encrypt_passport_credentials, encrypt_passport_master_secret, encrypt_passport_value,
    is_valid_passport_secret, normalize_passport_secret, passport_secret_id, pbkdf2_hmac_sha512,
    rsa_oaep_sha1_encrypt, rsa_oaep_sha1_encrypt_pem, sha512,
};
pub use pq::factorize_pq;
pub use rsa::{
    PRODUCTION_RSA_KEYS, RsaPublicKey, TEST_RSA_KEYS, find_rsa_key, rsa_encrypt_raw,
    rsa_legacy_sha1_encrypt, rsa_pad_encrypt, rsa_public_key_fingerprint,
};
pub use srp::{SrpParams, SrpProof, compute_new_password_hash, compute_srp_proof};
