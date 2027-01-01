//! The profile picker separates ordinary emoji from account-specific collectible gifts.
use std::collections::HashSet;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::account},
};

use super::{PendingRpc, TelegramClient, reactions, tracked_rpc};
use crate::{CustomEmojiMatch, DirtySlices, EmojiStatusList, StatusChoices};

pub(super) fn load(c: &mut TelegramClient, list: EmojiStatusList) {
    if !c.self_extended_profile.loaded
        || c.self_extended_profile.status_choices == StatusChoices::Loading(list)
    {
        return;
    }
    c.status_choices_seq = c.status_choices_seq.wrapping_add(1);
    let seq = c.status_choices_seq;
    c.self_extended_profile.status_choices = StatusChoices::Loading(list);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let pending = PendingRpc::StatusChoices(seq);
    let sent = match list {
        EmojiStatusList::Suggested => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &account::GetDefaultEmojiStatuses { hash: 0 },
            pending,
        ),
        EmojiStatusList::Collectibles => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &account::GetCollectibleEmojiStatuses { hash: 0 },
            pending,
        ),
        EmojiStatusList::Recent => tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &account::GetRecentEmojiStatuses { hash: 0 },
            pending,
        ),
    };
    if sent.is_err() {
        finish(c, seq, None);
    }
}

pub(super) fn finish(c: &mut TelegramClient, seq: u64, body: Option<&[u8]>) {
    let StatusChoices::Loading(list) = c.self_extended_profile.status_choices else {
        return;
    };
    if seq != c.status_choices_seq {
        return;
    }
    let response = body.and_then(|bytes| enums::account::EmojiStatuses::from_bytes(bytes).ok());
    c.self_extended_profile.status_choices =
        if let Some(enums::account::EmojiStatuses::EmojiStatuses(statuses)) = response {
            if list == EmojiStatusList::Collectibles {
                return collectibles(c, seq, statuses.statuses);
            }
            let mut seen = HashSet::new();
            let choices: Vec<_> = statuses
                .statuses
                .into_iter()
                .filter_map(|status| {
                    let enums::EmojiStatus::EmojiStatus(emoji) = status else {
                        return None;
                    };
                    let id = emoji.document_id;
                    (id != 0 && seen.insert(id)).then(|| CustomEmojiMatch {
                        document_id: id,
                        alt: c.custom_emoji_alts.get(&id).cloned().unwrap_or_default(),
                    })
                })
                .collect();
            reactions::request_missing_custom_emojis(
                c,
                choices.iter().map(|item| item.document_id),
            );
            StatusChoices::Ready(list, choices)
        } else {
            StatusChoices::Failed(list)
        };
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn collectibles(c: &mut TelegramClient, revision: u64, statuses: Vec<enums::EmojiStatus>) {
    let mut seen = HashSet::new();
    let mut documents = HashSet::new();
    let items: Vec<_> = statuses
        .into_iter()
        .filter_map(|item| {
            let enums::EmojiStatus::Collectible(gift) = item else {
                return None;
            };
            if gift.collectible_id == 0
                || gift.document_id == 0
                || gift.title.trim().is_empty()
                || !seen.insert(gift.collectible_id)
            {
                return None;
            }
            Some(crate::CollectibleStatus {
                id: gift.collectible_id,
                document_id: gift.document_id,
                title: gift.title,
                slug: gift.slug,
                revision,
            })
        })
        .collect();
    reactions::request_missing_custom_emojis(
        c,
        items
            .iter()
            .map(|item| item.document_id)
            .filter(|id| documents.insert(*id)),
    );
    c.self_extended_profile.status_choices = StatusChoices::Collectibles(items);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn refresh_labels(c: &mut TelegramClient) {
    let StatusChoices::Ready(_, choices) = &mut c.self_extended_profile.status_choices else {
        return;
    };
    let mut changed = false;
    for item in choices {
        if let Some(alt) = c.custom_emoji_alts.get(&item.document_id)
            && item.alt != *alt
        {
            item.alt.clone_from(alt);
            changed = true;
        }
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(super) fn changed(c: &mut TelegramClient, user: i64, status: &enums::EmojiStatus) {
    let next = crate::extended_profile::extract_emoji_status(Some(status));
    if let Some(account) = c.users.get_mut(&user) {
        account.emoji_status.clone_from(&next);
    }
    if let Some(info) = c.chat_info.as_mut()
        && info.chat == crate::ChatId::User(user)
    {
        info.extended.emoji_status.clone_from(&next);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
    if c.session.user_id == Some(user) {
        c.self_extended_profile.emoji_status = next;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}
