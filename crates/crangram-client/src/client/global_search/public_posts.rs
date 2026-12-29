//! Public search uses a separate Telegram endpoint. A paid request is never sent.
use crangram_tl::{
    TlDeserialize,
    api::{enums::InputPeer, functions::channels, types},
};

use super::{PAGE_SIZE, PendingRpc, TelegramClient, request, sync};
use crate::{DirtySlices, PublicPostPrompt, SearchPeers, SearchPhase};

pub(super) fn hashtag(text: &str) -> Option<&str> {
    text.strip_prefix('#')
        .filter(|tag| !tag.is_empty() && tag.chars().all(|ch| ch.is_alphanumeric() || ch == '_'))
}

pub(super) fn check(c: &mut TelegramClient) {
    let req = channels::CheckSearchPostsFlood {
        query: Some(c.dialog_search.query.clone()),
    };
    c.dialog_search.phase = sync::send_directory_search(c, &req, PendingRpc::CheckPublicPostSearch);
}

pub(in crate::client) fn allowance(c: &mut TelegramClient, body: &[u8]) {
    let Ok(limit) = types::SearchPostsFlood::from_bytes(body) else {
        sync::directory_error(c, &PendingRpc::SearchGlobal);
        return;
    };
    if limit.query_is_free {
        request(c);
    } else if limit.remains > 0 {
        prompt(
            c,
            PublicPostPrompt::UseSlot {
                remaining: limit.remains,
                total: limit.total_daily,
            },
        );
    } else {
        prompt(
            c,
            PublicPostPrompt::Limit {
                wait_till: limit.wait_till,
            },
        );
    }
}

fn prompt(c: &mut TelegramClient, prompt: PublicPostPrompt) {
    c.dialog_search.phase = SearchPhase::Ready;
    c.dialog_search.public_prompt = Some(prompt);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(in crate::client) fn confirm(c: &mut TelegramClient, query: &str) {
    if query == c.dialog_search.query
        && c.dialog_search.filters.peers == SearchPeers::PublicPosts
        && matches!(
            c.dialog_search.public_prompt,
            Some(PublicPostPrompt::UseSlot { .. })
        )
    {
        c.dialog_search.public_prompt = None;
        request(c);
    }
}

pub(super) fn request_page(
    c: &mut TelegramClient,
    offset_rate: i32,
    offset_peer: InputPeer,
    offset_id: i32,
) {
    let text = &c.dialog_search.query;
    let hashtag = hashtag(text).map(str::to_owned);
    let req = channels::SearchPosts {
        query: hashtag.is_none().then(|| text.clone()),
        hashtag,
        offset_rate,
        offset_peer,
        offset_id,
        limit: PAGE_SIZE,
        allow_paid_stars: None,
    };
    c.dialog_search.phase = sync::send_directory_search(c, &req, PendingRpc::SearchGlobal);
}

pub(in crate::client) fn failed(c: &mut TelegramClient, reason: &str) {
    if c.dialog_search.filters.peers == SearchPeers::PublicPosts
        && reason == "PREMIUM_ACCOUNT_REQUIRED"
    {
        prompt(c, PublicPostPrompt::PremiumRequired);
    } else {
        sync::directory_error(c, &PendingRpc::SearchGlobal);
    }
}
