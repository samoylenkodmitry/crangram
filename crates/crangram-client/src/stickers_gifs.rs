//! Sticker pack discovery, installation, favorites, recents, ordering, creation,
//! and GIF search / save controls (`C07`).

use crate::model::{SavedGifItem, SharedBytes, StickerItem};

/// Maximum UTF-8 character length accepted for a new sticker pack title.
pub const MAX_STICKER_PACK_TITLE_CHARS: usize = 64;

/// Maximum ASCII character length accepted for a new sticker pack short name.
pub const MAX_STICKER_PACK_SHORT_NAME_CHARS: usize = 64;

/// Maximum byte size accepted for a static sticker upload (512 KiB).
pub const MAX_STICKER_UPLOAD_BYTES: usize = 512 * 1024;

/// Action to add or remove a sticker from Telegram favorites (`messages.faveSticker`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickerFavoriteAction {
    /// Add the sticker to favorites (`unfave = false`).
    Add,
    /// Remove the sticker from favorites (`unfave = true`).
    Remove,
}

/// Direction to move an installed sticker pack (`messages.reorderStickerSets`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickerSetMove {
    /// Move earlier (towards index 0).
    Up,
    /// Move later (towards the end of installed sets).
    Down,
}

/// Action to save or unsave a GIF in Telegram (`messages.saveGif`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GifSaveAction {
    /// Save the GIF to the account's saved GIFs (`unsave = false`).
    Save,
    /// Remove the GIF from saved GIFs (`unsave = true`).
    Remove,
}

/// Featured or searched sticker pack summary returned by discovery RPCs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredStickerSet {
    /// Telegram sticker set ID.
    pub id: i64,
    /// Telegram sticker set access hash.
    pub access_hash: i64,
    /// Display pack title.
    pub title: String,
    /// Short slug name.
    pub short_name: String,
    /// Number of stickers in the pack.
    pub count: i32,
    /// Whether this pack is currently installed on the account.
    pub installed: bool,
    /// Whether this featured pack is still unread.
    pub unread: bool,
    /// Representative cover emoji fallback.
    pub cover_emoji: String,
    /// Optional embedded stripped thumbnail bytes of the cover sticker.
    pub cover_thumb: Option<SharedBytes>,
}

/// Draft payload for creating a new sticker pack (`stickers.createStickerSet`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateStickerPackDraft {
    /// Display title (`1..=64` trimmed characters).
    pub title: String,
    /// Pack short slug (`1..=64` ASCII letters, digits, or `_`, starting with a letter).
    pub short_name: String,
    /// Representative emoji for the first sticker.
    pub emoji: String,
    /// Source filename (e.g. `"sticker.webp"`).
    pub file_name: String,
    /// Raw sticker image bytes (`1..=512 KiB`).
    pub bytes: Vec<u8>,
}

/// One inline GIF search result returned by `@gif` (`messages.getInlineBotResults`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GifSearchResultItem {
    /// Bot inline result ID required by `messages.sendInlineBotResult`.
    pub id: String,
    /// Optional result title.
    pub title: String,
    /// Pixel width (or 0 if omitted).
    pub width: u32,
    /// Pixel height (or 0 if omitted).
    pub height: u32,
    /// Optional embedded stripped thumbnail bytes.
    pub thumb_bytes: Option<SharedBytes>,
    /// Underlying Telegram document metadata when the result carries a `Document`,
    /// enabling one-tap save/unsave via `messages.saveGif`.
    pub doc: Option<SavedGifItem>,
}

/// Validated draft fields for sticker pack creation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedStickerPackDraft {
    /// Trimmed pack title.
    pub title: String,
    /// Normalized pack short name.
    pub short_name: String,
    /// Trimmed representative emoji.
    pub emoji: String,
    /// Source filename.
    pub file_name: String,
    /// Raw sticker bytes.
    pub bytes: Vec<u8>,
}

