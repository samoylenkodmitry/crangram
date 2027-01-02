//! Group and channel administration, granular default permissions, member restrictions/bans,
//! slow mode, member tags, and custom titles (`G05`).

use crangram_tl::api::types;

use crate::ChatId;

/// Valid Telegram supergroup slow-mode intervals in seconds.
pub const SLOW_MODE_PRESETS: [i32; 7] = [0, 10, 30, 60, 300, 900, 3_600];

/// Maximum character length accepted by Telegram for admin custom titles and member tags.
pub const MAX_CUSTOM_TITLE_LEN: usize = 16;

/// Granular administrator capabilities corresponding to Telegram `ChatAdminRights`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors Telegram Layer 237 ChatAdminRights bitflags"
)]
pub struct AdminPermissions {
    /// Edit group/channel title, description, photo, and settings.
    pub change_info: bool,
    /// Post messages in broadcast channels.
    pub post_messages: bool,
    /// Edit messages of other members/admins in channels.
    pub edit_messages: bool,
    /// Delete messages of other members.
    pub delete_messages: bool,
    /// Ban or restrict members.
    pub ban_users: bool,
    /// Invite users via link or add members.
    pub invite_users: bool,
    /// Pin messages.
    pub pin_messages: bool,
    /// Promote or demote other administrators.
    pub add_admins: bool,
    /// Remain anonymous when posting in groups.
    pub anonymous: bool,
    /// Manage video chats and livestreams.
    pub manage_call: bool,
    /// Manage forum topics.
    pub manage_topics: bool,
    /// Edit member tags/ranks.
    pub manage_ranks: bool,
    /// Post channel stories.
    pub post_stories: bool,
    /// Edit channel stories.
    pub edit_stories: bool,
    /// Delete channel stories.
    pub delete_stories: bool,
    /// Manage channel direct messages.
    pub manage_direct_messages: bool,
    /// Manage linked peers/communities.
    pub manage_linked_peers: bool,
    /// Manage welcome messages.
    pub manage_welcome_messages: bool,
    /// Other miscellaneous admin privilege bit.
    pub other: bool,
}

impl AdminPermissions {
    /// Converts a TL `ChatAdminRights` into [`AdminPermissions`].
    #[must_use]
    pub const fn from_tl(r: &types::ChatAdminRights) -> Self {
        Self {
            change_info: r.change_info,
            post_messages: r.post_messages,
            edit_messages: r.edit_messages,
            delete_messages: r.delete_messages,
            ban_users: r.ban_users,
            invite_users: r.invite_users,
            pin_messages: r.pin_messages,
            add_admins: r.add_admins,
            anonymous: r.anonymous,
            manage_call: r.manage_call,
            manage_topics: r.manage_topics,
            manage_ranks: r.manage_ranks,
            post_stories: r.post_stories,
            edit_stories: r.edit_stories,
            delete_stories: r.delete_stories,
            manage_direct_messages: r.manage_direct_messages,
            manage_linked_peers: r.manage_linked_peers,
            manage_welcome_messages: r.manage_welcome_messages,
            other: r.other,
        }
    }

    /// Converts [`AdminPermissions`] into TL `ChatAdminRights`.
    #[must_use]
    pub const fn to_tl(self) -> types::ChatAdminRights {
        types::ChatAdminRights {
            change_info: self.change_info,
            post_messages: self.post_messages,
            edit_messages: self.edit_messages,
            delete_messages: self.delete_messages,
            ban_users: self.ban_users,
            invite_users: self.invite_users,
            pin_messages: self.pin_messages,
            add_admins: self.add_admins,
            anonymous: self.anonymous,
            manage_call: self.manage_call,
            other: self.other,
            manage_topics: self.manage_topics,
            post_stories: self.post_stories,
            edit_stories: self.edit_stories,
            delete_stories: self.delete_stories,
            manage_direct_messages: self.manage_direct_messages,
            manage_ranks: self.manage_ranks,
            manage_linked_peers: self.manage_linked_peers,
            manage_welcome_messages: self.manage_welcome_messages,
        }
    }

