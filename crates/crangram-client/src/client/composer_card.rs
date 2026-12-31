//! Only the active cloud composer can ask Telegram for the selected URL.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::messages::GetWebPagePreview, types},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{
    AuthStage, CardContent, ComposerCard, DirtySlices, PageSummary, PreviewTarget, preview_links,
    updates::inline_photo_preview,
};

#[derive(Default)]
pub(super) struct PreviewSlot {
    pub(super) card: Option<ComposerCard>,
    request: Option<i64>,
}

fn active(client: &TelegramClient, target: PreviewTarget) -> bool {
    matches!(client.auth_stage, AuthStage::Authorized)
        && match target {
            PreviewTarget::Chat(chat) => {
                !chat.chat.is_secret() && chat.valid() && chat.is_active(client)
            }
            PreviewTarget::Discussion(thread) => {
                client.discussion.as_ref().is_some_and(|session| {
                    session.view.target == thread
                        && session
                            .view
                            .group_chat
                            .is_some_and(|chat| !chat.is_secret())
                })
            }
        }
}

pub(super) fn clear(client: &mut TelegramClient) {
    if let Some(id) = client.preview_slot.request.take() {
        client.pending_rpcs.remove(&id);
    }
    if client.preview_slot.card.take().is_some() {
        client.mark_dirty_slices(DirtySlices::COMPOSER_CARD);
    }
}

pub(super) fn discard_inactive(client: &mut TelegramClient) {
    if client
        .preview_slot
        .card
        .as_ref()
        .is_some_and(|card| !active(client, card.target))
    {
        clear(client);
    }
}

pub(super) fn select(client: &mut TelegramClient, target: PreviewTarget, url: Option<String>) {
    let existing = client.preview_slot.card.as_ref();
    let Some(url) = url else {
        if existing.is_some_and(|card| card.target == target) {
            clear(client);
        }
        return;
    };
    if !active(client, target)
        || existing.is_some_and(|card| {
            card.target == target && card.url == url && card.content != CardContent::Unavailable
        })
        || !matches!(preview_links(&url, &[]).as_slice(), [only] if *only == url)
    {
        return;
    }
    clear(client);
    let rpc = GetWebPagePreview {
        message: url,
        entities: None,
    };
    let request = tracked_rpc(
        &mut client.link,
        &mut client.pending_rpcs,
        &rpc,
        PendingRpc::PreviewLink,
    )
    .ok();
    let content = if request.is_some() {
        CardContent::Loading
    } else {
        CardContent::Unavailable
    };
    client.preview_slot = PreviewSlot {
        request,
        card: Some(ComposerCard {
            target,
            url: rpc.message,
            content,
        }),
    };
    client.mark_dirty_slices(DirtySlices::COMPOSER_CARD);
}

fn summary(page: &types::WebPage) -> CardContent {
    let thumbnail = match page.photo.as_ref() {
        Some(enums::Photo::Photo(photo)) => inline_photo_preview(&photo.sizes),
        _ => None,
    }
    .or_else(|| match page.document.as_ref() {
        Some(enums::Document::Document(doc)) => {
            doc.thumbs.as_deref().and_then(inline_photo_preview)
        }
        _ => None,
    });
    let text = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    CardContent::Ready(PageSummary {
        site: text(&page.site_name),
        title: text(&page.title),
        description: text(&page.description),
        thumbnail,
        large_media: page.has_large_media,
    })
}

fn response(body: &[u8]) -> Option<CardContent> {
    let preview = types::messages::WebPagePreview::from_bytes(body).ok()?;
    let enums::MessageMedia::WebPage(media) = preview.media else {
        return None;
    };
    match media.webpage {
        enums::WebPage::WebPage(page) => Some(summary(&page)),
        enums::WebPage::Pending(page) => Some(CardContent::Pending(page.id)),
        enums::WebPage::NotModified(_) | enums::WebPage::Empty(_) => None,
    }
}

pub(super) fn finish(client: &mut TelegramClient, request: i64, body: Option<&[u8]>) {
    if client.preview_slot.request != Some(request) {
        return;
    }
    client.preview_slot.request = None;
    if let Some(card) = &mut client.preview_slot.card {
        card.content = body.and_then(response).unwrap_or(CardContent::Unavailable);
        client.mark_dirty_slices(DirtySlices::COMPOSER_CARD);
    }
}

pub(super) fn update(client: &mut TelegramClient, id: i64, page: Option<&types::WebPage>) {
    if let Some(card) = &mut client.preview_slot.card
        && card.content == CardContent::Pending(id)
    {
        card.content = page.map_or(CardContent::Unavailable, summary);
        client.mark_dirty_slices(DirtySlices::COMPOSER_CARD);
    }
}

pub(super) fn disconnected(client: &mut TelegramClient) {
    if let Some(card) = &mut client.preview_slot.card
        && matches!(card.content, CardContent::Loading | CardContent::Pending(_))
    {
        client.preview_slot.request = None;
        card.content = CardContent::Unavailable;
        client.mark_dirty_slices(DirtySlices::COMPOSER_CARD);
    }
}
