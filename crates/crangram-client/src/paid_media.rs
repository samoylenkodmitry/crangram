//! Telegram sends previews for locked items and regular media for entitled accounts.

use crangram_tl::api::{
    enums::{Document, DocumentAttribute, MessageExtendedMedia as Item, MessageMedia},
    types::{MessageExtendedMediaPreview, MessageMediaPaidMedia},
};

use crate::{MessageAttachment, SharedBytes};

/// One public preview in a locked post. This contains no download target.
#[derive(Clone, Debug, PartialEq)]
pub struct PaidPreviewItem {
    /// Media type, duration and dimensions when known.
    pub description: String,
    /// Only an inline Telegram preview, never the underlying photo or video.
    pub thumbnail: Option<SharedBytes>,
}

pub(crate) fn previews(items: &[Item]) -> Option<Vec<PaidPreviewItem>> {
    if items.is_empty() {
        return None;
    }
    items
        .iter()
        .map(|item| {
            let Item::Preview(info) = item else {
                return None;
            };
            let thumbnail = info.thumb.as_ref().and_then(|thumb| {
                crate::updates::inline_photo_preview(std::slice::from_ref(thumb))
            });
            Some(PaidPreviewItem {
                description: preview(info),
                thumbnail,
            })
        })
        .collect()
}

/// One server-supplied photo or video can use the message's ordinary transfer slot.
/// Albums need per-item transfer identities. Never unwrap a preview or a nested post.
pub(crate) fn single(items: &[Item]) -> Option<&MessageMedia> {
    let [Item::MessageExtendedMedia(item)] = items else {
        return None;
    };
    let media = item.media.as_ref();
    match media {
        MessageMedia::Photo(photo) if photo.ttl_seconds.is_none() => Some(media),
        MessageMedia::Document(file)
            if file.ttl_seconds.is_none()
                && matches!(file.document.as_ref(),Some(Document::Document(doc))
                if doc.mime_type.starts_with("video/") && doc.attributes.iter().any(|a|matches!(a,DocumentAttribute::Video(v) if !v.round_message))) =>
        {
            Some(media)
        }
        _ => None,
    }
}

fn preview(info: &MessageExtendedMediaPreview) -> String {
    let kind = match info.video_duration {
        Some(seconds) if seconds > 0 => format!("Video · {}:{:02}", seconds / 60, seconds % 60),
        Some(_) => "Video".to_owned(),
        None => "Photo".to_owned(),
    };
    match (info.w, info.h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => format!("{kind} · {w} × {h}"),
        _ => kind,
    }
}

pub(crate) fn summary(post: &MessageMediaPaidMedia) -> MessageAttachment {
    let items = post.extended_media.as_slice();
    let price = || {
        crate::invoice::price("XTR", post.stars_amount)
            .unwrap_or_else(|| "Price unavailable".into())
    };
    if let Some(items) = previews(items) {
        return MessageAttachment::PaidPreview {
            stars: post.stars_amount,
            price: price(),
            items,
        };
    }
    let locked = items.iter().any(|item| matches!(item, Item::Preview(_)));
    let subtitle = match items {
        [] | [_] => "Media unavailable".into(),
        _ => format!("{} media items", items.len()),
    };
    let title = if locked { price() } else { "Paid media".into() };
    MessageAttachment::InfoCard {
        badge: if locked { "LOCKED" } else { "PAID MEDIA" }.to_owned(),
        title,
        subtitle,
    }
}
