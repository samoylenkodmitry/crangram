//! The chat owns one animation. A new replay supersedes the previous playback.

use super::{
    TelegramClient,
    effects_dice_emoji::{self, EffectsDiceEmojiStore},
};
use crate::{
    ChatId, DirtySlices,
    media::{DownloadTarget, EffectFile},
};

pub(super) fn request(c: &mut TelegramClient, playback_id: u64) {
    let store = &mut c.effects_dice_emoji;
    let Some(burst) = &store.state.active_effect_burst else {
        return;
    };
    if burst.playback_id != playback_id || burst.animation.is_some() {
        return;
    }
    if !store
        .state
        .available_effects
        .iter()
        .any(|item| item.id == burst.effect_id)
    {
        store.awaiting_catalog = true;
        effects_dice_emoji::handle_load_effects(c);
        if !c.effects_dice_emoji.state.effects_loading {
            cancel(c);
        }
        return;
    }
    enqueue(c);
}

pub(super) fn catalog_ready(c: &mut TelegramClient) {
    if std::mem::take(&mut c.effects_dice_emoji.awaiting_catalog) {
        enqueue(c);
    }
}

pub(super) fn catalog_failed(c: &mut TelegramClient) -> bool {
    if !c.effects_dice_emoji.awaiting_catalog {
        return false;
    }
    cancel(c);
    true
}

fn enqueue(c: &mut TelegramClient) {
    let store = &c.effects_dice_emoji;
    let Some(burst) = &store.state.active_effect_burst else {
        return;
    };
    let Some(target @ DownloadTarget::EffectSticker { doc_id, file, .. }) =
        store.animation_documents.get(&burst.effect_id)
    else {
        cancel(c);
        return;
    };
    let key = match file {
        EffectFile::Premium => format!("effect_premium_{doc_id}"),
        EffectFile::Animation => format!("effect_animation_{doc_id}"),
        EffectFile::Preview => return,
    };
    c.media.enqueue_download(key, target.clone());
}

pub(super) fn complete(
    c: &mut TelegramClient,
    target: &DownloadTarget,
    data: Option<Vec<u8>>,
) -> DirtySlices {
    let store = &mut c.effects_dice_emoji;
    let Some(burst) = &mut store.state.active_effect_burst else {
        return DirtySlices::NONE;
    };
    let Some(DownloadTarget::EffectSticker {
        doc_id, file, size, ..
    }) = store.animation_documents.get(&burst.effect_id)
    else {
        return DirtySlices::NONE;
    };
    if burst.animation.is_some()
        || !matches!(target,
        DownloadTarget::EffectSticker { doc_id: id, file: kind, .. }
            if id == doc_id && kind == file)
    {
        return DirtySlices::NONE;
    }
    if let Some(bytes) = data.filter(|bytes| bytes.len() == *size) {
        burst.animation = Some(bytes.into());
    } else {
        store.state.active_effect_burst = None;
    }
    DirtySlices::EFFECTS_DICE_EMOJI
}

pub(super) fn finish(c: &mut TelegramClient, playback_id: u64) {
    if c.effects_dice_emoji
        .state
        .active_effect_burst
        .as_ref()
        .is_some_and(|b| b.playback_id == playback_id)
    {
        cancel(c);
    }
}

pub(super) fn cancel(c: &mut TelegramClient) {
    c.effects_dice_emoji.awaiting_catalog = false;
    if c.effects_dice_emoji
        .state
        .active_effect_burst
        .take()
        .is_some()
    {
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
    }
}

pub(super) fn promote(store: &mut EffectsDiceEmojiStore, chat: ChatId, temp: i64, real: i64) {
    if let Some(rows) = store.message_effects_by_chat.get_mut(&chat.stable_key())
        && let Some(index) = rows.iter().position(|(mid, _)| *mid == temp)
    {
        if rows.iter().any(|(mid, _)| *mid == real) {
            rows.swap_remove(index);
        } else {
            rows[index].0 = real;
        }
    }
    if let Some(burst) = &mut store.state.active_effect_burst
        && burst.chat == chat
        && burst.message_id == temp
    {
        burst.message_id = real;
    }
}

pub(super) fn forget(c: &mut TelegramClient, chat: ChatId, ids: &[i64]) {
    let store = &mut c.effects_dice_emoji;
    if let Some(rows) = store.message_effects_by_chat.get_mut(&chat.stable_key()) {
        rows.retain(|(id, _)| !ids.contains(id));
    }
    if store
        .state
        .active_effect_burst
        .as_ref()
        .is_some_and(|burst| burst.chat == chat && ids.contains(&burst.message_id))
    {
        cancel(c);
    }
}