/// Validates a sticker pack creation draft before uploading media or calling Telegram.
pub fn validate_sticker_pack_draft(
    draft: &CreateStickerPackDraft,
) -> Result<ValidatedStickerPackDraft, &'static str> {
    let title = draft.title.trim();
    if title.is_empty() {
        return Err("Enter a sticker pack title.");
    }
    if title.chars().count() > MAX_STICKER_PACK_TITLE_CHARS {
        return Err("Sticker pack title must be 64 characters or fewer.");
    }
    let short_name = draft.short_name.trim();
    if short_name.is_empty() {
        return Err("Enter a sticker pack short name.");
    }
    if short_name.len() > MAX_STICKER_PACK_SHORT_NAME_CHARS {
        return Err("Sticker pack short name must be 64 characters or fewer.");
    }
    let mut chars = short_name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !first_ok || !rest_ok || short_name.contains("__") {
        return Err(
            "Short name must start with a letter and use only letters, digits, or single underscores.",
        );
    }
    let emoji = draft.emoji.trim();
    if emoji.is_empty() {
        return Err("Enter an emoji for the sticker.");
    }
    if draft.bytes.is_empty() {
        return Err("Attach a sticker image before creating the pack.");
    }
    if draft.bytes.len() > MAX_STICKER_UPLOAD_BYTES {
        return Err("Sticker image must be 512 KiB or smaller.");
    }
    let file_name = if draft.file_name.trim().is_empty() {
        "sticker.webp".to_owned()
    } else {
        draft.file_name.trim().to_owned()
    };
    Ok(ValidatedStickerPackDraft {
        title: title.to_owned(),
        short_name: short_name.to_owned(),
        emoji: emoji.to_owned(),
        file_name,
        bytes: draft.bytes.clone(),
    })
}

/// Computes the new installed sticker-set ID order after moving `set_id` by one slot.
#[must_use]
pub fn move_sticker_set_order(
    installed_ids: &[i64],
    set_id: i64,
    direction: StickerSetMove,
) -> Option<Vec<i64>> {
    let pos = installed_ids.iter().position(|&id| id == set_id)?;
    let target = match direction {
        StickerSetMove::Up => pos.checked_sub(1)?,
        StickerSetMove::Down => {
            let next = pos + 1;
            (next < installed_ids.len()).then_some(next)?
        }
    };
    let mut reordered = installed_ids.to_vec();
    reordered.swap(pos, target);
    Some(reordered)
}

/// Public snapshot slice for extended sticker/GIF discovery, favorites, recents,
/// pack management, creation, and inline GIF search (`C07`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StickerGifCatalogState {
    /// Favorite stickers (`messages.getFavedStickers`).
    pub faved_stickers: Vec<StickerItem>,
    /// Recent stickers (`messages.getRecentStickers`).
    pub recent_stickers: Vec<StickerItem>,
    /// Featured sticker packs (`messages.getFeaturedStickers`).
    pub featured_sets: Vec<DiscoveredStickerSet>,
    /// Search results (`messages.searchStickerSets`).
    pub search_sets: Vec<DiscoveredStickerSet>,
    /// Most recent sticker-pack search query.
    pub sticker_search_query: String,
    /// Whether featured/search/fave/recent sticker discovery is loading.
    pub loading_discovery: bool,
    /// Whether a pack install/uninstall/reorder/create mutation is in flight.
    pub mutating_packs: bool,
    /// Most recent inline GIF search query (`@gif`).
    pub gif_search_query: String,
    /// Inline bot query ID needed for `messages.sendInlineBotResult`.
    pub gif_query_id: Option<i64>,
    /// Next pagination offset for `@gif` inline results.
    pub gif_next_offset: Option<String>,
    /// Discovered inline GIF results.
    pub gif_search_results: Vec<GifSearchResultItem>,
    /// Whether inline GIF search is loading.
    pub loading_gif_search: bool,
    /// Transient confirmation message for the most recent sticker/GIF action.
    pub status_message: Option<String>,
    /// Inline error message for the most recent sticker/GIF failure.
    pub error: Option<String>,
}
