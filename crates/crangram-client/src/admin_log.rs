//! Channel/supergroup admin event log, moderation event filters, and antispam settings (`G07`).

use crangram_tl::api::types;

use crate::ChatId;

/// Event category filters passed to `channels.getAdminLog` (`ChannelAdminLogEventsFilter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdminLogFilter {
    /// Include member join events (`join`).
    pub join: bool,
    /// Include member leave events (`leave`).
    pub leave: bool,
    /// Include member invite events (`invite`).
    pub invite: bool,
    /// Include member ban/restriction events (`ban`).
    pub ban: bool,
    /// Include member unban/unrestrict events (`unban`).
    pub unban: bool,
    /// Include member kick events (`kick`).
    pub kick: bool,
    /// Include member unkick events (`unkick`).
    pub unkick: bool,
    /// Include admin promotion events (`promote`).
    pub promote: bool,
    /// Include admin demotion events (`demote`).
    pub demote: bool,
    /// Include chat info/identity changes (`info`).
    pub info: bool,
    /// Include chat settings changes (`settings`).
    pub settings: bool,
    /// Include pinned message changes (`pinned`).
    pub pinned: bool,
    /// Include message edits (`edit`).
    pub edit: bool,
    /// Include message deletions (`delete`).
    pub delete: bool,
    /// Include group call moderation events (`group_call`).
    pub group_call: bool,
    /// Include invite link events (`invites`).
    pub invites: bool,
    /// Include message send events (`send`).
    pub send: bool,
    /// Include forum topic events (`forums`).
    pub forums: bool,
    /// Include subscription extension events (`sub_extend`).
    pub sub_extend: bool,
    /// Include member tag/rank edit events (`edit_rank`).
    pub edit_rank: bool,
}

impl Default for AdminLogFilter {
    fn default() -> Self {
        Self::all()
    }
}

impl AdminLogFilter {
    /// Returns a filter with all event categories enabled.
    #[must_use]
    pub const fn all() -> Self {
        Self {
            join: true,
            leave: true,
            invite: true,
            ban: true,
            unban: true,
            kick: true,
            unkick: true,
            promote: true,
            demote: true,
            info: true,
            settings: true,
            pinned: true,
            edit: true,
            delete: true,
            group_call: true,
            invites: true,
            send: true,
            forums: true,
            sub_extend: true,
            edit_rank: true,
        }
    }

    /// Returns whether every category flag is enabled.
    #[must_use]
    pub const fn is_all(self) -> bool {
        self.join
            && self.leave
            && self.invite
            && self.ban
            && self.unban
            && self.kick
            && self.unkick
            && self.promote
            && self.demote
            && self.info
            && self.settings
            && self.pinned
            && self.edit
            && self.delete
            && self.group_call
            && self.invites
            && self.send
            && self.forums
            && self.sub_extend
            && self.edit_rank
    }

    /// Converts to TL `ChannelAdminLogEventsFilter` when a subset of categories is selected.
    #[must_use]
    pub fn to_tl(self) -> Option<types::ChannelAdminLogEventsFilter> {
        if self.is_all() {
            return None;
        }
        Some(types::ChannelAdminLogEventsFilter {
            join: self.join,
            leave: self.leave,
            invite: self.invite,
            ban: self.ban,
            unban: self.unban,
            kick: self.kick,
            unkick: self.unkick,
            promote: self.promote,
            demote: self.demote,
            info: self.info,
            settings: self.settings,
            pinned: self.pinned,
            edit: self.edit,
            delete: self.delete,
            group_call: self.group_call,
            invites: self.invites,
            send: self.send,
            forums: self.forums,
            sub_extend: self.sub_extend,
            edit_rank: self.edit_rank,
        })
    }
}

/// High-level moderation category of a decoded [`AdminLogEntry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdminLogCategory {
    /// Member join, leave, or invite.
    Membership,
    /// Member ban, restriction, or kick.
    Restriction,
    /// Administrator promotion, demotion, or rank edit.
    Admin,
    /// Group/channel title, bio, username, photo, or settings update.
    Settings,
    /// Message edit, delete, pin, send, or poll stop.
    Message,
    /// Invite link changes.
    InviteLinks,
    /// Forum topic actions.
    Forums,
    /// Group call moderation events.
    Calls,
    /// Anti-spam toggle or automated moderation.
    AntiSpam,
}