    /// Returns `true` when every administrator right is disabled (demotes the admin).
    #[must_use]
    pub const fn is_empty(self) -> bool {
        !self.change_info
            && !self.post_messages
            && !self.edit_messages
            && !self.delete_messages
            && !self.ban_users
            && !self.invite_users
            && !self.pin_messages
            && !self.add_admins
            && !self.anonymous
            && !self.manage_call
            && !self.manage_topics
            && !self.manage_ranks
            && !self.post_stories
            && !self.edit_stories
            && !self.delete_stories
            && !self.manage_direct_messages
            && !self.manage_linked_peers
            && !self.manage_welcome_messages
            && !self.other
    }
}

/// Granular member restriction flags corresponding to Telegram `ChatBannedRights`.
/// Each `true` field means that action is **disallowed** (banned/restricted).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors Telegram Layer 237 ChatBannedRights bitflags"
)]
pub struct MemberRestrictions {
    /// Completely removes and bans the member from viewing the chat.
    pub view_messages: bool,
    /// Disallows sending any messages.
    pub send_messages: bool,
    /// Disallows sending media attachments.
    pub send_media: bool,
    /// Disallows sending stickers.
    pub send_stickers: bool,
    /// Disallows sending GIFs.
    pub send_gifs: bool,
    /// Disallows sending games.
    pub send_games: bool,
    /// Disallows inline bot queries.
    pub send_inline: bool,
    /// Disallows rich webpage link previews.
    pub embed_links: bool,
    /// Disallows creating polls.
    pub send_polls: bool,
    /// Disallows editing group info.
    pub change_info: bool,
    /// Disallows inviting new users.
    pub invite_users: bool,
    /// Disallows pinning messages.
    pub pin_messages: bool,
    /// Disallows managing forum topics.
    pub manage_topics: bool,
    /// Disallows sending photos.
    pub send_photos: bool,
    /// Disallows sending videos.
    pub send_videos: bool,
    /// Disallows sending round video notes.
    pub send_roundvideos: bool,
    /// Disallows sending audio files.
    pub send_audios: bool,
    /// Disallows sending voice notes.
    pub send_voices: bool,
    /// Disallows sending document files.
    pub send_docs: bool,
    /// Disallows sending plain text messages.
    pub send_plain: bool,
    /// Disallows editing own rank/tag.
    pub edit_rank: bool,
    /// Disallows sending reactions.
    pub send_reactions: bool,
    /// Disallows managing linked peers.
    pub manage_linked_peers: bool,
    /// Unix timestamp when this restriction expires (`0` = permanent / forever).
    pub until_date: i32,
}

impl MemberRestrictions {
    /// Converts a TL `ChatBannedRights` into [`MemberRestrictions`].
    #[must_use]
    pub const fn from_tl(r: &types::ChatBannedRights) -> Self {
        Self {
            view_messages: r.view_messages,
            send_messages: r.send_messages,
            send_media: r.send_media,
            send_stickers: r.send_stickers,
            send_gifs: r.send_gifs,
            send_games: r.send_games,
            send_inline: r.send_inline,
            embed_links: r.embed_links,
            send_polls: r.send_polls,
            change_info: r.change_info,
            invite_users: r.invite_users,
            pin_messages: r.pin_messages,
            manage_topics: r.manage_topics,
            send_photos: r.send_photos,
            send_videos: r.send_videos,
            send_roundvideos: r.send_roundvideos,
            send_audios: r.send_audios,
            send_voices: r.send_voices,
            send_docs: r.send_docs,
            send_plain: r.send_plain,
            edit_rank: r.edit_rank,
            send_reactions: r.send_reactions,
            manage_linked_peers: r.manage_linked_peers,
            until_date: r.until_date,
        }
    }

