//! Only visible effect tiles request their preview stickers from the media queue.

use std::collections::HashMap;

use crangram_tl::api::{enums, types};

use super::{TelegramClient, effects_dice_emoji::EffectsDiceEmojiStore};
use crate::{
    DirtySlices, EffectPreview,
    media::{DownloadTarget, EffectFile},
};

// Telegram bounds compressed TGS stickers at 64 KiB (core.telegram.org/stickers).
const MAX_TGS_BYTES: usize = 64 * 1024;

pub(super) fn catalog(
    store: &mut EffectsDiceEmojiStore,
    effects: &[types::AvailableEffect],
    documents: Vec<enums::Document>,
) {
    let documents: HashMap<_, _> = documents
        .into_iter()
        .filter_map(|document| {
            let enums::Document::Document(doc) = document else {
                return None;
            };
            Some((doc.id, doc))
        })
        .collect();
    store.preview_documents.clear();
    store.animation_documents.clear();
    for effect in effects {
        let sticker = effect.effect_sticker_id;
        if let Some(doc) = documents.get(&sticker)
            && let Some(target) = asset(doc, EffectFile::Preview)
        {
            store.preview_documents.insert(sticker, target);
            store
                .state
                .previews
                .entry(sticker)
                .or_insert(EffectPreview::Available);
        }
        let (id, file) = match effect.effect_animation_id {
            Some(id) if id != sticker => (id, EffectFile::Animation),
            Some(_) => continue,
            None => (sticker, EffectFile::Premium),
        };
        if let Some(doc) = documents.get(&id)
            && let Some(target) = asset(doc, file)
        {
            store.animation_documents.insert(effect.id, target);
        }
    }
    store
        .state
        .previews
        .retain(|id, _| store.preview_documents.contains_key(id));
}

fn asset(doc: &types::Document, file: EffectFile) -> Option<DownloadTarget> {
    let size = match file {
        EffectFile::Premium => doc
            .video_thumbs
            .as_ref()?
            .iter()
            .find_map(|thumb| match thumb {
                enums::VideoSize::VideoSize(video) if video.r#type == "f" => {
                    usize::try_from(video.size).ok()
                }
                _ => None,
            })?,
        _ if doc.mime_type == "application/x-tgsticker" => usize::try_from(doc.size).ok()?,
        _ => return None,
    };
    let dc_id = i16::try_from(doc.dc_id).ok()?;
    if dc_id <= 0 || !(1..=MAX_TGS_BYTES).contains(&size) {
        return None;
    }
    Some(DownloadTarget::EffectSticker {
        file,
        doc_id: doc.id,
        access_hash: doc.access_hash,
        file_reference: doc.file_reference.clone(),
        dc_id,
        size,
    })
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
