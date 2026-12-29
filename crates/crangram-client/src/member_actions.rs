//! Group/channel member and administrator search with pagination, inviting/removing members,
//! and invite privacy restriction handling (`G04`).

use crate::ChatId;

/// Filter bucket for searching group/channel members.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemberSearchFilter {
    /// Search all members (`ChannelParticipantsSearch`).
    #[default]
    AllMembers,
    /// List and filter administrators (`ChannelParticipantsAdmins`).
    Administrators,
}

/// Role displayed alongside a member entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupMemberRole {
    /// Group or channel owner/creator.
    Creator,
    /// Administrator.
    Admin,
    /// Regular member.
    Member,
}

/// One member or administrator entry in [`MemberActionsState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupMemberEntry {
    /// Telegram user ID.
    pub user_id: i64,
    /// Resolved display name.
    pub name: String,
    /// Optional `@username` without leading `@`.
    pub username: Option<String>,
    /// Role in the group or channel.
    pub role: GroupMemberRole,
    /// Optional custom title / rank.
    pub rank: String,
    /// Whether the signed-in user may remove this member (never true for the owner or self).
    pub removable: bool,
}

/// Structured invite privacy restriction reported by Telegram (`MissingInvitee` or `USER_PRIVACY_RESTRICTED`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvitePrivacyRestriction {
    /// Blocked user ID.
    pub user_id: i64,
    /// Resolved display name.
    pub name: String,
    /// Whether Telegram reports a Premium subscription would allow inviting this user.
    pub premium_would_allow_invite: bool,
    /// Whether Telegram reports the user restricts private messages to Premium/contacts.
    pub premium_required_for_pm: bool,
    /// Human-readable guidance (e.g. share an invite link instead).
    pub reason: String,
}

/// Complete state of the member directory, search, invite, and removal dialog (`G04`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberActionsState {
    /// Open group or channel, if any.
    pub chat: Option<ChatId>,
    /// Active filter (`AllMembers` vs `Administrators`).
    pub filter: MemberSearchFilter,
    /// Active search query string.
    pub query: String,
    /// Whether authoritative server results have loaded for `(chat, filter, query)`.
    pub loaded: bool,
    /// Whether an initial search/load is in progress.
    pub loading: bool,
    /// Whether an additional page is currently loading.
    pub loading_more: bool,
    /// Whether an invite or removal RPC is awaiting confirmation.
    pub busy: bool,
    /// Whether the signed-in user has permission to invite members into this chat.
    pub can_invite_members: bool,
    /// Whether the signed-in user has permission to remove members from this chat.
    pub can_remove_members: bool,
    /// Latest validation or RPC error message.
    pub error: Option<String>,
    /// Latest confirmed success message.
    pub status_message: Option<String>,
    /// Total server-reported member count for the active filter.
    pub total_count: i32,
    /// Loaded member or administrator rows.
    pub members: Vec<GroupMemberEntry>,
    /// Whether more pages exist on Telegram.
    pub has_more: bool,
    /// Users who could not be invited directly due to Telegram privacy restrictions.
    pub privacy_restrictions: Vec<InvitePrivacyRestriction>,
}