    /// Converts [`MemberRestrictions`] into TL `ChatBannedRights`.
    #[must_use]
    pub const fn to_tl(self) -> types::ChatBannedRights {
        types::ChatBannedRights {
            view_messages: self.view_messages,
            send_messages: self.send_messages,
            send_media: self.send_media,
            send_stickers: self.send_stickers,
            send_gifs: self.send_gifs,
            send_games: self.send_games,
            send_inline: self.send_inline,
            embed_links: self.embed_links,
            send_polls: self.send_polls,
            change_info: self.change_info,
            invite_users: self.invite_users,
            pin_messages: self.pin_messages,
            manage_topics: self.manage_topics,
            send_photos: self.send_photos,
            send_videos: self.send_videos,
            send_roundvideos: self.send_roundvideos,
            send_audios: self.send_audios,
            send_voices: self.send_voices,
            send_docs: self.send_docs,
            send_plain: self.send_plain,
            edit_rank: self.edit_rank,
            send_reactions: self.send_reactions,
            manage_linked_peers: self.manage_linked_peers,
            until_date: self.until_date,
        }
    }

    /// Returns `true` when no restrictions are active (full member access / unbanned).
    #[must_use]
    pub const fn is_unrestricted(self) -> bool {
        !self.view_messages
            && !self.send_messages
            && !self.send_media
            && !self.send_stickers
            && !self.send_gifs
            && !self.send_games
            && !self.send_inline
            && !self.embed_links
            && !self.send_polls
            && !self.change_info
            && !self.invite_users
            && !self.pin_messages
            && !self.manage_topics
            && !self.send_photos
            && !self.send_videos
            && !self.send_roundvideos
            && !self.send_audios
            && !self.send_voices
            && !self.send_docs
            && !self.send_plain
            && !self.edit_rank
            && !self.send_reactions
            && !self.manage_linked_peers
    }
}

/// Paginated participant bucket inside the moderation dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModerationParticipantKind {
    /// Group/channel administrators and creator.
    Admins,
    /// Restricted members who remain in the chat with limited permissions.
    Restricted,
    /// Kicked/banned members barred from the chat.
    Banned,
}

/// One administrator row inside [`GroupModerationState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdminMemberEntry {
    /// Telegram user ID.
    pub user_id: i64,
    /// Display name.
    pub name: String,
    /// Optional `@username` without leading `@`.
    pub username: Option<String>,
    /// Whether this entry is the immutable group/channel creator.
    pub is_creator: bool,
    /// Whether the logged-in user can edit this administrator's rights.
    pub can_edit: bool,
    /// Custom title / member tag shown beside the administrator's name.
    pub rank: String,
    /// Granular administrator permissions.
    pub rights: AdminPermissions,
}

/// One restricted or banned member row inside [`GroupModerationState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestrictedMemberEntry {
    /// Telegram user ID.
    pub user_id: i64,
    /// Display name.
    pub name: String,
    /// Optional `@username` without leading `@`.
    pub username: Option<String>,
    /// Whether the participant was kicked/banned (`left == true` or `view_messages == true`).
    pub banned: bool,
    /// Member tag / rank if present.
    pub rank: String,
    /// Active restrictions and expiration timestamp.
    pub restrictions: MemberRestrictions,
}

/// Whether the former owner stays in or leaves the group after transferring ownership (`L798`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OwnershipTransferDeparture {
    /// Remain a member/administrator after ownership transfer.
    #[default]
    StayInGroup,
    /// Leave the group or channel immediately once transfer confirms.
    LeaveGroup,
}

