//! Only visible effect tiles request their preview stickers from the media queue.

use std::collections::HashSet;

use crangram_tl::api::{enums, types};

use super::{TelegramClient, effects_dice_emoji::EffectsDiceEmojiStore};
use crate::{DirtySlices, EffectPreview, media::DownloadTarget};

// Telegram bounds compressed TGS stickers at 64 KiB (core.telegram.org/stickers).
const MAX_TGS_BYTES: usize = 64 * 1024;

pub(super) fn catalog(
    store: &mut EffectsDiceEmojiStore,
    effects: &[types::AvailableEffect],
    documents: Vec<enums::Document>,
) {
    let requested: HashSet<_> = effects
        .iter()
        .map(|effect| effect.effect_sticker_id)
        .collect();
    store.preview_documents.clear();
    for document in documents {
        let enums::Document::Document(doc) = document else {
            continue;
        };
        if !requested.contains(&doc.id) || doc.mime_type != "application/x-tgsticker" {
            continue;
        }
        let (Ok(dc_id), Ok(size)) = (i16::try_from(doc.dc_id), usize::try_from(doc.size)) else {
            continue;
        };
        if dc_id <= 0 || !(1..=MAX_TGS_BYTES).contains(&size) {
            continue;
        }
        store.preview_documents.insert(
            doc.id,
            DownloadTarget::EffectSticker {
                doc_id: doc.id,
                access_hash: doc.access_hash,
                file_reference: doc.file_reference,
                dc_id,
                size,
            },
        );
        store
            .state
            .previews
            .entry(doc.id)
            .or_insert(EffectPreview::Available);
    }
    store
        .state
        .previews
        .retain(|id, _| store.preview_documents.contains_key(id));
}

pub(super) fn request(c: &mut TelegramClient, id: i64) {
    let store = &c.effects_dice_emoji;
    if matches!(
        store.state.previews.get(&id),
        Some(EffectPreview::Available)
    ) && let Some(target) = store.preview_documents.get(&id)
    {
        c.media
            .enqueue_download(format!("effect_sticker_{id}"), target.clone());
    }
}

pub(super) fn loaded(c: &mut TelegramClient, id: i64, bytes: Vec<u8>) -> DirtySlices {
    let store = &mut c.effects_dice_emoji;
    if let Some(DownloadTarget::EffectSticker { size, .. }) = store.preview_documents.get(&id)
        && bytes.len() == *size
    {
        store
            .state
            .previews
            .insert(id, EffectPreview::Ready(bytes.into()));
        DirtySlices::EFFECTS_DICE_EMOJI
    } else {
        DirtySlices::NONE
    }
}
