//! Telegram web documents keep their transport choice for the life of the message.

use std::{fmt, sync::Arc};

use crangram_tl::api::{enums, functions::upload::GetWebFile, types};

use crate::{
    SharedBytes,
    media::{DOWNLOAD_PART_BYTES, MAX_FILE_BYTES},
};

/// User-visible transfer state of an invoice image.
#[derive(Clone, Debug, PartialEq)]
pub enum InvoicePhotoState {
    /// No image request has been made.
    Available,
    /// The client awaits the web file data center or a file part.
    Loading,
    /// Telegram supplied the entire image.
    Loaded(SharedBytes),
    /// Telegram could not return the photo. An explicit retry is possible.
    Retry,
}

/// Seller artwork. The Telegram proxy location never leaves the client.
#[derive(Clone, PartialEq)]
pub struct InvoicePhoto {
    url: Arc<str>,
    hash: Option<i64>,
    size: i32,
    mime: Arc<str>,
    pub(crate) state: InvoicePhotoState,
}

impl fmt::Debug for InvoicePhoto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InvoicePhoto")
            .field("size", &self.size)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl InvoicePhoto {
    /// Read supported raster images. Only explicit HTTPS no-proxy documents allow direct loading.
    #[must_use]
    pub fn from_document(document: &enums::WebDocument) -> Option<Self> {
        let (url, hash, size, mime) = match document {
            enums::WebDocument::WebDocument(d) => (
                d.url.as_str(),
                Some(d.access_hash),
                d.size,
                d.mime_type.as_str(),
            ),
            enums::WebDocument::NoProxy(d) => {
                let host = d
                    .url
                    .strip_prefix("https://")?
                    .split(['/', '?', '#'])
                    .next()?;
                if host.is_empty()
                    || host.contains(['@', '\\'])
                    || d.url.contains(char::is_whitespace)
                {
                    return None;
                }
                (d.url.as_str(), None, d.size, d.mime_type.as_str())
            }
        };
        if url.is_empty()
            || url.contains(char::is_control)
            || size <= 0
            || usize::try_from(size).ok()? > MAX_FILE_BYTES
            || !matches!(
                mime,
                "image/png" | "image/jpeg" | "image/webp" | "image/gif"
            )
        {
            return None;
        }
        Some(Self {
            url: url.into(),
            hash,
            size,
            mime: mime.into(),
            state: InvoicePhotoState::Available,
        })
    }

    /// Current status of the Telegram download.
    #[must_use]
    pub const fn state(&self) -> &InvoicePhotoState {
        &self.state
    }

    /// Explicit no-proxy HTTPS URL for Cranpose after a user opts into loading a seller image.
    #[must_use]
    pub fn direct_url(&self) -> Option<&str> {
        self.hash.is_none().then_some(self.url.as_ref())
    }

    // A replacement message can advertise the same address and size as the old one.
    pub(crate) fn is_pending(&self, request: &Self) -> bool {
        self.state == InvoicePhotoState::Loading && Arc::ptr_eq(&self.url, &request.url)
    }

    pub(crate) fn part(&self, offset: i32) -> Option<GetWebFile> {
        Some(GetWebFile {
            location: enums::InputWebFileLocation::InputWebFileLocation(
                types::InputWebFileLocation {
                    url: self.url.to_string(),
                    access_hash: self.hash?,
                },
            ),
            offset,
            limit: DOWNLOAD_PART_BYTES,
        })
    }

    pub(crate) fn append(&self, data: &mut Vec<u8>, part: types::upload::WebFile) -> Option<bool> {
        let total = usize::try_from(self.size).ok()?;
        let remaining = total.checked_sub(data.len())?;
        if part.size != self.size
            || part.mime_type != self.mime.as_ref()
            || part.bytes.len() != remaining.min(DOWNLOAD_PART_BYTES as usize)
        {
            return None;
        }
        data.extend_from_slice(&part.bytes);
        Some(data.len() == total)
    }
}