/// Complete moderation state exposed to `GroupModerationDialog`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupModerationState {
    /// Group or channel currently open in moderation settings, if any.
    pub chat: Option<ChatId>,
    /// Whether `chat` is a broadcast channel (slow mode and member defaults do not apply).
    pub is_broadcast: bool,
    /// Whether authoritative server state has finished loading.
    pub loaded: bool,
    /// Whether initial moderation metadata is loading.
    pub loading: bool,
    /// Whether an additional participant page is loading.
    pub loading_more: bool,
    /// Whether a moderation mutation RPC is awaiting confirmation.
    pub busy: bool,
    /// Latest validation or RPC error message.
    pub error: Option<String>,
    /// Latest confirmed moderation status message.
    pub status_message: Option<String>,
    /// Active slow-mode delay in seconds (`0` = disabled).
    pub slow_mode_seconds: i32,
    /// Whether the logged-in user can edit default permissions, slow mode, restrictions, and bans.
    pub can_ban_users: bool,
    /// Whether the logged-in user can promote, edit, or demote administrators.
    pub can_add_admins: bool,
    /// Whether the logged-in user can edit member tags/ranks.
    pub can_manage_ranks: bool,
    /// Logged-in user's ID when known, used for self-assigned custom tags (`L797`).
    pub self_user_id: Option<i64>,
    /// Whether the logged-in user is the creator/owner of this group or channel (`L798`).
    pub is_creator: bool,
    /// Logged-in user's current custom tag/rank in this group, if known.
    pub self_rank: String,
    /// Default member permissions (`messages.editChatDefaultBannedRights`).
    pub default_restrictions: MemberRestrictions,
    /// Telegram's native anti-spam administrator when enabled. This extra row does not
    /// count toward the participant offset on the server.
    pub antispam_user_id: Option<i64>,
    /// Loaded administrators and creator.
    pub admins: Vec<AdminMemberEntry>,
    /// Whether more administrators exist on Telegram.
    pub has_more_admins: bool,
    /// Loaded restricted members.
    pub restricted: Vec<RestrictedMemberEntry>,
    /// Whether more restricted members exist on Telegram.
    pub has_more_restricted: bool,
    /// Loaded banned/kicked members.
    pub banned: Vec<RestrictedMemberEntry>,
    /// Whether more banned members exist on Telegram.
    pub has_more_banned: bool,
    /// Active automated group moderator policy (`L1131`).
    pub guard_policy: crate::GuardJoinPolicy,
    /// Assigned automated group moderator bot ID (`channelFull.guard_bot_id`, `L1131`).
    pub guard_bot_id: Option<i64>,
    /// Display name/username of the assigned automated group moderator bot, if any.
    pub guard_bot_name: Option<String>,
}

impl GroupModerationState {
    /// A member action cannot target the current user, owner or a protected administrator.
    #[must_use]
    pub fn can_target_member(&self, user_id: i64) -> bool {
        self.self_user_id != Some(user_id)
            && self.antispam_user_id != Some(user_id)
            && !self
                .admins
                .iter()
                .any(|a| a.user_id == user_id && (a.is_creator || !a.can_edit))
    }

    /// Whether the logged-in user can edit their own custom tag in this group (`L797`).
    #[must_use]
    pub const fn can_edit_self_rank(&self) -> bool {
        !self.is_broadcast
            && self.self_user_id.is_some()
            && (self.can_manage_ranks || !self.default_restrictions.edit_rank)
    }
}

/// Validates that a slow-mode interval matches one of Telegram's supported presets.
///
/// # Errors
/// Returns a human-readable error if `seconds` is not in [`SLOW_MODE_PRESETS`].
pub fn validate_slow_mode_seconds(seconds: i32) -> Result<i32, String> {
    if SLOW_MODE_PRESETS.contains(&seconds) {
        Ok(seconds)
    } else {
        Err("Slow mode must be Off, 10s, 30s, 1m, 5m, 15m, or 1h".into())
    }
}

/// Validates and trims a custom admin title or member tag (`0..=16` characters).
///
/// # Errors
/// Returns a human-readable error if the trimmed title exceeds [`MAX_CUSTOM_TITLE_LEN`] chars.
pub fn validate_custom_title(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_CUSTOM_TITLE_LEN {
        return Err(format!(
            "Custom title must be at most {MAX_CUSTOM_TITLE_LEN} characters"
        ));
    }
    Ok(trimmed.to_owned())
}
