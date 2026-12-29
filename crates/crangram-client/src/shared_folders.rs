//! Shared folder (chatlist) invitation management, invite previewing,
//! post-join update syncing, and selective leave controls (`D02`).

use crate::ChatId;

/// Maximum UTF-8 character count accepted for a shared folder invite title.
pub const MAX_SHARED_FOLDER_INVITE_TITLE_CHARS: usize = 32;

/// Peer preview item shown inside a shared folder invite, update, or leave sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedFolderPeerSummary {
    /// Chat identifier.
    pub chat: ChatId,
    /// Display title.
    pub title: String,
    /// Optional public `@username`.
    pub username: Option<String>,
    /// Whether this peer is a broadcast channel or supergroup.
    pub is_channel: bool,
    /// Whether the user is already a member of this peer.
    pub already_joined: bool,
}

/// Exported invite link belonging to one of the user's shareable folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedFolderInvite {
    /// Invite slug extracted from `url`.
    pub slug: String,
    /// Optional human-readable label for this invite link.
    pub title: String,
    /// Shareable `https://t.me/addlist/...` URL.
    pub url: String,
    /// Peers included in this invite link.
    pub peer_ids: Vec<ChatId>,
}

/// Preview state returned by `chatlists.checkChatlistInvite` before joining or updating.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderInvitePreview {
    /// Invite slug queried from Telegram.
    pub slug: String,
    /// Display folder title (when joining a new folder, or local folder title if already joined).
    pub title: String,
    /// Optional emoticon icon.
    pub emoticon: Option<String>,
    /// Existing local filter ID when the account already joined this shared folder.
    pub existing_filter_id: Option<i32>,
    /// Chats in the folder that the account is already in.
    pub already_peers: Vec<SharedFolderPeerSummary>,
    /// New chats in the folder that the user can choose to join.
    pub missing_peers: Vec<SharedFolderPeerSummary>,
}

/// Pending peer additions advertised by a joined shared folder (`chatlists.getChatlistUpdates`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderUpdatePeers {
    /// Local filter ID of the joined shared folder.
    pub filter_id: i32,
    /// Newly added chats available to join.
    pub missing_peers: Vec<SharedFolderPeerSummary>,
}

/// Suggested chats to leave when leaving a joined shared folder (`chatlists.getLeaveChatlistSuggestions`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaveFolderSuggestions {
    /// Local filter ID of the shared folder being left.
    pub filter_id: i32,
    /// Chats suggested for leaving alongside the folder.
    pub suggested_peers: Vec<SharedFolderPeerSummary>,
}

/// Public snapshot slice for shared folder invitations, previews, updates, and leaving (`D02`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SharedFoldersState {
    /// Filter IDs currently backed by `DialogFilter::Chatlist` (joined or shared).
    pub chatlist_filter_ids: Vec<i32>,
    /// Filter ID whose share links are currently being inspected.
    pub active_filter_id: Option<i32>,
    /// Exported invite links for `active_filter_id`.
    pub exported_invites: Vec<ExportedFolderInvite>,
    /// Whether exported invite links are loading.
    pub loading_invites: bool,
    /// Active incoming folder invite preview, if open.
    pub invite_preview: Option<FolderInvitePreview>,
    /// Whether an incoming folder invite preview is loading.
    pub loading_preview: bool,
    /// Pending updates for a joined shared folder, if loaded.
    pub updates: Option<FolderUpdatePeers>,
    /// Whether folder updates are loading.
    pub loading_updates: bool,
    /// Suggested chats to leave for a shared folder, if loaded.
    pub leave_suggestions: Option<LeaveFolderSuggestions>,
    /// Whether leave suggestions are loading.
    pub loading_leave: bool,
    /// Whether a share/edit/delete/join/leave mutation is in flight.
    pub busy: bool,
    /// Transient confirmation banner for the most recent shared folder action.
    pub status_message: Option<String>,
    /// Inline error message for the most recent shared folder failure.
    pub error: Option<String>,
}

/// Extracts a Telegram chatlist/folder invite slug from a `t.me/addlist/...`, `tg://addlist?slug=...`,
/// or raw slug string.
#[must_use]
pub fn extract_chatlist_slug(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let candidate = if let Some(pos) = lower.find("addlist/") {
        &trimmed[pos + "addlist/".len()..]
    } else if let Some(pos) = lower.find("slug=") {
        &trimmed[pos + "slug=".len()..]
    } else if trimmed.contains("://") || trimmed.contains('/') {
        return None;
    } else {
        trimmed
    };
    let slug = candidate
        .split(['?', '&', '#', '/'])
        .next()
        .unwrap_or("")
        .trim();
    if slug.is_empty()
        || !slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    Some(slug.to_owned())
}

/// Extracts the trailing invite slug from an exported `https://t.me/addlist/<slug>` URL.
#[must_use]
pub fn slug_from_invite_url(url: &str) -> String {
    extract_chatlist_slug(url)
        .unwrap_or_else(|| url.rsplit('/').next().unwrap_or(url).trim().to_owned())
}

/// Validates and trims an optional shared folder invite title.
pub fn validate_invite_title(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_SHARED_FOLDER_INVITE_TITLE_CHARS {
        return Err("Invite label must be 32 characters or fewer.");
    }
    Ok(trimmed.to_owned())
}
