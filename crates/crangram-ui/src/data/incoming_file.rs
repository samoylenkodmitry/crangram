//! Resolve files from native shares, drops and the clipboard through the same bounded reader.
use std::sync::Arc;

use cranpose_services::{IncomingContent, IncomingSource};

/// A system chooser can take focus without locking the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerAccess {
    account: Option<crangram_client::AccountKey>,
    grant: Option<crangram_client::ContentAccess>,
}

impl PickerAccess {
    pub(crate) fn capture(telegram: &super::TelegramRepository) -> Option<Self> {
        let grant = match telegram.app_lock() {
            Some(gate) => Some(gate.content_access()?),
            None => None,
        };
        Some(Self {
            account: telegram.accounts().value().active_account,
            grant,
        })
    }

    pub(crate) fn account(&self) -> Option<crangram_client::AccountKey> {
        self.account
    }

    pub(crate) fn current(&self, telegram: &super::TelegramRepository) -> bool {
        self.account == telegram.accounts().value().active_account && self.unlocked(telegram)
    }

    /// The client revokes grants on session changes. Avoid copying an entire
    /// account registry or contact book for each chunk of a file.
    pub(crate) fn unlocked(&self, telegram: &super::TelegramRepository) -> bool {
        match (self.grant.as_ref(), telegram.app_lock()) {
            (Some(grant), Some(gate)) => gate.content_access().as_ref() == Some(grant),
            (None, None) => true,
            _ => false,
        }
    }
}

/// The foreground visit that authorized a file read for immediate delivery.
#[derive(Clone, Copy)]
pub(crate) struct IncomingAccess {
    account: Option<crangram_client::AccountKey>,
    visit: Option<u64>,
}

impl IncomingAccess {
    pub(crate) fn capture(telegram: &super::TelegramRepository) -> Self {
        Self {
            account: telegram.accounts().value().active_account,
            visit: telegram.app_lock().map(|gate| gate.visits().value().0),
        }
    }

    pub(crate) fn current(self, telegram: &super::TelegramRepository) -> bool {
        if self.account != telegram.accounts().value().active_account {
            return false;
        }
        match (self.visit, telegram.app_lock()) {
            (None, None) => true,
            (Some(visit), Some(gate)) => {
                gate.visits().value() == (visit, true) && gate.state().value().admits_content()
            }
            _ => false,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SharedItem {
    Text(Arc<str>),
    File(Arc<IncomingContent>),
}

impl SharedItem {
    pub(crate) fn new(item: IncomingContent) -> Self {
        if let Some(text) = item
            .plain_text()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            return Self::Text(Arc::from(text));
        }
        Self::File(Arc::new(item))
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::Text(text) => text.to_string(),
            Self::File(item) => item.display_name(),
        }
    }
}

pub(crate) struct IncomingFile {
    pub(crate) name: String,
    pub(crate) mime: String,
    pub(crate) bytes: Vec<u8>,
}

impl IncomingFile {
    pub(crate) async fn picked(
        handle: cranpose_services::ContentHandle,
        fallback: &'static str,
        current: impl Fn() -> bool,
    ) -> Result<Self, &'static str> {
        let meta = handle.metadata();
        let name = if meta.name.is_empty() {
            fallback.to_owned()
        } else {
            meta.name
        };
        let mime = meta
            .mime_type
            .filter(|ty| !matches!(ty.as_str(), "" | "*/*" | "application/octet-stream"))
            .unwrap_or_else(|| mime_from_file_name(&name).to_owned());
        let bytes = crate::upload_content::read_while(
            handle,
            "This file exceeds the upload limit.",
            "CranGram could not read this file. Check access or choose it again.",
            current,
        )
        .await?;
        if bytes.is_empty() {
            return Err("This file is empty. Choose another file.");
        }
        Ok(Self { name, mime, bytes })
    }

    pub(crate) async fn read(item: &IncomingContent) -> Result<Self, &'static str> {
        const LIMIT: &str = "This file exceeds the upload limit.";
        const FAILED: &str = "CranGram could not read this file. Check access or share it again.";
        let mut name = item.display_name();
        let mut mime = item.mime_type.clone();
        let bytes = match &item.source {
            IncomingSource::Bytes(data) => {
                if data.len() > crangram_client::media::MAX_FILE_BYTES {
                    return Err(LIMIT);
                }
                data.clone()
            }
            IncomingSource::Uri(_) => {
                let handle = item.clone().content().ok_or(FAILED)?;
                let meta = handle.metadata();
                if item.name.as_deref().is_none_or(str::is_empty) && !meta.name.is_empty() {
                    name = meta.name;
                }
                if mime
                    .as_deref()
                    .is_none_or(|value| value.is_empty() || value == "*/*")
                {
                    mime = meta.mime_type;
                }
                crate::upload_content::read(handle, LIMIT, FAILED).await?
            }
        };
        if bytes.is_empty() {
            return Err("This file is empty. Choose another file.");
        }
        if name.is_empty() {
            name = "attachment.bin".into();
        }
        let mime = mime
            .filter(|m| !m.is_empty() && m != "*/*")
            .unwrap_or_else(|| mime_from_file_name(&name).to_owned());
        Ok(Self { name, mime, bytes })
    }
}

pub(crate) fn mime_from_file_name(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("");
    if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        "image/jpeg"
    } else if ext.eq_ignore_ascii_case("png") {
        "image/png"
    } else if ext.eq_ignore_ascii_case("bmp") {
        "image/bmp"
    } else if ext.eq_ignore_ascii_case("webp") {
        "image/webp"
    } else if ext.eq_ignore_ascii_case("gif") {
        "image/gif"
    } else if ext.eq_ignore_ascii_case("heic") {
        "image/heic"
    } else if ext.eq_ignore_ascii_case("ogg") || ext.eq_ignore_ascii_case("opus") {
        "audio/ogg"
    } else if ext.eq_ignore_ascii_case("aac") {
        "audio/aac"
    } else if ext.eq_ignore_ascii_case("mp3") {
        "audio/mpeg"
    } else if ext.eq_ignore_ascii_case("wav") {
        "audio/wav"
    } else if ext.eq_ignore_ascii_case("flac") {
        "audio/flac"
    } else if ext.eq_ignore_ascii_case("m4a") {
        "audio/mp4"
    } else if ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("m4v") {
        "video/mp4"
    } else if ext.eq_ignore_ascii_case("mov") {
        "video/quicktime"
    } else if ext.eq_ignore_ascii_case("webm") {
        "video/webm"
    } else if ext.eq_ignore_ascii_case("mkv") {
        "video/x-matroska"
    } else if ext.eq_ignore_ascii_case("pdf") {
        "application/pdf"
    } else if ext.eq_ignore_ascii_case("zip") {
        "application/zip"
    } else if ext.eq_ignore_ascii_case("txt") {
        "text/plain"
    } else {
        "application/octet-stream"
    }
}
