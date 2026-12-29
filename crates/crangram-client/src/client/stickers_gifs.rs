//! Client RPC orchestration for sticker pack discovery, install/uninstall,
//! reordering, favorites, recents, pack creation, and inline GIF search/save (`C07`).

use std::collections::{HashMap, HashSet};

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    PendingRpc, TelegramClient,
    expressions::{self, doc_dimensions, extract_doc_stripped_thumb, sticker_alt_emoji},
    format_rpc_error, random_i64, sync, tracked_rpc,
};
use crate::{
    ChatId, CreateStickerPackDraft, DirtySlices, DiscoveredStickerSet, GifSaveAction,
    GifSearchResultItem, SavedGifItem, StickerFavoriteAction, StickerGifCatalogState, StickerItem,
    StickerSetMove, StickerSetSummary,
    media::{NewUpload, UploadPayload},
    stickers_gifs::{move_sticker_set_order, validate_sticker_pack_draft},
};

const GIF_BOT_USERNAME: &str = "gif";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GifSearchPage {
    Replace,
    Append,
}

pub(crate) fn is_pack_mutation_busy(c: &TelegramClient) -> bool {
    c.sticker_gif_catalog.mutating_packs || c.media.has_pending_sticker_pack_upload()
}

pub(crate) fn handle_load_faved_and_recent_stickers(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    c.sticker_gif_catalog.loading_discovery = true;
    c.sticker_gif_catalog.error = None;
    c.send_rpc_tracked(
        &functions::messages::GetFavedStickers { hash: 0 },
        PendingRpc::GetFavedStickers,
    );
    c.send_rpc_tracked(
        &functions::messages::GetRecentStickers {
            attached: false,
            hash: 0,
        },
        PendingRpc::GetRecentStickers,
    );
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_faved_stickers(c: &mut TelegramClient, body: &[u8]) {
    c.sticker_gif_catalog.loading_discovery = false;
    let Ok(resp) = enums::messages::FavedStickers::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    };
    if let enums::messages::FavedStickers::FavedStickers(faved) = resp {
        c.sticker_gif_catalog.faved_stickers = decode_sticker_list(&faved.packs, faved.stickers);
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_recent_stickers(c: &mut TelegramClient, body: &[u8]) {
    c.sticker_gif_catalog.loading_discovery = false;
    let Ok(resp) = enums::messages::RecentStickers::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    };
    if let enums::messages::RecentStickers::RecentStickers(recent) = resp {
        c.sticker_gif_catalog.recent_stickers = decode_sticker_list(&recent.packs, recent.stickers);
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_fave_sticker(
    c: &mut TelegramClient,
    doc_id: i64,
    access_hash: i64,
    file_reference: Vec<u8>,
    action: StickerFavoriteAction,
) {
    if !c.link.is_ready() {
        return;
    }
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = None;
    let req = functions::messages::FaveSticker {
        id: enums::InputDocument::InputDocument(types::InputDocument {
            id: doc_id,
            access_hash,
            file_reference,
        }),
        unfave: action == StickerFavoriteAction::Remove,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::FaveSticker { doc_id, action },
    ) {
        set_error(c, err);
    }
}

pub(crate) fn on_fave_sticker(
    c: &mut TelegramClient,
    doc_id: i64,
    action: StickerFavoriteAction,
    body: &[u8],
) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Could not update favorite stickers.".into());
        return;
    }
    match action {
        StickerFavoriteAction::Add => {
            if !c
                .sticker_gif_catalog
                .faved_stickers
                .iter()
                .any(|s| s.doc_id == doc_id)
                && let Some(item) = find_known_sticker(c, doc_id)
            {
                c.sticker_gif_catalog.faved_stickers.insert(0, item);
            }
            c.sticker_gif_catalog.status_message = Some("Added sticker to favorites.".into());
        }
        StickerFavoriteAction::Remove => {
            c.sticker_gif_catalog
                .faved_stickers
                .retain(|s| s.doc_id != doc_id);
            c.sticker_gif_catalog.status_message = Some("Removed sticker from favorites.".into());
        }
    }
    c.sticker_gif_catalog.error = None;
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_clear_recent_stickers(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = None;
    let req = functions::messages::ClearRecentStickers { attached: false };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ClearRecentStickers,
    ) {
        set_error(c, err);
    }
}

pub(crate) fn on_recent_stickers_cleared(c: &mut TelegramClient, body: &[u8]) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Could not clear recent stickers.".into());
        return;
    }
    c.sticker_gif_catalog.recent_stickers.clear();
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = Some("Recent stickers cleared.".into());
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_load_featured_stickers(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    c.sticker_gif_catalog.loading_discovery = true;
    c.sticker_gif_catalog.error = None;
    c.send_rpc_tracked(
        &functions::messages::GetFeaturedStickers { hash: 0 },
        PendingRpc::GetFeaturedStickers,
    );
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_featured_stickers(c: &mut TelegramClient, body: &[u8]) {
    c.sticker_gif_catalog.loading_discovery = false;
    let Ok(resp) = enums::messages::FeaturedStickers::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    };
    if let enums::messages::FeaturedStickers::FeaturedStickers(featured) = resp {
        let installed: HashSet<i64> = c
            .expression_picker
            .sticker_sets
            .iter()
            .map(|s| s.id)
            .collect();
        let unread_ids: HashSet<i64> = featured.unread.iter().copied().collect();
        c.sticker_gif_catalog.featured_sets = featured
            .sets
            .into_iter()
            .map(|covered| decode_covered_set(covered, &installed, &unread_ids))
            .collect();
        if !featured.unread.is_empty() && c.link.is_ready() {
            c.send_rpc_tracked(
                &functions::messages::ReadFeaturedStickers {
                    id: featured.unread,
                },
                PendingRpc::ReadFeaturedStickers,
            );
        }
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_search_sticker_sets(c: &mut TelegramClient, query: String) {
    let trimmed = query.trim().to_owned();
    c.sticker_search_seq = c.sticker_search_seq.wrapping_add(1);
    let seq = c.sticker_search_seq;
    c.sticker_gif_catalog
        .sticker_search_query
        .clone_from(&trimmed);
    c.sticker_gif_catalog.error = None;
    if trimmed.is_empty() {
        c.sticker_gif_catalog.search_sets.clear();
        c.sticker_gif_catalog.loading_discovery = false;
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    }
    if !c.link.is_ready() {
        return;
    }
    c.sticker_gif_catalog.loading_discovery = true;
    let req = functions::messages::SearchStickerSets {
        exclude_featured: false,
        q: trimmed,
        hash: 0,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SearchStickerSets { seq },
    ) {
        c.sticker_gif_catalog.loading_discovery = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_search_sticker_sets(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.sticker_search_seq {
        return;
    }
    c.sticker_gif_catalog.loading_discovery = false;
    let Ok(resp) = enums::messages::FoundStickerSets::from_bytes(body) else {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
        return;
    };
    if let enums::messages::FoundStickerSets::FoundStickerSets(found) = resp {
        let installed: HashSet<i64> = c
            .expression_picker
            .sticker_sets
            .iter()
            .map(|s| s.id)
            .collect();
        let empty_unread = HashSet::new();
        c.sticker_gif_catalog.search_sets = found
            .sets
            .into_iter()
            .map(|covered| decode_covered_set(covered, &installed, &empty_unread))
            .collect();
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_install_sticker_set(
    c: &mut TelegramClient,
    set_id: i64,
    access_hash: i64,
    short_name: String,
) {
    if is_pack_mutation_busy(c) || !c.link.is_ready() {
        return;
    }
    let stickerset = if set_id != 0 {
        enums::InputStickerSet::Id(types::InputStickerSetId {
            id: set_id,
            access_hash,
        })
    } else if !short_name.trim().is_empty() {
        enums::InputStickerSet::ShortName(types::InputStickerSetShortName {
            short_name: short_name.trim().to_owned(),
        })
    } else {
        return;
    };
    c.sticker_gif_catalog.mutating_packs = true;
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = None;
    let req = functions::messages::InstallStickerSet {
        stickerset,
        archived: false,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::InstallStickerSet { set_id },
    ) {
        c.sticker_gif_catalog.mutating_packs = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_sticker_set_installed(c: &mut TelegramClient, set_id: i64, body: &[u8]) {
    c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
    let Ok(result) = enums::messages::StickerSetInstallResult::from_bytes(body) else {
        set_error(c, "Unexpected sticker install reply from Telegram.".into());
        return;
    };
    mark_discovered_installed(c, set_id, true);
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = Some(match result {
        enums::messages::StickerSetInstallResult::Success(_) => "Sticker pack installed.".into(),
        enums::messages::StickerSetInstallResult::Archive(arch) => format!(
            "Sticker pack installed ({} older pack{} archived).",
            arch.sets.len(),
            if arch.sets.len() == 1 { "" } else { "s" }
        ),
    });
    c.send_rpc_tracked(
        &functions::messages::GetAllStickers { hash: 0 },
        PendingRpc::GetAllStickers,
    );
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_uninstall_sticker_set(c: &mut TelegramClient, set_id: i64, access_hash: i64) {
    if is_pack_mutation_busy(c) || !c.link.is_ready() {
        return;
    }
    c.sticker_gif_catalog.mutating_packs = true;
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = None;
    let req = functions::messages::UninstallStickerSet {
        stickerset: enums::InputStickerSet::Id(types::InputStickerSetId {
            id: set_id,
            access_hash,
        }),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UninstallStickerSet { set_id },
    ) {
        c.sticker_gif_catalog.mutating_packs = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_sticker_set_uninstalled(c: &mut TelegramClient, set_id: i64, body: &[u8]) {
    c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Could not uninstall sticker pack.".into());
        return;
    }
    c.expression_picker.sticker_sets.retain(|s| s.id != set_id);
    if c.expression_picker.selected_set_id == Some(set_id) {
        c.expression_picker.stickers.clear();
        if let Some(first) = c.expression_picker.sticker_sets.first().cloned() {
            expressions::handle_select_sticker_set(c, first.id, first.access_hash);
        } else {
            c.expression_picker.selected_set_id = None;
        }
    }
    mark_discovered_installed(c, set_id, false);
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = Some("Sticker pack removed.".into());
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_move_sticker_set(
    c: &mut TelegramClient,
    set_id: i64,
    direction: StickerSetMove,
) {
    if is_pack_mutation_busy(c) || !c.link.is_ready() {
        return;
    }
    let installed_ids: Vec<i64> = c
        .expression_picker
        .sticker_sets
        .iter()
        .map(|s| s.id)
        .collect();
    let Some(order) = move_sticker_set_order(&installed_ids, set_id, direction) else {
        return;
    };
    c.sticker_gif_catalog.mutating_packs = true;
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = None;
    let req = functions::messages::ReorderStickerSets {
        masks: false,
        emojis: false,
        order: order.clone(),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ReorderStickerSets { order },
    ) {
        c.sticker_gif_catalog.mutating_packs = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_sticker_sets_reordered(c: &mut TelegramClient, order: &[i64], body: &[u8]) {
    c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Could not reorder sticker packs.".into());
        return;
    }
    let rank: HashMap<i64, usize> = order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    c.expression_picker
        .sticker_sets
        .sort_by_key(|s| rank.get(&s.id).copied().unwrap_or(usize::MAX));
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = Some("Sticker packs reordered.".into());
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_create_sticker_pack(c: &mut TelegramClient, draft: CreateStickerPackDraft) {
    if is_pack_mutation_busy(c) {
        return;
    }
    let valid = match validate_sticker_pack_draft(&draft) {
        Ok(v) => v,
        Err(msg) => {
            set_error(c, msg.to_owned());
            return;
        }
    };
    if !c.link.is_ready() {
        set_error(
            c,
            "Connect to Telegram before creating a sticker pack.".into(),
        );
        return;
    }
    c.sticker_gif_catalog.mutating_packs = true;
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = None;
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: valid.file_name.clone(),
        bytes: valid.bytes,
        payload: UploadPayload::CreateStickerPack {
            title: valid.title,
            short_name: valid.short_name,
            emoji: valid.emoji,
            file_name: valid.file_name,
        },
    }) {
        c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
        set_error(c, err.to_string());
        return;
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_sticker_file_uploaded(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    title: String,
    short_name: String,
    emoji: String,
    file_name: String,
) {
    let mime_type = if file_name.to_ascii_lowercase().ends_with(".png") {
        "image/png"
    } else if file_name.to_ascii_lowercase().ends_with(".webm") {
        "video/webm"
    } else {
        "image/webp"
    }
    .to_owned();
    let req = functions::messages::UploadMedia {
        business_connection_id: None,
        peer: enums::InputPeer::Self_(types::InputPeerSelf),
        media: enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: false,
            spoiler: false,
            file: input_file,
            thumb: None,
            mime_type,
            attributes: vec![enums::DocumentAttribute::Filename(
                types::DocumentAttributeFilename { file_name },
            )],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        })),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UploadStickerPackMedia {
            title,
            short_name,
            emoji,
        },
    ) {
        c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
        set_error(c, err);
    }
}

pub(crate) fn on_sticker_media_uploaded(
    c: &mut TelegramClient,
    title: String,
    short_name: String,
    emoji: String,
    body: &[u8],
) {
    let doc = match enums::MessageMedia::from_bytes(body) {
        Ok(enums::MessageMedia::Document(media)) => match media.document {
            Some(enums::Document::Document(doc)) => doc,
            _ => {
                c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
                set_error(c, "Telegram did not return a sticker document.".into());
                return;
            }
        },
        _ => {
            c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
            set_error(c, "Unexpected sticker upload reply from Telegram.".into());
            return;
        }
    };
    let req = functions::stickers::CreateStickerSet {
        masks: false,
        emojis: false,
        text_color: false,
        user_id: enums::InputUser::Self_(types::InputUserSelf),
        title: title.clone(),
        short_name,
        thumb: None,
        stickers: vec![types::InputStickerSetItem {
            document: enums::InputDocument::InputDocument(types::InputDocument {
                id: doc.id,
                access_hash: doc.access_hash,
                file_reference: doc.file_reference,
            }),
            emoji,
            mask_coords: None,
            keywords: None,
        }],
        software: Some("crangram".into()),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::CreateStickerSet { title },
    ) {
        c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
        set_error(c, err);
    }
}

pub(crate) fn on_sticker_pack_created(c: &mut TelegramClient, title: String, body: &[u8]) {
    c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
    let Ok(enums::messages::StickerSet::StickerSet(set)) =
        enums::messages::StickerSet::from_bytes(body)
    else {
        set_error(
            c,
            "Unexpected sticker pack creation reply from Telegram.".into(),
        );
        return;
    };
    let summary = StickerSetSummary {
        id: set.set.id,
        access_hash: set.set.access_hash,
        title: set.set.title.clone(),
        short_name: set.set.short_name.clone(),
        count: set.set.count,
    };
    let new_id = summary.id;
    c.expression_picker
        .sticker_sets
        .retain(|existing| existing.id != new_id);
    c.expression_picker.sticker_sets.insert(0, summary);
    c.expression_picker.selected_set_id = Some(new_id);
    c.expression_picker.stickers = decode_sticker_list(&set.packs, set.documents);
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = Some(format!("Created sticker pack \"{title}\"."));
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_pack_upload_failed(c: &mut TelegramClient) {
    c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
    set_error(c, "Sticker image upload failed.".into());
}

pub(crate) fn handle_save_gif(
    c: &mut TelegramClient,
    doc_id: i64,
    access_hash: i64,
    file_reference: Vec<u8>,
    action: GifSaveAction,
) {
    if !c.link.is_ready() {
        return;
    }
    c.sticker_gif_catalog.error = None;
    c.sticker_gif_catalog.status_message = None;
    let req = functions::messages::SaveGif {
        id: enums::InputDocument::InputDocument(types::InputDocument {
            id: doc_id,
            access_hash,
            file_reference,
        }),
        unsave: action == GifSaveAction::Remove,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SaveGif { doc_id, action },
    ) {
        set_error(c, err);
    }
}

pub(crate) fn on_gif_saved(
    c: &mut TelegramClient,
    doc_id: i64,
    action: GifSaveAction,
    body: &[u8],
) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Could not update saved GIFs.".into());
        return;
    }
    match action {
        GifSaveAction::Save => {
            if !c
                .expression_picker
                .saved_gifs
                .iter()
                .any(|g| g.doc_id == doc_id)
                && let Some(item) = c
                    .sticker_gif_catalog
                    .gif_search_results
                    .iter()
                    .find_map(|r| r.doc.as_ref().filter(|d| d.doc_id == doc_id).cloned())
            {
                c.expression_picker.saved_gifs.insert(0, item);
            }
            c.sticker_gif_catalog.status_message = Some("GIF saved.".into());
        }
        GifSaveAction::Remove => {
            c.expression_picker
                .saved_gifs
                .retain(|g| g.doc_id != doc_id);
            c.sticker_gif_catalog.status_message = Some("GIF removed from saved.".into());
        }
    }
    c.sticker_gif_catalog.error = None;
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_search_gifs(
    c: &mut TelegramClient,
    chat: ChatId,
    query: String,
    offset: String,
) {
    if chat.is_secret() {
        set_error(c, "GIF search is not available in secret chats.".into());
        return;
    }
    let trimmed = query.trim().to_owned();
    c.gif_search_seq = c.gif_search_seq.wrapping_add(1);
    let seq = c.gif_search_seq;
    let page = if offset.is_empty() {
        GifSearchPage::Replace
    } else {
        GifSearchPage::Append
    };
    if page == GifSearchPage::Replace {
        c.sticker_gif_catalog.gif_search_query.clone_from(&trimmed);
        c.sticker_gif_catalog.gif_next_offset = None;
        c.sticker_gif_catalog.gif_query_id = None;
        if trimmed.is_empty() {
            c.sticker_gif_catalog.gif_search_results.clear();
            c.sticker_gif_catalog.loading_gif_search = false;
            c.mark_dirty_slices(DirtySlices::EXPRESSION);
            return;
        }
    }
    if !c.link.is_ready() {
        return;
    }
    c.sticker_gif_catalog.loading_gif_search = true;
    c.sticker_gif_catalog.error = None;
    if let Some(bot) = c.gif_bot_user.clone() {
        dispatch_inline_gif_query(c, seq, chat, bot, trimmed, offset, page);
    } else {
        c.pending_gif_search = Some((seq, chat, trimmed, offset));
        let req = functions::contacts::ResolveUsername {
            username: GIF_BOT_USERNAME.to_owned(),
            referer: None,
        };
        if let Err(err) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::ResolveGifBot { seq },
        ) {
            c.sticker_gif_catalog.loading_gif_search = false;
            c.pending_gif_search = None;
            set_error(c, err);
            return;
        }
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_gif_bot_resolved(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    let Ok(resolved) = types::contacts::ResolvedPeer::from_bytes(body) else {
        if seq == c.gif_search_seq {
            c.sticker_gif_catalog.loading_gif_search = false;
            set_error(c, "Could not resolve @gif bot.".into());
        }
        return;
    };
    let bot_user = resolved.users.iter().find_map(|u| match u {
        enums::User::User(user) => Some(types::InputUser {
            user_id: user.id,
            access_hash: user.access_hash.unwrap_or(0),
        }),
        enums::User::Empty(_) => None,
    });
    let Some(bot) = bot_user else {
        if seq == c.gif_search_seq {
            c.sticker_gif_catalog.loading_gif_search = false;
            set_error(c, "Could not resolve @gif bot.".into());
        }
        return;
    };
    c.gif_bot_user = Some(bot.clone());
    let Some((pending_seq, chat, query, offset)) = c.pending_gif_search.take() else {
        return;
    };
    if pending_seq != c.gif_search_seq {
        return;
    }
    let page = if offset.is_empty() {
        GifSearchPage::Replace
    } else {
        GifSearchPage::Append
    };
    dispatch_inline_gif_query(c, pending_seq, chat, bot, query, offset, page);
}

fn dispatch_inline_gif_query(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    bot: types::InputUser,
    query: String,
    offset: String,
    page: GifSearchPage,
) {
    let Some(peer) = c.input_peer_for(chat) else {
        c.sticker_gif_catalog.loading_gif_search = false;
        set_error(c, "Chat is unavailable for GIF search.".into());
        return;
    };
    let req = functions::messages::GetInlineBotResults {
        bot: enums::InputUser::InputUser(bot),
        peer,
        geo_point: None,
        query,
        offset,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SearchGifs { seq, page },
    ) {
        c.sticker_gif_catalog.loading_gif_search = false;
        set_error(c, err);
    }
}

pub(crate) fn on_gif_search_results(
    c: &mut TelegramClient,
    seq: u64,
    page: GifSearchPage,
    body: &[u8],
) {
    if seq != c.gif_search_seq {
        return;
    }
    c.sticker_gif_catalog.loading_gif_search = false;
    let Ok(results) = types::messages::BotResults::from_bytes(body) else {
        set_error(c, "Unexpected GIF search reply from Telegram.".into());
        return;
    };
    c.sticker_gif_catalog.gif_query_id = Some(results.query_id);
    c.sticker_gif_catalog.gif_next_offset = results.next_offset.filter(|o| !o.is_empty());
    let decoded: Vec<GifSearchResultItem> = results
        .results
        .into_iter()
        .filter_map(decode_gif_inline_result)
        .collect();
    if page == GifSearchPage::Append {
        let existing: HashSet<String> = c
            .sticker_gif_catalog
            .gif_search_results
            .iter()
            .map(|r| r.id.clone())
            .collect();
        for item in decoded {
            if !existing.contains(&item.id) {
                c.sticker_gif_catalog.gif_search_results.push(item);
            }
        }
    } else {
        c.sticker_gif_catalog.gif_search_results = decoded;
    }
    c.sticker_gif_catalog.error = None;
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn handle_send_inline_gif(
    c: &mut TelegramClient,
    chat: ChatId,
    query_id: i64,
    result_id: String,
    reply_to_id: Option<i64>,
) {
    if chat.is_secret() || !c.link.is_ready() || result_id.trim().is_empty() {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let reply_to = super::DraftTarget::active(c, chat).reply_header(reply_to_id);
    let req = functions::messages::SendInlineBotResult {
        silent: false,
        background: false,
        clear_draft: false,
        hide_via: false,
        peer,
        reply_to,
        random_id: random_i64(),
        query_id,
        id: result_id,
        schedule_date: None,
        send_as: None,
        quick_reply_shortcut: None,
        allow_paid_stars: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SendInlineGif,
    ) {
        set_error(c, err);
    }
}

pub(crate) fn on_inline_gif_sent(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
    }
}

pub(crate) fn on_update_read_featured_stickers(c: &mut TelegramClient) {
    for set in &mut c.sticker_gif_catalog.featured_sets {
        set.unread = false;
    }
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}

pub(crate) fn on_update_recent_stickers(c: &mut TelegramClient) {
    if c.link.is_ready() {
        c.send_rpc_tracked(
            &functions::messages::GetRecentStickers {
                attached: false,
                hash: 0,
            },
            PendingRpc::GetRecentStickers,
        );
    }
}

pub(crate) fn on_update_faved_stickers(c: &mut TelegramClient) {
    if c.link.is_ready() {
        c.send_rpc_tracked(
            &functions::messages::GetFavedStickers { hash: 0 },
            PendingRpc::GetFavedStickers,
        );
    }
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.sticker_gif_catalog.loading_discovery = false;
    c.sticker_gif_catalog.loading_gif_search = false;
    c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
    c.pending_gif_search = None;
    set_error(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let had_work = c.sticker_gif_catalog.loading_discovery
        || c.sticker_gif_catalog.loading_gif_search
        || c.sticker_gif_catalog.mutating_packs;
    c.sticker_gif_catalog.loading_discovery = false;
    c.sticker_gif_catalog.loading_gif_search = false;
    c.sticker_gif_catalog.mutating_packs = c.media.has_pending_sticker_pack_upload();
    c.pending_gif_search = None;
    if had_work {
        c.mark_dirty_slices(DirtySlices::EXPRESSION);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.sticker_gif_catalog = StickerGifCatalogState::default();
    c.gif_bot_user = None;
    c.pending_gif_search = None;
    c.sticker_search_seq = 0;
    c.gif_search_seq = 0;
}

pub(crate) fn sync_installed_flags(c: &mut TelegramClient) {
    let installed: HashSet<i64> = c
        .expression_picker
        .sticker_sets
        .iter()
        .map(|s| s.id)
        .collect();
    for set in &mut c.sticker_gif_catalog.featured_sets {
        set.installed = installed.contains(&set.id);
    }
    for set in &mut c.sticker_gif_catalog.search_sets {
        set.installed = installed.contains(&set.id);
    }
}

fn mark_discovered_installed(c: &mut TelegramClient, set_id: i64, installed: bool) {
    for set in &mut c.sticker_gif_catalog.featured_sets {
        if set.id == set_id {
            set.installed = installed;
        }
    }
    for set in &mut c.sticker_gif_catalog.search_sets {
        if set.id == set_id {
            set.installed = installed;
        }
    }
}

fn find_known_sticker(c: &TelegramClient, doc_id: i64) -> Option<StickerItem> {
    c.expression_picker
        .stickers
        .iter()
        .chain(c.sticker_gif_catalog.recent_stickers.iter())
        .chain(c.sticker_gif_catalog.faved_stickers.iter())
        .find(|s| s.doc_id == doc_id)
        .cloned()
}

fn decode_sticker_list(
    packs: &[types::StickerPack],
    documents: Vec<enums::Document>,
) -> Vec<StickerItem> {
    let mut emoji_by_doc = HashMap::new();
    for pack in packs {
        for &doc_id in &pack.documents {
            emoji_by_doc
                .entry(doc_id)
                .or_insert_with(|| pack.emoticon.clone());
        }
    }
    documents
        .into_iter()
        .filter_map(|doc| {
            let enums::Document::Document(d) = doc else {
                return None;
            };
            let emoji = emoji_by_doc
                .remove(&d.id)
                .or_else(|| sticker_alt_emoji(&d.attributes))
                .unwrap_or_else(|| "⭐".to_owned());
            let thumb_bytes = extract_doc_stripped_thumb(d.thumbs.as_deref());
            Some(StickerItem {
                doc_id: d.id,
                access_hash: d.access_hash,
                file_reference: d.file_reference,
                emoji,
                mime_type: d.mime_type,
                thumb_bytes,
            })
        })
        .collect()
}

fn decode_covered_set(
    covered: enums::StickerSetCovered,
    installed: &HashSet<i64>,
    unread_ids: &HashSet<i64>,
) -> DiscoveredStickerSet {
    let (set, cover_doc) = match covered {
        enums::StickerSetCovered::StickerSetCovered(c) => (c.set, Some(c.cover)),
        enums::StickerSetCovered::StickerSetMultiCovered(c) => {
            let first = c.covers.into_iter().next();
            (c.set, first)
        }
        enums::StickerSetCovered::StickerSetFullCovered(c) => {
            let first = c.documents.into_iter().next();
            (c.set, first)
        }
        enums::StickerSetCovered::StickerSetNoCovered(c) => (c.set, None),
    };
    let (cover_emoji, cover_thumb) = match cover_doc {
        Some(enums::Document::Document(d)) => (
            sticker_alt_emoji(&d.attributes).unwrap_or_else(|| "⭐".to_owned()),
            extract_doc_stripped_thumb(d.thumbs.as_deref()),
        ),
        _ => ("⭐".to_owned(), None),
    };
    DiscoveredStickerSet {
        id: set.id,
        access_hash: set.access_hash,
        title: set.title,
        short_name: set.short_name,
        count: set.count,
        installed: installed.contains(&set.id) || set.installed_date.is_some(),
        unread: unread_ids.contains(&set.id),
        cover_emoji,
        cover_thumb,
    }
}

fn decode_gif_inline_result(res: enums::BotInlineResult) -> Option<GifSearchResultItem> {
    match res {
        enums::BotInlineResult::BotInlineMediaResult(m) => {
            let doc = match m.document {
                Some(enums::Document::Document(d)) => {
                    let (width, height) = doc_dimensions(&d.attributes);
                    let thumb_bytes = extract_doc_stripped_thumb(d.thumbs.as_deref());
                    Some(SavedGifItem {
                        doc_id: d.id,
                        access_hash: d.access_hash,
                        file_reference: d.file_reference,
                        width,
                        height,
                        mime_type: d.mime_type,
                        thumb_bytes,
                    })
                }
                _ => None,
            };
            let (width, height, thumb_bytes) = doc.as_ref().map_or((240, 180, None), |d| {
                (d.width, d.height, d.thumb_bytes.clone())
            });
            Some(GifSearchResultItem {
                id: m.id,
                title: m.title.unwrap_or_else(|| "GIF".into()),
                width,
                height,
                thumb_bytes,
                doc,
            })
        }
        enums::BotInlineResult::BotInlineResult(r) => Some(GifSearchResultItem {
            id: r.id,
            title: r.title.unwrap_or_else(|| "GIF".into()),
            width: 240,
            height: 180,
            thumb_bytes: None,
            doc: None,
        }),
    }
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.sticker_gif_catalog.error = Some(message);
    c.mark_dirty_slices(DirtySlices::EXPRESSION);
}
