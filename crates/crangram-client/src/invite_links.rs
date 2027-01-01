//! Group/channel invite link management and pending join request review (`G06`).

use crate::ChatId;

/// One exported Telegram invite link (active or revoked).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatInviteLinkView {
    /// Full `https://t.me/+...` invite URL.
    pub link: String,
    /// Optional human-readable link title.
    pub title: Option<String>,
    /// Telegram user ID of the admin who created this link.
    pub admin_id: i64,
    /// Creation timestamp (Unix seconds).
    pub date: i32,
    /// Optional expiration timestamp (Unix seconds).
    pub expire_date: Option<i32>,
    /// Optional maximum number of joins allowed via this link.
    pub usage_limit: Option<i32>,
    /// Number of users who have already joined via this link.
    pub usage: i32,
    /// Number of pending join requests waiting on this link.
    pub requested: i32,
    /// Whether the link has been revoked.
    pub revoked: bool,
    /// Whether this is the primary permanent invite link.
    pub permanent: bool,
    /// Whether joining through this link requires administrator approval.
    pub request_needed: bool,
}

/// One pending user join request returned by `messages.getChatInviteImporters`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingJoinRequestView {
    /// Requesting Telegram user ID.
    pub user_id: i64,
    /// Display name resolved from Telegram user metadata.
    pub name: String,
    /// Optional `@username` without leading `@`.
    pub username: Option<String>,
    /// Optional user bio included in the join request.
    pub about: Option<String>,
    /// Request timestamp (Unix seconds).
    pub date: i32,
    /// Whether the request came through a shared folder invite.
    pub via_chatlist: bool,
}

/// Parameters for creating a new invite link (`messages.exportChatInvite`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateInviteLinkSpec {
    /// Target group or channel.
    pub chat: ChatId,
    /// Optional display label for the link.
    pub title: Option<String>,
    /// Optional Unix expiration timestamp (`None` = no expiration).
    pub expire_date: Option<i32>,
    /// Optional maximum join count (`None` = unlimited; forbidden when `request_needed` is true).
    pub usage_limit: Option<i32>,
    /// Whether joins via this link require administrator approval.
    pub request_needed: bool,
}

/// Parameters for editing or revoking an existing invite link (`messages.editExportedChatInvite`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditInviteLinkSpec {
    /// Target group or channel.
    pub chat: ChatId,
    /// Exact invite URL to modify.
    pub link: String,
    /// Updated title (`None` leaves empty/unset).
    pub title: Option<String>,
    /// Updated expiration timestamp (`None` = no expiration).
    pub expire_date: Option<i32>,
    /// Updated maximum join count (`None` = unlimited).
    pub usage_limit: Option<i32>,
    /// Updated request-approval requirement.
    pub request_needed: bool,
    /// Whether to revoke the link.
    pub revoke: bool,
}

/// Approval decision for a pending join request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinRequestDecision {
    /// Approve the user and add them to the chat.
    Approve,
    /// Decline and dismiss the pending request.
    Decline,
}

/// Identifies the request list presented for a bulk decision. A fresh page
/// invalidates a confirmation even when it has the same number of requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JoinRequestReview {
    page: Option<i64>,
    /// Number of people listed on the loaded pages.
    pub loaded: usize,
    /// Number of requests across the scope reported by Telegram.
    pub total: usize,
}

/// Snapshot of invite links and pending join requests for one open group/channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatInvitesState {
    /// Group or channel whose invite links are currently open.
    pub chat: ChatId,
    /// Active (non-revoked) invite links.
    pub active_links: Vec<ChatInviteLinkView>,
    /// Revoked invite links.
    pub revoked_links: Vec<ChatInviteLinkView>,
    /// Exact invite for the current queue. Telegram forbids combining this with name search.
    pub request_link: Option<String>,
    /// Name or username filter for the group-wide queue.
    pub request_query: String,
    /// Originating request of the latest accepted page. A refresh retires it.
    pub request_page: Option<i64>,
    /// Pending join requests awaiting administrator review.
    pub pending_requests: Vec<PendingJoinRequestView>,
    /// Number of pending requests matching the current search.
    pub pending_requests_total: i32,
    /// Whether additional pages of active invite links exist on Telegram.
    pub has_more_active: bool,
    /// Whether additional pages of revoked invite links exist on Telegram.
    pub has_more_revoked: bool,
    /// Whether additional pages of pending join requests exist on Telegram.
    pub has_more_requests: bool,
    /// Whether invite links or join requests are currently loading.
    pub loading: bool,
    /// Whether an additional cursor page is currently loading.
    pub loading_more: bool,
    /// Whether a create/edit/revoke/delete/approval RPC is currently in flight.
    pub busy: bool,
    /// Latest human-readable status message.
    pub status_message: Option<String>,
    /// Latest validation, permission, or RPC error message.
    pub error: Option<String>,
}

impl ChatInvitesState {
    /// Snapshot for a decision on all pages of the displayed queue.
    #[must_use]
    pub fn request_review(&self) -> JoinRequestReview {
        let loaded = self.pending_requests.len();
        JoinRequestReview {
            page: self.request_page,
            loaded,
            total: usize::try_from(self.pending_requests_total)
                .unwrap_or_default()
                .max(loaded),
        }
    }

    /// A decision must belong to the current, loaded queue and an active invite.
    #[must_use]
    pub fn can_review_requests(&self) -> bool {
        !self.busy
            && !self.loading
            && !self.loading_more
            && self.request_page.is_some()
            && !self.pending_requests.is_empty()
            && self.request_link.as_ref().is_none_or(|link| {
                self.active_links
                    .iter()
                    .any(|invite| !invite.revoked && invite.link == *link)
            })
    }

    /// Creates an empty initial invite-management state scoped to `chat`.
    #[must_use]
    pub const fn for_chat(chat: ChatId) -> Self {
        Self {
            chat,
            active_links: Vec::new(),
            revoked_links: Vec::new(),
            request_link: None,
            request_query: String::new(),
            request_page: None,
            pending_requests: Vec::new(),
            pending_requests_total: 0,
            has_more_active: false,
            has_more_revoked: false,
            has_more_requests: false,
            loading: false,
            loading_more: false,
            busy: false,
            status_message: None,
            error: None,
        }
    }
}