/// One decoded event from `channels.getAdminLog`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdminLogEntry {
    /// Monotonic Telegram event ID (also used for `max_id` cursor pagination).
    pub id: i64,
    /// Unix timestamp in seconds.
    pub date: i32,
    /// Actor user ID who performed the action.
    pub actor_user_id: i64,
    /// Resolved actor display name.
    pub actor_name: String,
    /// High-level event category.
    pub category: AdminLogCategory,
    /// Concise human-readable action headline.
    pub summary: String,
    /// Optional detail body (e.g., old -> new value or deleted message preview).
    pub detail: Option<String>,
    /// Deleted message ID for any deletion, including a manual one.
    pub deleted_message_id: Option<i32>,
    /// Whether this deleted message was already reported as an antispam false positive in this session.
    pub false_positive_reported: bool,
}

/// One administrator selectable in the actor filter of the admin log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdminLogActor {
    /// Telegram user ID.
    pub user_id: i64,
    /// Display name.
    pub name: String,
    /// Optional `@username`.
    pub username: Option<String>,
}

/// Complete state of the admin event log and antispam settings dialog (`G07`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdminLogState {
    /// Open supergroup or broadcast channel, if any.
    pub chat: Option<ChatId>,
    /// Active text query passed to `channels.getAdminLog`.
    pub query: String,
    /// Active category filter bitset.
    pub filter: AdminLogFilter,
    /// Active administrator user ID filter (empty = all admins).
    pub selected_admin_ids: Vec<i64>,
    /// Available administrators discovered for actor filtering.
    pub actors: Vec<AdminLogActor>,
    /// Whether Telegram has returned authoritative metadata and first log page.
    pub loaded: bool,
    /// Whether initial load or filter search is in progress.
    pub loading: bool,
    /// Whether older events are currently being fetched via `max_id`.
    pub loading_more: bool,
    /// Whether an antispam toggle or false-positive report RPC is in flight.
    pub busy: bool,
    /// Latest error message, if any.
    pub error: Option<String>,
    /// Latest confirmed status message, if any.
    pub status_message: Option<String>,
    /// Whether Telegram Aggressive Anti-Spam is currently enabled for this supergroup.
    pub antispam_enabled: bool,
    /// Telegram's native anti-spam bot from the active account's app configuration.
    pub antispam_user_id: Option<i64>,
    /// Minimum member count required to enable anti-spam, when supplied by Telegram.
    pub antispam_group_size_min: Option<u32>,
    /// Latest known group size from full metadata or a membership update.
    pub member_count: Option<i32>,
    /// Whether the logged-in user has rights to toggle antispam or report false positives.
    pub can_manage_antispam: bool,
    /// Whether the chat is a broadcast channel (antispam toggle applies to supergroups).
    pub is_broadcast: bool,
    /// Loaded admin log events, newest first.
    pub events: Vec<AdminLogEntry>,
    /// Whether older pages may still exist on Telegram.
    pub has_more: bool,
}

impl AdminLogState {
    /// Identifies a deletion by Telegram's native bot. A missing bot ID proves nothing.
    pub fn antispam_deletion(&self, entry: &AdminLogEntry) -> Option<i32> {
        if self.is_broadcast || self.antispam_user_id? != entry.actor_user_id {
            return None;
        }
        entry.deleted_message_id.filter(|id| *id > 0)
    }

    /// Returns the required group size when Telegram's limit prevents enabling anti-spam.
    /// A group below the minimum can still disable an existing setting.
    pub fn unmet_antispam_minimum(&self) -> Option<u32> {
        let minimum = self.antispam_group_size_min?;
        let members = u32::try_from(self.member_count?).ok()?;
        (!self.antispam_enabled && members < minimum).then_some(minimum)
    }
}
