//! Pure-Rust sans-I/O Telegram Secret Chats end-to-end encryption engine.

#![deny(unsafe_code)]
#![deny(missing_docs)]

mod chat;
mod error;
mod media;
mod rekey;
mod store;

pub use chat::{
    DEFAULT_SECRET_LAYER, DhConfig, IncomingSecretEvent, KDF_V2_MIN_LAYER, MAX_REKEY_AGE_SECS,
    MAX_REKEY_MESSAGES, MIN_SECRET_LAYER, SecretChat, SecretChatId, SecretChatRole,
    SecretChatState, SecretMessage,
};
pub use error::SecretError;
pub use media::{
    DocumentDescriptor, EncryptedMediaMeta, PhotoDimensions, build_document_media,
    build_photo_media, build_voice_note_attribute, build_voice_note_attribute_packed,
    decode_voice_waveform, decrypt_secret_file, encode_voice_waveform, encrypt_secret_file,
};
pub use rekey::{RekeyOutcome, RekeyState};
pub use store::{STORE_MAGIC, STORE_VERSION, decode_chats, encode_chats};
