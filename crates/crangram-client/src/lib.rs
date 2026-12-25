//! Cooperative pure-Rust Telegram client built strictly on Cranpose unified services.

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod audio_bridge;
pub mod client;
pub mod dc_link;
pub mod error;
pub mod media;
pub mod model;
pub mod qr;
pub mod storage;
pub mod updates;

pub use client::TelegramClient;
pub use error::ClientError;
pub use model::*;
pub use qr::QrMatrix;
pub use updates::base64url_encode;
