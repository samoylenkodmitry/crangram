//! Cooperative pure-Rust Telegram client built strictly on Cranpose unified services.

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod audio_bridge;
pub mod client;
pub mod dc_link;
pub mod discussion;
pub mod error;
pub mod media;
mod message_quote;
pub use message_quote::MessageQuote;
pub mod model;
pub mod qr;
mod rich_message;
pub mod rich_text;
pub mod scheduled;
mod search;
pub mod storage;
pub mod updates;

pub use client::TelegramClient;
pub use discussion::{
    Discussion, DiscussionAction, DiscussionStatus, DiscussionTarget, PostComments,
};
pub use error::ClientError;
pub use model::*;
pub use qr::QrMatrix;
pub use rich_text::{
    RichText, encode_entities, parse_clipboard_html, parse_markdown, rebase_spans,
};
pub use scheduled::*;
pub use updates::base64url_encode;
