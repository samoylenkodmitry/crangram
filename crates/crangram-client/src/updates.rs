//! Layer 237 TL update conversion, UTF-16 entity mapping, sync state, and base64url encoding.

mod gift_receipt;
pub(crate) mod receipts;
pub(crate) mod replies;
pub(crate) use gift_receipt::gift_name;
mod service_event;

use core::net::{IpAddr, SocketAddr};
use std::collections::HashMap;

use crangram_mtproto::{DcId, Environment, RpcErrorInfo};
use crangram_tl::api::{enums, types};
use crangram_voip::{
    audio::extract_waveform_bars,
    protocol::{CallEndReason, CallEndpoint, EndpointKind},
    tgcalls::WebRtcIceServer,
};

use crate::{
    media::{CloudDocKind, DownloadTarget},
    model::{
        AccountProfile, ChatId, ChatMessage, ContactSummary, DeliveryState, DialogSummary,
        FolderTab, MessageAttachment, MessageReaction, PollOptionView, SharedBytes, TextSpan,
        TextStyleKind,
    },
};

/// Monotonic Telegram updates state cursors persisted in `SessionRecord`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncState {
    /// Cloud message event counter.
    pub pts: i32,
    /// Encrypted / secret-chat update counter.
    pub qts: i32,
    /// Update sequence counter.
    pub seq: i32,
    /// Server Unix timestamp cursor.
    pub date: i32,
}

impl SyncState {
    /// Advances `pts` monotonically.
    pub fn apply_pts(&mut self, pts: i32) {
        if pts > self.pts {
            self.pts = pts;
        }
    }

    /// Advances `qts` monotonically.
    pub fn apply_qts(&mut self, qts: i32) {
        if qts > self.qts {
            self.qts = qts;
        }
    }

    /// Advances `seq` monotonically.
    pub fn apply_seq(&mut self, seq: i32) {
        if seq > self.seq {
            self.seq = seq;
        }
    }

    /// Advances `date` monotonically.
    pub fn apply_date(&mut self, date: i32) {
        if date > self.date {
            self.date = date;
        }
    }
}

/// Cached minimal Telegram user metadata indexed by user ID.
#[derive(Clone, Debug)]
pub struct UserRecord {
    /// Public price and Premium requirement before account-specific exceptions.
    pub(crate) contact_hint: (Option<i64>, bool),
    /// Result of a full profile lookup, scoped to the account's user cache.
    pub(crate) contact_policy: Option<crate::ContactPolicy>,
    /// Telegram user ID.
    pub id: i64,
    /// Access hash for RPC calls.
    pub access_hash: i64,
    /// First name.
    pub first_name: String,
    /// Last name.
    pub last_name: String,
    /// Username without `@`.
    pub username: Option<String>,
    /// All public/editable usernames attached to this user, in Telegram display order.
    pub usernames: Vec<crate::PublicUsername>,
    /// Phone number if visible.
    pub phone: Option<String>,
    /// Whether the user is currently online.
    pub online: bool,
    /// True when Telegram reports an exact offline timestamp.
    pub visible_offline: bool,
    /// Human-readable user presence subtitle (e.g. `"online"`, `"last seen recently"`).
    pub status_label: String,
    /// Whether Telegram verified this user/bot.
    pub verified: bool,
    /// Whether this record describes the logged-in user.
    pub is_self: bool,
    /// Whether this account has an active Telegram Premium entitlement.
    pub premium: bool,
    /// Whether the user is a bot.
    pub is_bot: bool,
    /// Whether this bot supports guest-chat mentions (`user.bot_guestchat`, `L1128`).
    pub bot_guestchat: bool,
    /// Whether this bot supports automated group moderation (`user.bot_guard`, `L1131`).
    pub bot_guard: bool,
    /// Whether this bot can create/manage delegated bots (`user.bot_can_manage_bots`, `L1130`).
    pub bot_can_manage_bots: bool,
    /// Whether the user is in the logged-in user's contacts list.
    pub is_contact: bool,
    /// Whether messages can be pinned in a direct chat with this user.
    pub can_pin: bool,
    /// Profile photo ID if set.
    pub photo_id: Option<i64>,
    /// Storage DC ID for the profile photo.
    pub photo_dc_id: Option<i16>,
    /// Stripped inline JPEG thumbnail bytes from Telegram.
    pub stripped_thumb: Option<Vec<u8>>,
    /// Message/name accent color (`User.color`).
    pub name_color: Option<crate::PeerColorSummary>,
    /// Profile header color (`User.profile_color`).
    pub profile_color: Option<crate::PeerColorSummary>,
    /// Custom emoji status (`User.emoji_status`).
    pub emoji_status: Option<crate::EmojiStatusSummary>,
    /// Linked community ID (`User.linked_community_id`), if any.
    pub linked_community_id: Option<i64>,
}

pub(crate) fn visible_offline(status: Option<&enums::UserStatus>) -> bool {
    matches!(status, Some(enums::UserStatus::Offline(o)) if o.was_online > 0)
}

impl UserRecord {
    /// Whether Telegram currently exposes the presence information required for scheduling.
    #[must_use]
    pub const fn can_send_when_online(&self) -> bool {
        self.visible_offline && !self.is_self && !self.is_bot
    }

    /// The line under the title of the private chat with this user.
    pub(crate) fn chat_subtitle(&self) -> String {
        if self.is_self {
            DialogSummary::SAVED.to_owned()
        } else if self.is_replies() {
            "Replies to your comments".into()
        } else {
            self.status_label.clone()
        }
    }

    /// Full display name falling back to username or `"Telegram User"`.
    #[must_use]
    pub fn display_name(&self) -> String {
        let mut name = self.first_name.trim().to_owned();
        let last = self.last_name.trim();
        if !last.is_empty() {
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(last);
        }
        if !name.is_empty() {
            return name;
        }
        if let Some(ref handle) = self.username {
            return handle.clone();
        }
        "Telegram User".to_owned()
    }
}

/// Cached minimal group or channel metadata indexed by chat/channel ID.
#[derive(Clone, Debug)]
pub struct ChatRecord {
    /// Telegram denied access to history. A non-member may still read a public channel.
    pub history_forbidden: bool,
    /// Whether this group or channel restricts forwarding.
    pub protected: bool,
    /// Whether this broadcast or supergroup has a discussion link.
    pub has_discussion: bool,
    /// Telegram advertises slow mode for this supergroup. Personal exemptions may apply.
    pub slow_mode_enabled: bool,
    /// Group or channel ID.
    pub id: i64,
    /// Access hash (zero for basic groups).
    pub access_hash: i64,
    /// Display title.
    pub title: String,
    /// Optional public username.
    pub username: Option<String>,
    /// Whether this record represents a channel or megagroup.
    pub is_channel: bool,
    /// Whether this channel is a broadcast channel (not a megagroup).
    pub is_broadcast: bool,
    /// Whether this channel is a megagroup.
    pub is_megagroup: bool,
    /// Whether this record represents a Telegram community (`Chat::Community`).
    pub is_community: bool,
    /// Whether the logged-in user has left this chat, channel, or community.
    pub left: bool,
    /// Whether this community is collapsed in the main dialog list.
    pub collapsed_in_dialogs: bool,
    /// Linked community ID (`Channel.linked_community_id`), if any.
    pub linked_community_id: Option<i64>,
    /// Whether this broadcast channel allows subscribers to send direct messages.
    pub broadcast_messages_allowed: bool,
    /// Whether this account can read and reply to all direct-message topics.
    pub manages_direct_messages: bool,
    /// Whether this channel record is a direct-messages monoforum inbox.
    pub is_monoforum: bool,
    /// Linked direct-messages monoforum ID (`Channel.linked_monoforum_id`), if any.
    pub linked_monoforum_id: Option<i64>,
    /// Positive price per message reported by Telegram for this channel or inbox.
    pub message_price_stars: Option<std::num::NonZeroU64>,
    /// Whether this megagroup has Telegram Forum Topics enabled.
    pub is_forum: bool,
    /// Telegram permits the creator and topic managers to post in closed topics.
    pub can_manage_topics: bool,
    /// Whether the logged-in user can post messages into this group or channel.
    pub can_post: bool,
    /// Whether the logged-in user has permission to pin or unpin messages here.
    pub can_pin: bool,
    /// Whether the logged-in user can delete history for everyone in this group or channel.
    pub can_delete_for_everyone: bool,
    /// Whether the logged-in user can change this group or channel's auto-delete TTL timer.
    pub can_set_ttl: bool,
    /// Whether the logged-in user has permission to change group/channel title & settings.
    pub can_change_info: bool,
    /// Whether broadcast channel posts show author signatures.
    pub signatures: bool,
    /// Whether broadcast channel post signatures link to author profiles.
    pub signature_profiles: bool,
    /// Whether the logged-in user has permission to manage Aggressive Anti-Spam (`G07`).
    pub can_manage_antispam: bool,
    /// Whether the logged-in user has permission to publish broadcast channel stories (`G13`).
    pub can_post_stories: bool,
    /// Full profile reports channel posting rights or an admin role in a supergroup.
    pub can_manage_giveaways: bool,
    /// Whether the logged-in user is the creator/owner of this group or channel.
    pub is_creator: bool,
    /// Whether the logged-in user can invite new members to this group or channel.
    pub can_invite_users: bool,
    /// Whether the logged-in user can remove/ban members from this group or channel.
    pub can_remove_members: bool,
    /// Whether Telegram marked this channel/group as verified.
    pub verified: bool,
    /// Default member restrictions advertised on the chat/channel record, if any.
    pub default_banned_rights: Option<crate::MemberRestrictions>,
    /// Whether the logged-in user can restrict/ban members and edit default permissions.
    pub can_ban_users: bool,
    /// Whether the logged-in user can promote/edit/demote administrators.
    pub can_add_admins: bool,
    /// Whether the logged-in user can edit member tags/ranks.
    pub can_manage_ranks: bool,
    /// Whether the logged-in user can manage group welcome messages.
    pub can_manage_welcome: bool,
    /// Member or subscriber count, if advertised by Telegram.
    pub participants_count: Option<i32>,
    /// Group/channel photo ID if set.
    pub photo_id: Option<i64>,
    /// Storage DC ID for the group/channel photo.
    pub photo_dc_id: Option<i16>,
    /// Stripped inline JPEG thumbnail bytes from Telegram.
    pub stripped_thumb: Option<Vec<u8>>,
    /// Channel name/reply accent color (`Channel.color`).
    pub name_color: Option<crate::PeerColorSummary>,
    /// Channel profile header color (`Channel.profile_color`).
    pub profile_color: Option<crate::PeerColorSummary>,
    /// Channel custom emoji status (`Channel.emoji_status`).
    pub emoji_status: Option<crate::EmojiStatusSummary>,
}

/// Parsed Telegram folder filter rule used to classify dialogs into custom tabs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogFilterRule {
    /// Standard user-defined dialog filter (`dialogFilter`).
    Filter {
        /// Folder filter ID.
        id: i32,
        /// Display tab title.
        title: String,
        /// Folder icon and server tag settings.
        appearance: crate::FolderAppearance,
        /// Include contacts.
        contacts: bool,
        /// Include non-contacts.
        non_contacts: bool,
        /// Include basic groups and megagroups.
        groups: bool,
        /// Include broadcast channels.
        broadcasts: bool,
        /// Include bots.
        bots: bool,
        /// Exclude muted dialogs.
        exclude_muted: bool,
        /// Exclude read dialogs.
        exclude_read: bool,
        /// Exclude archived dialogs (`folder_id == 1`).
        exclude_archived: bool,
        /// Explicitly pinned peer IDs.
        pinned_peers: Vec<ChatId>,
        /// Explicitly included peer IDs.
        include_peers: Vec<ChatId>,
        /// Explicitly excluded peer IDs.
        exclude_peers: Vec<ChatId>,
    },
    /// Shared chat folder (`dialogFilterChatlist`).
    Chatlist {
        /// Folder filter ID.
        id: i32,
        /// Display tab title.
        title: String,
        /// Folder icon and server tag settings.
        appearance: crate::FolderAppearance,
        /// Explicitly pinned peer IDs.
        pinned_peers: Vec<ChatId>,
        /// Explicitly included peer IDs.
        include_peers: Vec<ChatId>,
    },
}

impl DialogFilterRule {
    /// Returns the folder filter identifier.
    #[must_use]
    pub const fn id(&self) -> i32 {
        match self {
            Self::Filter { id, .. } | Self::Chatlist { id, .. } => *id,
        }
    }

    /// Returns the display title of the folder tab.
    #[must_use]
    pub fn title(&self) -> &str {
        match self {
            Self::Filter { title, .. } | Self::Chatlist { title, .. } => title,
        }
    }

    pub(crate) fn appearance(&self) -> &crate::FolderAppearance {
        match self {
            Self::Filter { appearance, .. } | Self::Chatlist { appearance, .. } => appearance,
        }
    }

    pub(crate) fn tab_title(&self) -> String {
        crate::folders::tab_title(self.title(), self.appearance().icon.as_deref())
    }

    /// Explicit peer IDs (`pinned_peers` + `include_peers`) declared by this folder filter.
    #[must_use]
    pub fn explicit_peers(&self) -> Vec<ChatId> {
        match self {
            Self::Filter {
                pinned_peers,
                include_peers,
                ..
            }
            | Self::Chatlist {
                pinned_peers,
                include_peers,
                ..
            } => {
                let mut peers = Vec::with_capacity(pinned_peers.len() + include_peers.len());
                for &id in pinned_peers.iter().chain(include_peers.iter()) {
                    if !peers.contains(&id) {
                        peers.push(id);
                    }
                }
                peers
            }
        }
    }

    /// Reports whether `dialog` belongs inside this folder filter.
    #[must_use]
    pub fn matches(
        &self,
        dialog: &DialogSummary,
        users: &HashMap<i64, UserRecord>,
        chats: &HashMap<i64, ChatRecord>,
        secret_peer_user: Option<i64>,
    ) -> bool {
        match self {
            Self::Chatlist {
                pinned_peers,
                include_peers,
                ..
            } => pinned_peers.contains(&dialog.id) || include_peers.contains(&dialog.id),
            Self::Filter {
                contacts,
                non_contacts,
                groups,
                broadcasts,
                bots,
                exclude_muted,
                exclude_read,
                exclude_archived,
                pinned_peers,
                include_peers,
                exclude_peers,
                ..
            } => {
                if exclude_peers.contains(&dialog.id) {
                    return false;
                }
                if pinned_peers.contains(&dialog.id) || include_peers.contains(&dialog.id) {
                    return true;
                }
                if *exclude_muted && dialog.muted {
                    return false;
                }
                if *exclude_read && !dialog.is_unread() {
                    return false;
                }
                if *exclude_archived && dialog.folder_id == 1 {
                    return false;
                }
                match dialog.id {
                    ChatId::User(uid) => users.get(&uid).is_some_and(|u| {
                        if u.is_bot {
                            *bots
                        } else if u.is_contact {
                            *contacts
                        } else {
                            *non_contacts
                        }
                    }),
                    ChatId::Secret(_) => secret_peer_user.is_some_and(|uid| {
                        users.get(&uid).is_some_and(|u| {
                            if u.is_bot {
                                *bots
                            } else if u.is_contact {
                                *contacts
                            } else {
                                *non_contacts
                            }
                        })
                    }),
                    ChatId::Group(_) => *groups,
                    ChatId::Channel(cid) => chats
                        .get(&cid)
                        .is_some_and(|c| if c.is_broadcast { *broadcasts } else { *groups }),
                }
            }
        }
    }
}

/// Output of parsing one TL `Message` into UI state and download descriptors.
pub struct ExtractedMessage {
    /// Owning chat identifier.
    pub chat: ChatId,
    /// UI message model.
    pub message: ChatMessage,
    /// Whether this message itself is individually protected (`m.noforwards` or service message),
    /// independent of the chat-level `noforwards` setting.
    pub own_protected: bool,
    /// Small/inline media that downloads automatically (photos, voice notes).
    pub auto_download: Option<DownloadTarget>,
    /// Larger generic documents deferred until `ClientCommand::DownloadDocument`.
    pub deferred_download: Option<DownloadTarget>,
    /// Restricted RAM-only download target for unopened view-once / timed media (`M21`).
    pub ephemeral_download: Option<DownloadTarget>,
}

/// Converts a TL `InputPeer` into [`ChatId`], returning `None` for empty/self placeholders.
#[must_use]
pub fn input_peer_to_chat_id(peer: &enums::InputPeer, self_user_id: Option<i64>) -> Option<ChatId> {
    match peer {
        enums::InputPeer::User(u) => Some(ChatId::User(u.user_id)),
        enums::InputPeer::Chat(c) => Some(ChatId::Group(c.chat_id)),
        enums::InputPeer::Channel(c) => Some(ChatId::Channel(c.channel_id)),
        enums::InputPeer::Self_(_) => self_user_id.map(ChatId::User),
        enums::InputPeer::UserFromMessage(u) => Some(ChatId::User(u.user_id)),
        enums::InputPeer::ChannelFromMessage(c) => Some(ChatId::Channel(c.channel_id)),
        enums::InputPeer::Empty(_) => None,
    }
}

/// Label for a channel that Telegram cannot resolve.
pub(crate) const CHANNEL_UNAVAILABLE: &str = "Channel unavailable";

/// Formats an [`RpcErrorInfo`] into a user-friendly string (handling `FLOOD_WAIT_X`).
#[must_use]
pub fn format_rpc_error(error: &RpcErrorInfo) -> String {
    if let Some(seconds) = error.slow_mode_wait_secs() {
        return format!("Telegram declined the message. Slow mode required a {seconds}s wait.");
    }
    if let Some(wait_secs) = error.flood_wait_secs() {
        return format!("Too many attempts — wait {wait_secs}s");
    }
    match error.message.as_str() {
        "CHANNEL_INVALID" | "CHANNEL_PRIVATE" => CHANNEL_UNAVAILABLE.to_owned(),
        "SLOWMODE_MULTI_MSGS_DISABLED" => {
            "Slow mode allows one forwarded message at a time.".into()
        }
        "SCHEDULE_TOO_MUCH" => "The scheduled message queue is full.".into(),
        "SCHEDULE_DATE_TOO_LATE" => "Choose an earlier delivery time.".into(),
        "SCHEDULE_STATUS_PRIVATE" => "Online delivery is unavailable for this contact.".into(),
        "PHONE_NUMBER_INVALID" => "Invalid phone number".to_owned(),
        "FIRSTNAME_INVALID" => "Enter a valid first name.".to_owned(),
        "LASTNAME_INVALID" => "Enter a valid last name.".to_owned(),
        "EMAIL_INVALID" => "Check your email address".to_owned(),
        "EMAIL_NOT_ALLOWED" => "Please use a different email address".to_owned(),
        "EMAIL_VERIFY_EXPIRED" | "CODE_EXPIRED" => {
            "The email code has expired. Request another code.".to_owned()
        }
        "EMAIL_VERIFY_INVALID" | "CODE_INVALID" | "PHONE_CODE_INVALID" => {
            "Invalid verification code".to_owned()
        }
        "PHONE_CODE_EXPIRED" => "Verification code expired — request a new one".to_owned(),
        "PASSWORD_HASH_INVALID" => "Incorrect 2FA password".to_owned(),
        "AUTH_TOKEN_EXPIRED" => "QR code expired — refreshing…".to_owned(),
        _ => error.to_string(),
    }
}

/// Converts a TL `Peer` enum into [`ChatId`].
#[must_use]
pub const fn peer_to_chat_id(peer: &enums::Peer) -> ChatId {
    match peer {
        enums::Peer::User(u) => ChatId::User(u.user_id),
        enums::Peer::Chat(c) => ChatId::Group(c.chat_id),
        enums::Peer::Channel(c) => ChatId::Channel(c.channel_id),
    }
}

/// Resolves a TL `Peer` into a display name using cached users and chats.
#[must_use]
pub fn peer_display_name(
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
    peer: &enums::Peer,
) -> String {
    match peer {
        enums::Peer::User(u) => users
            .get(&u.user_id)
            .map_or_else(|| format!("User {}", u.user_id), UserRecord::display_name),
        enums::Peer::Chat(c) => chats
            .get(&c.chat_id)
            .map_or_else(|| format!("Group {}", c.chat_id), |r| r.title.clone()),
        enums::Peer::Channel(c) => chats
            .get(&c.channel_id)
            .map_or_else(|| format!("Channel {}", c.channel_id), |r| r.title.clone()),
    }
}

/// Resolves the logged-in user's display name, defaulting to `"You"`.
#[must_use]
pub fn self_display_name(users: &HashMap<i64, UserRecord>) -> String {
    users
        .values()
        .find(|u| u.is_self)
        .map_or_else(|| "You".to_owned(), UserRecord::display_name)
}

/// Whether a user account is a human or a Telegram bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountKind {
    /// Regular Telegram user account.
    Human,
    /// Telegram bot account.
    Bot,
}

/// Formats a Telegram `UserStatus` into a human-readable presence subtitle.
#[must_use]
pub fn format_user_status(
    status: Option<&enums::UserStatus>,
    kind: AccountKind,
    now_secs: i32,
) -> String {
    if kind == AccountKind::Bot {
        return "bot".to_owned();
    }
    match status {
        Some(enums::UserStatus::Online(_)) => "online".to_owned(),
        Some(enums::UserStatus::Offline(o)) => {
            if o.was_online > 0 {
                format!("last seen {}", format_time_label(o.was_online, now_secs))
            } else {
                "offline".to_owned()
            }
        }
        Some(enums::UserStatus::Recently(_)) => "last seen recently".to_owned(),
        Some(enums::UserStatus::LastWeek(_)) => "last seen within a week".to_owned(),
        Some(enums::UserStatus::LastMonth(_)) => "last seen within a month".to_owned(),
        Some(enums::UserStatus::Empty(_)) | None => "last seen a long time ago".to_owned(),
    }
}

/// Formats a member/subscriber/view count compactly (e.g. `12.4K`, `1.2M`).
#[must_use]
pub fn format_compact_count(count: i32) -> String {
    let n = count.max(0);
    if n >= 1_000_000 {
        format!("{:.1}M", f64::from(n) / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{}K", n / 1_000)
    } else if n >= 1_000 {
        format!("{:.1}K", f64::from(n) / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Formats a channel/group subtitle using member/subscriber count when available.
#[must_use]
pub fn format_chat_subtitle(rec: &ChatRecord) -> String {
    if rec.is_broadcast {
        rec.participants_count.filter(|&c| c > 0).map_or_else(
            || "channel".to_owned(),
            |c| format!("{} subscribers", format_compact_count(c)),
        )
    } else {
        rec.participants_count.filter(|&c| c > 0).map_or_else(
            || "group".to_owned(),
            |c| format!("{} members", format_compact_count(c)),
        )
    }
}

/// Extracts a [`UserRecord`] from a TL `User`.
#[must_use]
pub fn extract_user_record(user: &enums::User, now_secs: i32) -> Option<UserRecord> {
    let enums::User::User(u) = user else {
        return None;
    };
    let online = matches!(u.status, Some(enums::UserStatus::Online(_)));
    let kind = if u.bot {
        AccountKind::Bot
    } else {
        AccountKind::Human
    };
    let status_label = format_user_status(u.status.as_ref(), kind, now_secs);
    let (photo_id, photo_dc_id, stripped_thumb) = match u.photo.as_ref() {
        Some(enums::UserProfilePhoto::UserProfilePhoto(p)) => (
            Some(p.photo_id),
            Some(p.dc_id as i16),
            p.stripped_thumb.clone(),
        ),
        _ => (None, None, None),
    };
    let usernames = u.usernames.as_deref().map_or_else(
        || {
            u.username
                .as_ref()
                .filter(|name| !name.is_empty())
                .map_or_default(|name| {
                    vec![crate::PublicUsername {
                        username: name.clone(),
                        editable: true,
                        active: true,
                    }]
                })
        },
        |list| {
            list.iter()
                .map(|entry| crate::PublicUsername {
                    username: entry.username.clone(),
                    editable: entry.editable,
                    active: entry.active,
                })
                .collect::<Vec<_>>()
        },
    );
    let primary_username = u.username.clone().or_else(|| {
        usernames
            .iter()
            .find(|entry| entry.active)
            .map(|entry| entry.username.clone())
    });
    Some(UserRecord {
        contact_hint: (u.send_paid_messages_stars, u.contact_require_premium),
        contact_policy: None,
        id: u.id,
        access_hash: u.access_hash.unwrap_or(0),
        first_name: u.first_name.clone().unwrap_or_default(),
        last_name: u.last_name.clone().unwrap_or_default(),
        username: primary_username,
        usernames,
        phone: u.phone.clone(),
        online,
        status_label,
        verified: u.verified,
        visible_offline: visible_offline(u.status.as_ref()),
        is_self: u.self_,
        premium: u.premium,
        is_bot: u.bot,
        bot_guestchat: u.bot_guestchat,
        bot_guard: u.bot_guard,
        bot_can_manage_bots: u.bot_can_manage_bots,
        is_contact: u.contact || u.mutual_contact,
        can_pin: true,
        photo_id,
        photo_dc_id,
        stripped_thumb,
        name_color: crate::extended_profile::extract_peer_color(u.color.as_ref()),
        profile_color: crate::extended_profile::extract_peer_color(u.profile_color.as_ref()),
        emoji_status: crate::extended_profile::extract_emoji_status(u.emoji_status.as_ref()),
        linked_community_id: u.linked_community_id,
    })
}

/// Extracts a [`ChatRecord`] from a TL `Chat` or `Channel`.
#[must_use]
pub fn extract_chat_record(chat: &enums::Chat) -> Option<ChatRecord> {
    match chat {
        enums::Chat::Chat(c) => {
            let (photo_id, photo_dc_id, stripped_thumb) = extract_chat_photo(&c.photo);
            let can_pin = !c.left
                && !c.deactivated
                && (c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| r.pin_messages)
                    || !c
                        .default_banned_rights
                        .as_ref()
                        .is_some_and(|r| r.pin_messages));
            let can_delete_for_everyone = !c.left
                && !c.deactivated
                && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.delete_messages));
            let can_set_ttl = !c.left
                && !c.deactivated
                && (c.creator
                    || c.admin_rights
                        .as_ref()
                        .is_some_and(|r| r.delete_messages || r.change_info));
            let can_change_info = !c.left
                && !c.deactivated
                && (c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| r.change_info)
                    || !c
                        .default_banned_rights
                        .as_ref()
                        .is_some_and(|r| r.change_info));
            let can_invite_users = !c.left
                && !c.deactivated
                && (c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| r.invite_users)
                    || !c
                        .default_banned_rights
                        .as_ref()
                        .is_some_and(|r| r.invite_users));
            let can_remove_members = !c.left
                && !c.deactivated
                && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.ban_users));
            Some(ChatRecord {
                history_forbidden: c.left || c.deactivated,
                protected: c.noforwards,
                has_discussion: false,
                slow_mode_enabled: false,
                id: c.id,
                access_hash: 0,
                title: c.title.clone(),
                username: None,
                is_channel: false,
                is_broadcast: false,
                is_megagroup: false,
                is_community: false,
                left: c.left,
                collapsed_in_dialogs: false,
                linked_community_id: None,
                broadcast_messages_allowed: false,
                manages_direct_messages: false,
                is_monoforum: false,
                linked_monoforum_id: None,
                message_price_stars: None,
                is_forum: false,
                can_manage_topics: false,
                can_post: !c.left && !c.deactivated,
                can_pin,
                can_delete_for_everyone,
                can_set_ttl,
                can_change_info,
                signatures: false,
                signature_profiles: false,
                can_manage_antispam: false,
                can_post_stories: false,
                can_manage_giveaways: false,
                is_creator: !c.left && !c.deactivated && c.creator,
                can_invite_users,
                can_remove_members,
                verified: false,
                default_banned_rights: c
                    .default_banned_rights
                    .as_ref()
                    .map(crate::MemberRestrictions::from_tl),
                can_ban_users: !c.left
                    && !c.deactivated
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.ban_users)),
                can_add_admins: !c.left
                    && !c.deactivated
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.add_admins)),
                can_manage_ranks: !c.left
                    && !c.deactivated
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.manage_ranks)),
                can_manage_welcome: !c.left
                    && !c.deactivated
                    && (c.creator
                        || c.admin_rights
                            .as_ref()
                            .is_some_and(|r| r.manage_welcome_messages)),
                participants_count: Some(c.participants_count),
                photo_id,
                photo_dc_id,
                stripped_thumb,
                name_color: None,
                profile_color: None,
                emoji_status: None,
            })
        }
        enums::Chat::Channel(c) => {
            let (photo_id, photo_dc_id, stripped_thumb) = extract_chat_photo(&c.photo);
            let can_post = if c.broadcast {
                c.creator || c.admin_rights.as_ref().is_some_and(|r| r.post_messages)
            } else {
                !c.left
            };
            let can_pin = if c.min {
                false
            } else if c.broadcast {
                c.creator
                    || c.admin_rights
                        .as_ref()
                        .is_some_and(|r| r.edit_messages || r.pin_messages)
            } else {
                !c.left
                    && (c.creator
                        || c.admin_rights.as_ref().is_some_and(|r| r.pin_messages)
                        || (!c.banned_rights.as_ref().is_some_and(|r| r.pin_messages)
                            && !c
                                .default_banned_rights
                                .as_ref()
                                .is_some_and(|r| r.pin_messages)))
            };
            let can_delete_for_everyone = !c.min
                && !c.left
                && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.delete_messages));
            let can_set_ttl = !c.min
                && !c.left
                && (c.creator
                    || c.admin_rights
                        .as_ref()
                        .is_some_and(|r| r.delete_messages || r.change_info));
            let can_change_info = if c.min {
                false
            } else {
                !c.left && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.change_info))
            };
            let can_manage_antispam = if c.min {
                false
            } else {
                !c.left
                    && (c.creator
                        || c.admin_rights
                            .as_ref()
                            .is_some_and(|r| r.ban_users || r.change_info))
            };
            let can_post_stories = !c.min
                && !c.left
                && c.broadcast
                && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.post_stories));
            let can_invite_users = if c.min || c.left {
                false
            } else if c.broadcast {
                c.creator || c.admin_rights.as_ref().is_some_and(|r| r.invite_users)
            } else {
                c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| r.invite_users)
                    || (!c.banned_rights.as_ref().is_some_and(|r| r.invite_users)
                        && !c
                            .default_banned_rights
                            .as_ref()
                            .is_some_and(|r| r.invite_users))
            };
            let can_remove_members = !c.min
                && !c.left
                && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.ban_users));
            let history_forbidden = c.banned_rights.as_ref().is_some_and(|r| r.view_messages);
            Some(ChatRecord {
                history_forbidden,
                protected: c.noforwards || history_forbidden,
                has_discussion: c.has_link,
                slow_mode_enabled: c.slowmode_enabled,
                id: c.id,
                // Min hashes authorize photo lookups only, never history or posting.
                access_hash: c.access_hash.filter(|_| !c.min).unwrap_or(0),
                title: c.title.clone(),
                // A channel can expose an active collectible address without a primary one.
                username: c
                    .username
                    .as_ref()
                    .filter(|name| !name.trim().is_empty())
                    .or_else(|| {
                        c.usernames
                            .as_deref()?
                            .iter()
                            .find(|entry| {
                                entry.active && !entry.expired && !entry.username.trim().is_empty()
                            })
                            .map(|entry| &entry.username)
                    })
                    .cloned(),
                is_channel: true,
                is_broadcast: c.broadcast,
                is_megagroup: c.megagroup,
                is_community: false,
                left: c.left,
                collapsed_in_dialogs: false,
                linked_community_id: c.linked_community_id,
                broadcast_messages_allowed: c.broadcast_messages_allowed,
                manages_direct_messages: !c.min
                    && !c.left
                    && (c.creator
                        || c.admin_rights
                            .as_ref()
                            .is_some_and(|rights| rights.manage_direct_messages)),
                is_monoforum: c.monoforum,
                linked_monoforum_id: c.linked_monoforum_id,
                message_price_stars: c
                    .send_paid_messages_stars
                    .and_then(|amount| u64::try_from(amount).ok())
                    .and_then(std::num::NonZeroU64::new),
                is_forum: c.forum,
                can_manage_topics: !c.min
                    && !c.left
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.manage_topics)),
                can_post,
                can_pin,
                can_delete_for_everyone,
                can_set_ttl,
                can_change_info,
                signatures: c.signatures,
                signature_profiles: c.signature_profiles,
                can_manage_antispam,
                can_post_stories,
                can_manage_giveaways: !c.min
                    && !c.left
                    && !c.monoforum
                    && ((c.broadcast && can_post)
                        || (c.megagroup && (c.creator || c.admin_rights.is_some()))),
                is_creator: !c.min && !c.left && c.creator,
                can_invite_users,
                can_remove_members,
                verified: c.verified,
                default_banned_rights: c
                    .default_banned_rights
                    .as_ref()
                    .map(crate::MemberRestrictions::from_tl),
                can_ban_users: !c.min
                    && !c.left
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.ban_users)),
                can_add_admins: !c.min
                    && !c.left
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.add_admins)),
                can_manage_ranks: !c.min
                    && !c.left
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.manage_ranks)),
                can_manage_welcome: !c.min
                    && !c.left
                    && (c.creator
                        || c.admin_rights
                            .as_ref()
                            .is_some_and(|r| r.manage_welcome_messages)),
                participants_count: c.participants_count,
                photo_id,
                photo_dc_id,
                stripped_thumb,
                name_color: crate::extended_profile::extract_peer_color(c.color.as_ref()),
                profile_color: crate::extended_profile::extract_peer_color(
                    c.profile_color.as_ref(),
                ),
                emoji_status: crate::extended_profile::extract_emoji_status(
                    c.emoji_status.as_ref(),
                ),
            })
        }
        enums::Chat::Forbidden(c) => Some(ChatRecord {
            history_forbidden: true,
            protected: true,
            has_discussion: false,
            slow_mode_enabled: false,
            id: c.id,
            access_hash: 0,
            title: c.title.clone(),
            username: None,
            is_channel: false,
            is_broadcast: false,
            is_megagroup: false,
            is_community: false,
            left: true,
            collapsed_in_dialogs: false,
            linked_community_id: None,
            broadcast_messages_allowed: false,
            manages_direct_messages: false,
            is_monoforum: false,
            linked_monoforum_id: None,
            message_price_stars: None,
            is_forum: false,
            can_manage_topics: false,
            can_post: false,
            can_pin: false,
            can_delete_for_everyone: false,
            can_set_ttl: false,
            can_change_info: false,
            signatures: false,
            signature_profiles: false,
            can_manage_antispam: false,
            can_post_stories: false,
            can_manage_giveaways: false,
            is_creator: false,
            can_invite_users: false,
            can_remove_members: false,
            verified: false,
            default_banned_rights: None,
            can_ban_users: false,
            can_add_admins: false,
            can_manage_ranks: false,
            can_manage_welcome: false,
            participants_count: None,
            photo_id: None,
            photo_dc_id: None,
            stripped_thumb: None,
            name_color: None,
            profile_color: None,
            emoji_status: None,
        }),
        enums::Chat::ChannelForbidden(c) => Some(ChatRecord {
            history_forbidden: true,
            protected: true,
            has_discussion: false,
            slow_mode_enabled: false,
            id: c.id,
            access_hash: c.access_hash,
            title: c.title.clone(),
            username: None,
            is_channel: true,
            is_broadcast: c.broadcast,
            is_megagroup: c.megagroup,
            is_community: false,
            left: true,
            collapsed_in_dialogs: false,
            linked_community_id: None,
            broadcast_messages_allowed: false,
            manages_direct_messages: false,
            is_monoforum: c.monoforum,
            linked_monoforum_id: None,
            message_price_stars: None,
            is_forum: false,
            can_manage_topics: false,
            can_post: false,
            can_pin: false,
            can_delete_for_everyone: false,
            can_set_ttl: false,
            can_change_info: false,
            signatures: false,
            signature_profiles: false,
            can_manage_antispam: false,
            can_post_stories: false,
            can_manage_giveaways: false,
            is_creator: false,
            can_invite_users: false,
            can_remove_members: false,
            verified: false,
            default_banned_rights: None,
            can_ban_users: false,
            can_add_admins: false,
            can_manage_ranks: false,
            can_manage_welcome: false,
            participants_count: None,
            photo_id: None,
            photo_dc_id: None,
            stripped_thumb: None,
            name_color: None,
            profile_color: None,
            emoji_status: None,
        }),
        enums::Chat::Community(c) => {
            let (photo_id, photo_dc_id, stripped_thumb) = extract_chat_photo(&c.photo);
            Some(ChatRecord {
                history_forbidden: c.left,
                protected: false,
                has_discussion: false,
                slow_mode_enabled: false,
                id: c.id,
                access_hash: c.access_hash.filter(|_| !c.min).unwrap_or(0),
                title: c.title.clone(),
                username: None,
                is_channel: false,
                is_broadcast: false,
                is_megagroup: false,
                is_community: true,
                left: c.left,
                collapsed_in_dialogs: c.collapsed_in_dialogs,
                linked_community_id: None,
                broadcast_messages_allowed: false,
                manages_direct_messages: false,
                is_monoforum: false,
                linked_monoforum_id: None,
                message_price_stars: None,
                is_forum: false,
                can_manage_topics: false,
                can_post: false,
                can_pin: false,
                can_delete_for_everyone: false,
                can_set_ttl: false,
                can_change_info: !c.min
                    && !c.left
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.change_info)),
                signatures: false,
                signature_profiles: false,
                can_manage_antispam: false,
                can_post_stories: false,
                can_manage_giveaways: false,
                is_creator: !c.min && !c.left && c.creator,
                can_invite_users: false,
                can_remove_members: false,
                verified: false,
                default_banned_rights: c
                    .default_banned_rights
                    .as_ref()
                    .map(crate::MemberRestrictions::from_tl),
                can_ban_users: !c.min
                    && !c.left
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.ban_users)),
                can_add_admins: !c.min
                    && !c.left
                    && (c.creator || c.admin_rights.as_ref().is_some_and(|r| r.add_admins)),
                can_manage_ranks: false,
                can_manage_welcome: false,
                participants_count: None,
                photo_id,
                photo_dc_id,
                stripped_thumb,
                name_color: None,
                profile_color: None,
                emoji_status: None,
            })
        }
        enums::Chat::CommunityForbidden(c) => Some(ChatRecord {
            history_forbidden: true,
            protected: true,
            has_discussion: false,
            slow_mode_enabled: false,
            id: c.id,
            access_hash: c.access_hash.unwrap_or(0),
            title: c.title.clone(),
            username: None,
            is_channel: false,
            is_broadcast: false,
            is_megagroup: false,
            is_community: true,
            left: true,
            collapsed_in_dialogs: false,
            linked_community_id: None,
            broadcast_messages_allowed: false,
            manages_direct_messages: false,
            is_monoforum: false,
            linked_monoforum_id: None,
            message_price_stars: None,
            is_forum: false,
            can_manage_topics: false,
            can_post: false,
            can_pin: false,
            can_delete_for_everyone: false,
            can_set_ttl: false,
            can_change_info: false,
            signatures: false,
            signature_profiles: false,
            can_manage_antispam: false,
            can_post_stories: false,
            can_manage_giveaways: false,
            is_creator: false,
            can_invite_users: false,
            can_remove_members: false,
            verified: false,
            default_banned_rights: None,
            can_ban_users: false,
            can_add_admins: false,
            can_manage_ranks: false,
            can_manage_welcome: false,
            participants_count: None,
            photo_id: None,
            photo_dc_id: None,
            stripped_thumb: None,
            name_color: None,
            profile_color: None,
            emoji_status: None,
        }),
        enums::Chat::Empty(_) => None,
    }
}

/// Converts a [`UserRecord`] into a [`ContactSummary`].
#[must_use]
pub fn extract_contact_summary(user: &UserRecord) -> ContactSummary {
    ContactSummary {
        user_id: user.id,
        access_hash: user.access_hash,
        name: user.display_name(),
        username: user.username.clone(),
        phone: user.phone.clone(),
        online: user.online,
    }
}

/// Builds an [`AccountProfile`] from the logged-in user and session state.
#[expect(
    clippy::too_many_arguments,
    reason = "maps independent session fields into the immutable AccountProfile view"
)]
#[must_use]
pub fn extract_account_profile(
    self_user: Option<&UserRecord>,
    fallback_user_id: i64,
    dc_id: DcId,
    env: Environment,
    push_status: String,
    cached_blobs: usize,
    secret_chat_count: usize,
    avatar_bytes: Option<SharedBytes>,
) -> AccountProfile {
    let environment = crate::notification_link::environment_name(env).to_owned();
    if let Some(user) = self_user {
        let avatar = avatar_bytes.or_else(|| {
            user.stripped_thumb
                .as_deref()
                .and_then(expand_stripped_jpeg)
        });
        AccountProfile {
            premium: user.premium,
            user_id: user.id,
            first_name: user.first_name.clone(),
            last_name: user.last_name.clone(),
            username: user.username.clone(),
            phone: user.phone.clone(),
            dc_id: dc_id.as_i16(),
            push_status,
            cached_blobs,
            secret_chat_count,
            environment,
            avatar_bytes: avatar,
        }
    } else {
        AccountProfile {
            user_id: fallback_user_id,
            first_name: format!("User {fallback_user_id}"),
            dc_id: dc_id.as_i16(),
            push_status,
            cached_blobs,
            secret_chat_count,
            environment,
            avatar_bytes,
            ..AccountProfile::default()
        }
    }
}

/// Converts a TL `DialogFilter` into a [`FolderTab`].
#[must_use]
pub fn extract_folder_tab(filter: &enums::DialogFilter) -> Option<FolderTab> {
    match filter {
        enums::DialogFilter::DialogFilter(f) => Some(FolderTab {
            id: f.id,
            title: crate::folders::tab_title(&f.title.text, f.emoticon.as_deref()),
            unread_count: 0,
        }),
        enums::DialogFilter::Chatlist(f) => Some(FolderTab {
            id: f.id,
            title: crate::folders::tab_title(&f.title.text, f.emoticon.as_deref()),
            unread_count: 0,
        }),
        enums::DialogFilter::Default(_) => Some(FolderTab {
            id: 0,
            title: "All Chats".to_owned(),
            unread_count: 0,
        }),
    }
}

/// Converts a TL `DialogFilter` into a structured [`DialogFilterRule`].
#[must_use]
pub fn extract_dialog_filter_rule(
    filter: &enums::DialogFilter,
    self_user_id: Option<i64>,
) -> Option<DialogFilterRule> {
    match filter {
        enums::DialogFilter::DialogFilter(f) => Some(DialogFilterRule::Filter {
            id: f.id,
            title: f.title.text.clone(),
            appearance: crate::FolderAppearance {
                icon: f.emoticon.clone(),
                title_noanimate: f.title_noanimate,
                tag_color: f.color,
                pending_tag: None,
                title_entities: parse_entities(&f.title.text, &f.title.entities),
                has_my_invites: false,
            },
            contacts: f.contacts,
            non_contacts: f.non_contacts,
            groups: f.groups,
            broadcasts: f.broadcasts,
            bots: f.bots,
            exclude_muted: f.exclude_muted,
            exclude_read: f.exclude_read,
            exclude_archived: f.exclude_archived,
            pinned_peers: f
                .pinned_peers
                .iter()
                .filter_map(|p| input_peer_to_chat_id(p, self_user_id))
                .collect(),
            include_peers: f
                .include_peers
                .iter()
                .filter_map(|p| input_peer_to_chat_id(p, self_user_id))
                .collect(),
            exclude_peers: f
                .exclude_peers
                .iter()
                .filter_map(|p| input_peer_to_chat_id(p, self_user_id))
                .collect(),
        }),
        enums::DialogFilter::Chatlist(f) => Some(DialogFilterRule::Chatlist {
            id: f.id,
            title: f.title.text.clone(),
            appearance: crate::FolderAppearance {
                icon: f.emoticon.clone(),
                title_noanimate: f.title_noanimate,
                tag_color: f.color,
                pending_tag: None,
                title_entities: parse_entities(&f.title.text, &f.title.entities),
                has_my_invites: f.has_my_invites,
            },
            pinned_peers: f
                .pinned_peers
                .iter()
                .filter_map(|p| input_peer_to_chat_id(p, self_user_id))
                .collect(),
            include_peers: f
                .include_peers
                .iter()
                .filter_map(|p| input_peer_to_chat_id(p, self_user_id))
                .collect(),
        }),
        enums::DialogFilter::Default(_) => None,
    }
}

/// Extracts an optional avatar download descriptor `(cache_key, target)` for a peer.
#[must_use]
pub fn extract_peer_avatar_target(
    chat: ChatId,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
) -> Option<(String, DownloadTarget)> {
    let (photo_id, dc_id, peer) = match chat {
        ChatId::User(uid) => {
            let rec = users.get(&uid)?;
            (
                rec.photo_id?,
                rec.photo_dc_id.unwrap_or(2),
                enums::InputPeer::User(types::InputPeerUser {
                    user_id: uid,
                    access_hash: rec.access_hash,
                }),
            )
        }
        ChatId::Group(cid) => {
            let rec = chats.get(&cid)?;
            (
                rec.photo_id?,
                rec.photo_dc_id.unwrap_or(2),
                enums::InputPeer::Chat(types::InputPeerChat { chat_id: cid }),
            )
        }
        ChatId::Channel(cid) => {
            let rec = chats.get(&cid)?;
            (
                rec.photo_id?,
                rec.photo_dc_id.unwrap_or(2),
                enums::InputPeer::Channel(types::InputPeerChannel {
                    channel_id: cid,
                    access_hash: rec.access_hash,
                }),
            )
        }
        ChatId::Secret(_) => return None,
    };
    let cache_key = avatar_cache_key(chat, photo_id);
    Some((
        cache_key,
        DownloadTarget::PeerAvatar {
            chat,
            photo_id,
            dc_id,
            peer,
        },
    ))
}

/// Expands Telegram's stripped JPEG thumbnail payload (`photoStrippedSize`) into a valid JPEG.
#[must_use]
pub fn expand_stripped_jpeg(bytes: &[u8]) -> Option<SharedBytes> {
    if bytes.len() < 3 || bytes[0] != 0x01 {
        return None;
    }
    let mut out = Vec::with_capacity(STRIPPED_JPEG_HEADER.len() + bytes.len() - 3 + 2);
    out.extend_from_slice(&STRIPPED_JPEG_HEADER);
    out[164] = bytes[1];
    out[166] = bytes[2];
    out.extend_from_slice(&bytes[3..]);
    out.extend_from_slice(&[0xff, 0xd9]);
    Some(SharedBytes::from(out))
}

/// Converts Telegram UTF-16 message entity spans accurately into UTF-8 byte-offset [`TextSpan`]s.
#[must_use]
pub fn parse_entities(text: &str, entities: &[enums::MessageEntity]) -> Vec<TextSpan> {
    if entities.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut utf16_to_byte = Vec::with_capacity(text.len() + 1);
    let mut utf16_len = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        let units = ch.len_utf16();
        for _ in 0..units {
            utf16_to_byte.push(byte_idx);
        }
        utf16_len += units;
    }
    utf16_to_byte.push(text.len());

    let map_offset = |units: i32| -> usize {
        let idx = usize::try_from(units).unwrap_or(0).min(utf16_len);
        utf16_to_byte[idx]
    };

    let mut spans = Vec::with_capacity(entities.len());
    for entity in entities {
        let (offset, length, kind) = match entity {
            enums::MessageEntity::Bold(e) => (e.offset, e.length, TextStyleKind::Bold),
            enums::MessageEntity::Italic(e) => (e.offset, e.length, TextStyleKind::Italic),
            enums::MessageEntity::Underline(e) => (e.offset, e.length, TextStyleKind::Underline),
            enums::MessageEntity::Strike(e) => (e.offset, e.length, TextStyleKind::Strike),
            enums::MessageEntity::Code(e) => (e.offset, e.length, TextStyleKind::Code),
            enums::MessageEntity::Pre(e) => (
                e.offset,
                e.length,
                TextStyleKind::Pre {
                    language: e.language.clone(),
                },
            ),
            enums::MessageEntity::Spoiler(e) => (e.offset, e.length, TextStyleKind::Spoiler),
            enums::MessageEntity::TextUrl(e) => {
                (e.offset, e.length, TextStyleKind::Link(e.url.clone()))
            }
            enums::MessageEntity::Url(e) => {
                let start = map_offset(e.offset);
                let end = map_offset(e.offset.saturating_add(e.length));
                if start < end {
                    spans.push(TextSpan {
                        start,
                        end,
                        kind: TextStyleKind::Link(text[start..end].to_owned()),
                    });
                }
                continue;
            }
            enums::MessageEntity::Mention(e) => (e.offset, e.length, TextStyleKind::Mention),
            enums::MessageEntity::MentionName(e) => {
                (e.offset, e.length, TextStyleKind::MentionName(e.user_id))
            }
            enums::MessageEntity::InputMessageEntityMentionName(e) => {
                let enums::InputUser::InputUser(user) = &e.user_id else {
                    continue;
                };
                (e.offset, e.length, TextStyleKind::MentionName(user.user_id))
            }
            enums::MessageEntity::Hashtag(e) => (e.offset, e.length, TextStyleKind::Hashtag),
            enums::MessageEntity::Cashtag(e) => (e.offset, e.length, TextStyleKind::Cashtag),
            enums::MessageEntity::Blockquote(e) => (
                e.offset,
                e.length,
                if e.collapsed {
                    TextStyleKind::ExpandableBlockquote
                } else {
                    TextStyleKind::Blockquote
                },
            ),
            enums::MessageEntity::FormattedDate(e) => (
                e.offset,
                e.length,
                TextStyleKind::FormattedDate {
                    date: e.date,
                    format: crate::model::FormattedDateFormat {
                        relative: e.relative,
                        short_time: e.short_time,
                        long_time: e.long_time,
                        short_date: e.short_date,
                        long_date: e.long_date,
                        day_of_week: e.day_of_week,
                    },
                },
            ),
            enums::MessageEntity::CustomEmoji(e) => (
                e.offset,
                e.length,
                TextStyleKind::CustomEmoji {
                    document_id: e.document_id,
                },
            ),
            _ => continue,
        };
        let start = map_offset(offset);
        let end = map_offset(offset.saturating_add(length));
        if start < end {
            spans.push(TextSpan { start, end, kind });
        }
    }
    spans
}

/// Formats a Unix timestamp in seconds relative to `now` using pure UTC calendar arithmetic.
#[must_use]
pub fn format_time_label(date: i32, now: i32) -> String {
    if date <= 0 {
        return String::new();
    }
    let ts = i64::from(date);
    let now_ts = i64::from(now.max(date));
    let secs_in_day = 86_400_i64;
    let day_num = ts.div_euclid(secs_in_day);
    let today_num = now_ts.div_euclid(secs_in_day);
    if day_num == today_num {
        let sod = ts.rem_euclid(secs_in_day);
        let hour = sod / 3_600;
        let minute = (sod % 3_600) / 60;
        return format!("{hour:02}:{minute:02}");
    }
    let diff_days = today_num.saturating_sub(day_num);
    if diff_days < 7 {
        const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
        let idx = day_num.rem_euclid(7) as usize;
        return WEEKDAYS[idx].to_owned();
    }
    let (_year, month, day) = civil_from_days(day_num);
    format!("{day:02}/{month:02}")
}

pub(crate) fn draft_markup(message: &str, entities: Option<&[enums::MessageEntity]>) -> String {
    match entities {
        Some(entities) if !entities.is_empty() => {
            let spans = parse_entities(message, entities);
            crate::format_entities_as_markdown(message, &spans)
        }
        _ => message.to_owned(),
    }
}

pub(crate) fn draft_text(draft: Option<&enums::DraftMessage>) -> Option<String> {
    match draft {
        Some(enums::DraftMessage::DraftMessage(dm)) if !dm.message.is_empty() => {
            Some(draft_markup(&dm.message, dm.entities.as_deref()))
        }
        _ => None,
    }
}

/// Extracts a [`DialogSummary`] from a TL `Dialog` and its latest message.
#[must_use]
pub fn extract_dialog_summary(
    dialog: &enums::Dialog,
    top_message: Option<&ChatMessage>,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
    now_secs: i32,
) -> Option<DialogSummary> {
    let enums::Dialog::Dialog(d) = dialog else {
        return None;
    };
    let id = peer_to_chat_id(&d.peer);
    let is_self =
        matches!(&d.peer, enums::Peer::User(u) if users.get(&u.user_id).is_some_and(|r| r.is_self));
    let title = if is_self {
        DialogSummary::SAVED.to_owned()
    } else {
        peer_display_name(users, chats, &d.peer)
    };
    let (
        username,
        online,
        supports_calls,
        access_hash,
        avatar_bytes,
        is_channel,
        can_post,
        verified,
        status_subtitle,
    ) = match &d.peer {
        enums::Peer::User(u) => users.get(&u.user_id).map_or_else(
            || {
                (
                    None,
                    false,
                    false,
                    0,
                    None,
                    false,
                    true,
                    false,
                    "cloud chat".to_owned(),
                )
            },
            |r| {
                let thumb = r.stripped_thumb.as_deref().and_then(expand_stripped_jpeg);
                let subtitle = r.chat_subtitle();
                (
                    r.username.clone(),
                    r.online,
                    !r.is_bot && !r.is_self && !r.is_replies(),
                    r.access_hash,
                    thumb,
                    false,
                    !r.is_replies(),
                    r.verified,
                    subtitle,
                )
            },
        ),
        enums::Peer::Chat(c) => chats.get(&c.chat_id).map_or_else(
            || {
                (
                    None,
                    false,
                    false,
                    0,
                    None,
                    false,
                    true,
                    false,
                    "group".to_owned(),
                )
            },
            |r| {
                let thumb = r.stripped_thumb.as_deref().and_then(expand_stripped_jpeg);
                (
                    None,
                    false,
                    false,
                    0,
                    thumb,
                    false,
                    r.can_post,
                    r.verified,
                    format_chat_subtitle(r),
                )
            },
        ),
        enums::Peer::Channel(c) => chats.get(&c.channel_id).map_or_else(
            || {
                (
                    None,
                    false,
                    false,
                    0,
                    None,
                    true,
                    false,
                    false,
                    "channel".to_owned(),
                )
            },
            |r| {
                let thumb = r.stripped_thumb.as_deref().and_then(expand_stripped_jpeg);
                (
                    r.username.clone(),
                    false,
                    false,
                    r.access_hash,
                    thumb,
                    r.is_broadcast,
                    r.can_post,
                    r.verified,
                    format_chat_subtitle(r),
                )
            },
        ),
    };
    let (preview, preview_thumb_bytes, last_date) = top_message.map_or_else(
        || (String::new(), None, 0),
        |msg| (message_preview(msg), message_preview_thumb(msg), msg.date),
    );
    let time_label = format_time_label(last_date, now_secs);
    let avatar_color = (id.stable_key().unsigned_abs() % 8) as u8;
    let muted = d
        .notify_settings
        .mute_until
        .is_some_and(|until| until > now_secs);
    let draft = draft_text(d.draft.as_ref());

    Some(DialogSummary {
        id,
        title,
        username,
        preview,
        preview_thumb_bytes,
        time_label,
        last_date,
        unread_count: u32::try_from(d.unread_count.max(0)).unwrap_or(0),
        unread_mark: d.unread_mark,
        unread_mentions_count: u32::try_from(d.unread_mentions_count.max(0)).unwrap_or(0),
        unread_reactions_count: u32::try_from(d.unread_reactions_count.max(0)).unwrap_or(0),
        pinned: d.pinned,
        muted,
        online,
        activity_label: None,
        is_secret: false,
        secret_status: None,
        pending_secret_request: false,
        draft,
        avatar_color,
        avatar_bytes,
        folder_id: d.folder_id.unwrap_or(0),
        supports_calls,
        access_hash,
        is_channel,
        can_post,
        verified,
        status_subtitle,
    })
}

/// Extracts an optional `reply_to_msg_id` from a TL `MessageReplyHeader`.
#[must_use]
pub fn extract_reply_to_id(reply_to: Option<&enums::MessageReplyHeader>) -> Option<i64> {
    reply_to.and_then(|reply| match reply {
        enums::MessageReplyHeader::MessageReplyHeader(h) => h.reply_to_msg_id.map(i64::from),
        enums::MessageReplyHeader::MessageReplyStoryHeader(_) => None,
    })
}

pub(crate) fn wire_preview<'a>(
    text: &'a str,
    entities: Option<&[enums::MessageEntity]>,
) -> std::borrow::Cow<'a, str> {
    let entities = entities.unwrap_or_default();
    if !entities
        .iter()
        .any(|entity| matches!(entity, enums::MessageEntity::Spoiler(_)))
    {
        return std::borrow::Cow::Borrowed(text);
    }
    crate::rich_text::preview_text(text, &parse_entities(text, entities))
}

pub(crate) fn reply_fields(
    chat: ChatId,
    reply: Option<&enums::MessageReplyHeader>,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
) -> (Option<i64>, Option<crate::ReplyExcerpt>) {
    let Some(enums::MessageReplyHeader::MessageReplyHeader(header)) = reply else {
        return (None, None);
    };
    let preview = header
        .quote_text
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|text| wire_preview(text, header.quote_entities.as_deref()));
    let text = preview.as_deref();
    let todo_item_id = header.todo_item_id.filter(|id| *id > 0);
    let Some(peer) = header
        .reply_to_peer_id
        .as_ref()
        .filter(|peer| peer_to_chat_id(peer) != chat)
    else {
        let excerpt = match (todo_item_id, text) {
            (Some(tid), Some(t)) => Some(crate::ReplyExcerpt::for_todo_item(tid, t)),
            (Some(tid), None) => Some(crate::ReplyExcerpt::for_todo_item(tid, "Checklist task")),
            (None, Some(t)) => Some(t.into()),
            (None, None) => None,
        };
        return (extract_reply_to_id(reply), excerpt);
    };
    // Local history, comment threading and timestamp playback all use chat-local IDs.
    let author = extract_forwarded_from(header.reply_from.as_ref(), users, chats)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| peer_display_name(users, chats, peer));
    let source = crate::QuoteSource {
        chat: peer_to_chat_id(peer),
        message_id: header.reply_to_msg_id.filter(|id| *id > 0),
        author,
    };
    (
        None,
        Some(crate::ReplyExcerpt {
            text: text.unwrap_or("Quoted message").into(),
            source: Some(source.into()),
            todo_item_id,
        }),
    )
}

/// Extracts an optional sender display label from a TL `MessageFwdHeader`.
#[must_use]
pub fn extract_forwarded_from(
    fwd_from: Option<&types::MessageFwdHeader>,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
) -> Option<String> {
    fwd_from.and_then(|fwd| {
        fwd.from_name.clone().or_else(|| {
            fwd.from_id
                .as_ref()
                .map(|peer| peer_display_name(users, chats, peer))
        })
    })
}

/// Extracts `(chat_id, message_id, unix_date)` from a TL `Message` (regular or service).
#[must_use]
pub fn message_date(msg: &enums::Message) -> Option<(ChatId, i32, i32)> {
    match msg {
        enums::Message::Message(m) => Some((peer_to_chat_id(&m.peer_id), m.id, m.date)),
        enums::Message::Service(s) => Some((peer_to_chat_id(&s.peer_id), s.id, s.date)),
        enums::Message::Empty(_) => None,
    }
}

/// Converts a TL `Message` into an [`ExtractedMessage`].
#[must_use]
pub fn extract_chat_message(
    msg: &enums::Message,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
    now_secs: i32,
) -> Option<ExtractedMessage> {
    extract_scoped_message(msg, users, chats, now_secs, &[])
}

pub(crate) fn extract_scoped_message(
    msg: &enums::Message,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
    now_secs: i32,
    restrictions: &[types::RestrictionReason],
) -> Option<ExtractedMessage> {
    match msg {
        enums::Message::Message(m) => {
            let inbox = replies::inbox(m, users);
            let chat = inbox.unwrap_or_else(|| peer_to_chat_id(&m.peer_id));
            let sender_id = m.from_id.as_ref().map(peer_to_chat_id).or_else(|| {
                if !m.out {
                    Some(chat)
                } else {
                    users
                        .values()
                        .find(|u| u.is_self)
                        .map(|u| ChatId::User(u.id))
                }
            });
            let sender_name = if let Some(peer) = m.from_id.as_ref() {
                peer_display_name(users, chats, peer)
            } else if m.out {
                self_display_name(users)
            } else {
                peer_display_name(users, chats, &m.peer_id)
            };
            if !restrictions.is_empty()
                || m.restriction_reason
                    .as_ref()
                    .is_some_and(|list| !list.is_empty())
            {
                // Do not expose captions, link cards, quotes or downloads before a decision.
                let message = ChatMessage {
                    protected: true,
                    comments: None,
                    id: i64::from(m.id),
                    sender_id,
                    sender_name,
                    outgoing: m.out,
                    text: String::new(),
                    entities: Vec::new(),
                    date: m.date,
                    time_label: format_time_label(m.date, now_secs),
                    edited: m.edit_date.is_some(),
                    pinned: m.pinned,
                    forwarded_from: None,
                    forwarded_from_chat: None,
                    reply_to_id: None,
                    reply_preview: None,
                    delivery: if m.out {
                        DeliveryState::Sent
                    } else {
                        DeliveryState::Read
                    },
                    reactions: Vec::new(),
                    attachment: Some(MessageAttachment::Restricted),
                    ttl_seconds: m.ttl_period.unwrap_or(0),
                    ttl_remaining_secs: None,
                    is_service: false,
                    views: None,
                    post_author: None,
                    grouped_id: None,
                    fact_check: None,
                };
                return Some(ExtractedMessage {
                    chat,
                    message,
                    own_protected: true,
                    auto_download: None,
                    deferred_download: None,
                    ephemeral_download: None,
                });
            }
            let mut text = m.message.clone();
            let mut entities = m
                .entities
                .as_deref()
                .map_or_else(Vec::new, |list| parse_entities(&text, list));
            let (mut attachment, mut auto_download, mut deferred_download, ephemeral_download) =
                if let Some((eph_att, eph_dl)) = extract_ephemeral_media(chat, m, &text) {
                    text.clear();
                    entities.clear();
                    (Some(eph_att), None, None, eph_dl)
                } else {
                    let (att, auto, def) = m.media.as_ref().map_or((None, None, None), |media| {
                        extract_media(chat, i64::from(m.id), media, users, chats)
                    });
                    (att, auto, def, None)
                };
            if let Some(rich) = m.rich_message.as_ref() {
                if text.trim().is_empty() {
                    let (rich_text, rich_entities) =
                        crate::rich_message::extract_rich_message_text(rich);
                    if !rich_text.is_empty() {
                        text = rich_text;
                        entities = rich_entities;
                    }
                }
                if attachment.is_none() {
                    if let Some(enums::Photo::Photo(photo)) = rich
                        .photos
                        .iter()
                        .find(|p| matches!(p, enums::Photo::Photo(_)))
                    {
                        let (bytes, download, width, height) =
                            photo_source(chat, i64::from(m.id), photo);
                        attachment = Some(MessageAttachment::Photo {
                            bytes,
                            width,
                            height,
                            caption: String::new(),
                            still: if download.is_some() {
                                crate::PhotoStill::Downloading
                            } else {
                                crate::PhotoStill::Preview
                            },
                            spoiler: false,
                        });
                        auto_download = download;
                    } else if let Some(doc) = rich
                        .documents
                        .iter()
                        .find(|d| matches!(d, enums::Document::Document(_)))
                    {
                        let synth = types::MessageMediaDocument {
                            nopremium: false,
                            spoiler: false,
                            video: false,
                            round: false,
                            voice: false,
                            document: Some(doc.clone()),
                            alt_documents: None,
                            video_cover: None,
                            video_timestamp: None,
                            ttl_seconds: None,
                        };
                        let (att, auto, def) =
                            extract_document_media(chat, i64::from(m.id), &synth);
                        attachment = att;
                        auto_download = auto;
                        deferred_download = def;
                    }
                }
            }
            if text.trim().is_empty()
                && attachment.is_none()
                && let Some(enums::MessageMedia::WebPage(wp)) = m.media.as_ref()
            {
                let fallback_url = match &wp.webpage {
                    enums::WebPage::Empty(e) => e.url.clone().map(|url| (e.id, url)),
                    _ => None,
                };
                if let Some((page_id, url)) = fallback_url.filter(|(_, u)| !u.is_empty()) {
                    attachment = Some(MessageAttachment::WebPage {
                        page_id,
                        layout: crate::PreviewLayout::default(),
                        url,
                        site_name: None,
                        title: None,
                        description: None,
                        photo_bytes: None,
                        video: crate::PreviewVideo::Unavailable,
                        has_instant_view: false,
                    });
                }
            }
            if let Some(MessageAttachment::WebPage { layout, .. }) = &mut attachment {
                layout.above = m.invert_media;
            }
            let reactions = m
                .reactions
                .as_ref()
                .map_or_else(Vec::new, extract_reactions);
            let forwarded_from = extract_forwarded_from(m.fwd_from.as_ref(), users, chats);
            let forwarded_from_chat = m
                .fwd_from
                .as_ref()
                .and_then(|fwd| fwd.from_id.as_ref())
                .map(peer_to_chat_id);
            let (sender_id, sender_name, forwarded_from, forwarded_from_chat) =
                if inbox.is_some() && replies::comment(m).is_some() {
                    (
                        forwarded_from_chat,
                        forwarded_from.unwrap_or_else(|| "Reply".into()),
                        None,
                        None,
                    )
                } else {
                    (sender_id, sender_name, forwarded_from, forwarded_from_chat)
                };
            let (reply_to_id, excerpt) = reply_fields(chat, m.reply_to.as_ref(), users, chats);
            let delivery = if m.out {
                DeliveryState::Sent
            } else {
                DeliveryState::Read
            };
            let is_ephemeral = matches!(attachment, Some(MessageAttachment::EphemeralMedia(_)));
            let own_protected = m.noforwards
                || is_ephemeral
                || matches!(&m.media,Some(enums::MessageMedia::Invoice(invoice)) if invoice.extended_media.is_some())
                || matches!(&m.media, Some(enums::MessageMedia::PaidMedia(_)));
            let chat_msg = ChatMessage {
                protected: own_protected || chat_protected(chat, chats),
                comments: m
                    .replies
                    .as_ref()
                    .and_then(crate::PostComments::from_replies),
                id: i64::from(m.id),
                sender_id,
                sender_name,
                outgoing: m.out,
                text,
                entities,
                date: m.date,
                time_label: format_time_label(m.date, now_secs),
                edited: m.edit_date.is_some(),
                pinned: m.pinned,
                forwarded_from,
                forwarded_from_chat,
                reply_to_id,
                reply_preview: excerpt,
                delivery,
                reactions,
                attachment,
                ttl_seconds: m.ttl_period.unwrap_or(0),
                ttl_remaining_secs: None,
                is_service: false,
                views: m.views,
                post_author: m.post_author.clone(),
                grouped_id: m.grouped_id,
                fact_check: m
                    .factcheck
                    .as_ref()
                    .and_then(crate::fact_check::extract_fact_check),
            };
            Some(ExtractedMessage {
                chat,
                message: chat_msg,
                own_protected,
                auto_download,
                deferred_download,
                ephemeral_download,
            })
        }
        enums::Message::Service(s) => {
            let chat = peer_to_chat_id(&s.peer_id);
            let sender_id = s.from_id.as_ref().map(peer_to_chat_id);
            let sender_name = s
                .from_id
                .as_ref()
                .map_or_else(String::new, |peer| peer_display_name(users, chats, peer));
            let text = format_message_action(&s.action, users, chats);
            let suggested_attachment = match &s.action {
                enums::MessageAction::SuggestProfilePhoto(action) => match &action.photo {
                    enums::Photo::Photo(photo) => Some(MessageAttachment::SuggestedProfilePhoto {
                        photo_id: photo.id,
                        access_hash: photo.access_hash,
                        file_reference: photo.file_reference.clone(),
                        accepted: false,
                    }),
                    enums::Photo::Empty(_) => None,
                },
                enums::MessageAction::NoForwardsRequest(req) => {
                    Some(MessageAttachment::NoForwardsRequest {
                        prev_enabled: req.prev_value,
                        new_enabled: req.new_value,
                        expired: req.expired,
                    })
                }
                _ => None,
            };
            let is_service = suggested_attachment.is_none();
            let chat_msg = ChatMessage {
                protected: true,
                comments: None,
                id: i64::from(s.id),
                sender_id,
                sender_name,
                outgoing: s.out,
                text,
                entities: Vec::new(),
                date: s.date,
                time_label: format_time_label(s.date, now_secs),
                edited: false,
                pinned: false,
                forwarded_from: None,
                forwarded_from_chat: None,
                reply_to_id: None,
                reply_preview: None,
                delivery: DeliveryState::Read,
                reactions: Vec::new(),
                attachment: suggested_attachment,
                ttl_seconds: 0,
                ttl_remaining_secs: None,
                is_service,
                views: None,
                post_author: None,
                grouped_id: None,
                fact_check: None,
            };
            Some(ExtractedMessage {
                chat,
                message: chat_msg,
                own_protected: true,
                auto_download: None,
                deferred_download: None,
                ephemeral_download: None,
            })
        }
        enums::Message::Empty(_) => None,
    }
}

/// Converts TL `PhoneConnection` descriptors into VoIP [`CallEndpoint`]s.
#[must_use]
pub fn extract_call_endpoints(connections: &[enums::PhoneConnection]) -> Vec<CallEndpoint> {
    let mut out = Vec::with_capacity(connections.len());
    for conn in connections {
        match conn {
            enums::PhoneConnection::PhoneConnection(c) => {
                let Some(ip) = c.ip.parse::<IpAddr>().ok() else {
                    continue;
                };
                let Ok(port) = u16::try_from(c.port) else {
                    continue;
                };
                let mut peer_tag = [0u8; 16];
                if c.peer_tag.len() == 16 {
                    peer_tag.copy_from_slice(&c.peer_tag);
                }
                let kind = if peer_tag == [0u8; 16] {
                    EndpointKind::PeerToPeer
                } else {
                    EndpointKind::Reflector
                };
                out.push(CallEndpoint {
                    id: c.id,
                    addr: SocketAddr::new(ip, port),
                    peer_tag,
                    kind,
                    rtt_ms: 0.0,
                    last_rx_ms: 0,
                    packets_sent: 0,
                    packets_lost: 0,
                });
            }
            enums::PhoneConnection::Webrtc(_) => {}
        }
    }
    out
}

/// Converts TL `PhoneConnection::Webrtc` descriptors into [`WebRtcIceServer`]s.
#[must_use]
pub fn extract_webrtc_servers(connections: &[enums::PhoneConnection]) -> Vec<WebRtcIceServer> {
    let mut out = Vec::new();
    for conn in connections {
        let enums::PhoneConnection::Webrtc(c) = conn else {
            continue;
        };
        let Ok(port) = u16::try_from(c.port) else {
            continue;
        };
        let username = (!c.username.is_empty()).then(|| c.username.clone());
        let password = (!c.password.is_empty()).then(|| c.password.clone());
        if let Ok(ip) = c.ip.parse::<IpAddr>() {
            out.push(WebRtcIceServer {
                addr: SocketAddr::new(ip, port),
                username: username.clone(),
                password: password.clone(),
                is_turn: c.turn,
                is_stun: c.stun,
            });
        }
        if !c.ipv6.is_empty()
            && let Ok(ip6) = c.ipv6.parse::<IpAddr>()
        {
            out.push(WebRtcIceServer {
                addr: SocketAddr::new(ip6, port),
                username,
                password,
                is_turn: c.turn,
                is_stun: c.stun,
            });
        }
    }
    out
}

/// Converts an optional TL `PhoneCallDiscardReason` to [`CallEndReason`].
#[must_use]
pub const fn extract_discard_reason(
    reason: Option<&enums::PhoneCallDiscardReason>,
) -> CallEndReason {
    match reason {
        Some(enums::PhoneCallDiscardReason::Missed(_)) => CallEndReason::Missed,
        Some(enums::PhoneCallDiscardReason::Busy(_)) => CallEndReason::Busy,
        Some(enums::PhoneCallDiscardReason::Disconnect(_)) => CallEndReason::Disconnect,
        Some(
            enums::PhoneCallDiscardReason::Hangup(_)
            | enums::PhoneCallDiscardReason::MigrateConferenceCall(_),
        )
        | None => CallEndReason::Hangup,
    }
}

/// Converts a TL `SendMessageAction` into a short dialog activity label.
#[must_use]
pub fn extract_typing_label(action: &enums::SendMessageAction) -> Option<String> {
    match action {
        enums::SendMessageAction::SendMessageTypingAction(_) => Some("typing...".to_owned()),
        enums::SendMessageAction::SendMessageRecordAudioAction(_) => {
            Some("recording voice...".to_owned())
        }
        enums::SendMessageAction::SendMessageUploadAudioAction(_) => {
            Some("sending voice...".to_owned())
        }
        enums::SendMessageAction::SendMessageUploadPhotoAction(_) => {
            Some("sending photo...".to_owned())
        }
        enums::SendMessageAction::SendMessageUploadDocumentAction(_) => {
            Some("sending file...".to_owned())
        }
        enums::SendMessageAction::SendMessageCancelAction(_) => None,
        _ => None,
    }
}

/// Produces a single-line preview label for a dialog list row.
#[must_use]
pub fn message_preview(msg: &ChatMessage) -> String {
    let preview = crate::rich_text::preview_text(&msg.text, &msg.entities);
    if let Some(line) = preview.lines().map(str::trim).find(|l| !l.is_empty()) {
        return preview_line(line);
    }
    let att = attachment_preview(&msg.attachment);
    if !att.is_empty() {
        return att;
    }
    if let Some(fwd) = msg.forwarded_from.as_deref().filter(|s| !s.is_empty()) {
        return format!("Forwarded from {fwd}");
    }
    String::new()
}

/// Extracts a compact inline preview thumbnail for a chat list row when the latest message carries
/// unmasked, non-protected visual media.
#[must_use]
pub fn message_preview_thumb(msg: &ChatMessage) -> Option<SharedBytes> {
    if msg.protected || msg.ttl_seconds > 0 {
        return None;
    }
    match msg.attachment.as_ref()? {
        MessageAttachment::Photo { bytes, spoiler, .. }
        | MessageAttachment::LivePhoto { bytes, spoiler, .. } => {
            (!*spoiler).then(|| bytes.clone()).flatten()
        }
        MessageAttachment::Sticker { bytes, .. } => bytes.clone(),
        MessageAttachment::Video {
            thumb_bytes,
            spoiler,
            ..
        } => (!*spoiler).then(|| thumb_bytes.clone()).flatten(),
        MessageAttachment::WebPage { photo_bytes, .. } => photo_bytes.clone(),
        _ => None,
    }
}

pub(crate) fn preview_line(line: &str) -> String {
    if !line.contains(char::is_whitespace) {
        if crate::TelegramDeepLink::is_telegram_url(line)
            && matches!(
                crate::parse_telegram_link(line),
                Some(crate::TelegramDeepLink::Invite { .. })
            )
        {
            return "Telegram invitation".into();
        }
        if let Some(address) = line.strip_prefix("https://")
            && let Some(host) = address.split(['/', '?', '#']).next()
            && host.contains('.')
            && !host.contains('@')
        {
            return address.to_owned();
        }
    }
    line.to_owned()
}

pub(crate) fn attachment_preview(attachment: &Option<MessageAttachment>) -> String {
    match attachment {
        Some(MessageAttachment::Photo { caption, .. }) => {
            if caption.is_empty() {
                "Photo".to_owned()
            } else {
                caption.clone()
            }
        }
        Some(MessageAttachment::LivePhoto { caption, mode, .. }) => {
            if caption.is_empty() {
                format!("Live Photo ({})", mode.label())
            } else {
                caption.clone()
            }
        }
        Some(MessageAttachment::Video {
            is_gif, is_round, ..
        }) => {
            if *is_round {
                "Video message".to_owned()
            } else if *is_gif {
                "GIF".to_owned()
            } else {
                "Video".to_owned()
            }
        }
        Some(MessageAttachment::Audio {
            title, performer, ..
        }) => match performer.as_deref() {
            Some(artist) if !artist.is_empty() => format!("Audio: {artist} - {title}"),
            _ => format!("Audio: {title}"),
        },
        Some(MessageAttachment::VoiceNote { .. }) => "Voice message".to_owned(),
        Some(MessageAttachment::Document { file_name, .. }) => file_name.clone(),
        Some(MessageAttachment::Sticker { alt, .. }) => format!("{alt} Sticker"),
        Some(MessageAttachment::WebPage { title, url, .. }) => title
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| url.clone()),
        Some(MessageAttachment::Poll { question, .. }) => format!("Poll: {question}"),
        Some(MessageAttachment::Checklist { title, .. }) => format!("Checklist: {title}"),
        Some(MessageAttachment::Contact { name, .. }) => format!("Contact: {name}"),
        Some(MessageAttachment::GeoPoint { .. }) => "Location".to_owned(),
        Some(MessageAttachment::Venue { title, .. }) => {
            if title.is_empty() {
                "Venue".to_owned()
            } else {
                format!("Location: {title}")
            }
        }
        Some(MessageAttachment::GeoLive { .. }) => "Live location".to_owned(),
        Some(MessageAttachment::Restricted) => "Restricted content".into(),
        Some(MessageAttachment::Unsupported) => "Unsupported message — update CranGram".to_owned(),
        Some(MessageAttachment::SuggestedProfilePhoto { .. }) => {
            "Suggested a profile photo".to_owned()
        }
        Some(MessageAttachment::NoForwardsRequest {
            new_enabled,
            expired,
            ..
        }) => {
            if *expired {
                "Sharing restriction request expired".to_owned()
            } else if *new_enabled {
                "Requested to restrict sharing".to_owned()
            } else {
                "Requested to allow sharing".to_owned()
            }
        }
        Some(MessageAttachment::PaidAlbum(album)) => {
            format!("Album · {} items", album.pages().len())
        }
        Some(MessageAttachment::PaidPreview { price, .. }) => format!("Locked media · {price}"),
        Some(MessageAttachment::Giveaway { title, .. }) => format!("Giveaway: {title}"),
        Some(
            MessageAttachment::IllustratedInvoice { badge, title, .. }
            | MessageAttachment::InfoCard { badge, title, .. },
        ) => {
            if title.is_empty() {
                badge.clone()
            } else {
                format!("{badge}: {title}")
            }
        }
        Some(MessageAttachment::EphemeralMedia(summary)) => {
            summary.kind.title(summary.mode).to_owned()
        }
        Some(MessageAttachment::Dice { emoticon, value }) => {
            let outcome = crate::decode_dice_outcome(emoticon, *value);
            format!("{emoticon} {}", outcome.label)
        }
        None => String::new(),
    }
}

/// Encodes `data` as unpadded URL-safe Base64 (RFC 4648 §5) for `tg://login?token=...`.
#[must_use]
pub fn base64url_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((data.len() * 4).div_ceil(3));
    let (chunks, remainder) = data.as_chunks::<3>();
    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(char::from(TABLE[((n >> 18) & 0x3f) as usize]));
        out.push(char::from(TABLE[((n >> 12) & 0x3f) as usize]));
        out.push(char::from(TABLE[((n >> 6) & 0x3f) as usize]));
        out.push(char::from(TABLE[(n & 0x3f) as usize]));
    }
    match remainder {
        [b0] => {
            let n = u32::from(*b0) << 16;
            out.push(char::from(TABLE[((n >> 18) & 0x3f) as usize]));
            out.push(char::from(TABLE[((n >> 12) & 0x3f) as usize]));
        }
        [b0, b1] => {
            let n = (u32::from(*b0) << 16) | (u32::from(*b1) << 8);
            out.push(char::from(TABLE[((n >> 18) & 0x3f) as usize]));
            out.push(char::from(TABLE[((n >> 12) & 0x3f) as usize]));
            out.push(char::from(TABLE[((n >> 6) & 0x3f) as usize]));
        }
        _ => {}
    }
    out
}

/// Converts a TL `MessageReactions` payload into UI reaction pills.
#[must_use]
pub fn extract_reactions(reactions: &types::MessageReactions) -> Vec<MessageReaction> {
    extract_reactions_with_alts(reactions, &HashMap::new())
}

pub(crate) fn extract_reactions_with_alts(
    reactions: &types::MessageReactions,
    custom_alts: &HashMap<i64, String>,
) -> Vec<MessageReaction> {
    let mut out = Vec::with_capacity(reactions.results.len());
    for item in &reactions.results {
        let count = u32::try_from(item.count.max(0)).unwrap_or(0);
        let chosen = item.chosen_order.is_some();
        match &item.reaction {
            enums::Reaction::Emoji(e) if !e.emoticon.is_empty() => {
                out.push(MessageReaction {
                    emoji: e.emoticon.clone(),
                    source: crate::ReactionSource::Emoji,
                    count,
                    chosen,
                });
            }
            enums::Reaction::CustomEmoji(c) if c.document_id != 0 => {
                let emoji = custom_alts
                    .get(&c.document_id)
                    .filter(|alt| !alt.is_empty())
                    .cloned()
                    .unwrap_or_else(|| crate::CUSTOM_EMOJI_FALLBACK.to_owned());
                out.push(MessageReaction {
                    emoji,
                    source: crate::ReactionSource::CustomEmoji(c.document_id),
                    count,
                    chosen,
                });
            }
            enums::Reaction::Paid(_) if count > 0 => {
                // Only the account's own amount belongs in the compact reaction row.
                let mine = reactions
                    .top_reactors
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .find(|entry| entry.my)
                    .and_then(|entry| u32::try_from(entry.count).ok())
                    .filter(|amount| *amount <= count)
                    .and_then(std::num::NonZeroU32::new);
                out.push(MessageReaction {
                    emoji: "⭐".to_owned(),
                    source: crate::ReactionSource::PaidStars { mine },
                    count,
                    chosen: mine.is_some() || chosen,
                });
            }
            enums::Reaction::Empty(_)
            | enums::Reaction::Emoji(_)
            | enums::Reaction::CustomEmoji(_)
            | enums::Reaction::Paid(_) => {}
        }
    }
    out
}

fn extract_chat_photo(photo: &enums::ChatPhoto) -> (Option<i64>, Option<i16>, Option<Vec<u8>>) {
    match photo {
        enums::ChatPhoto::ChatPhoto(p) => (
            Some(p.photo_id),
            Some(p.dc_id as i16),
            p.stripped_thumb.clone(),
        ),
        enums::ChatPhoto::Empty(_) => (None, None, None),
    }
}

fn format_message_action(
    action: &enums::MessageAction,
    users: &HashMap<i64, UserRecord>,
    _chats: &HashMap<i64, ChatRecord>,
) -> String {
    use crangram_tl::api::enums::MessageAction as Action;
    use gift_receipt::{giveaway, named, premium, with_note};

    use crate::invoice::payment;
    match action {
        Action::PaymentSent(payment) => {
            let label = if payment.recurring_used {
                "Subscription renewed"
            } else if payment.recurring_init {
                "Subscription started"
            } else {
                "Payment sent"
            };
            crate::invoice::payment(label, &payment.currency, payment.total_amount)
        }
        Action::PaymentSentMe(payment) => {
            crate::invoice::payment("Payment received", &payment.currency, payment.total_amount)
        }
        Action::PaymentRefunded(payment) => {
            crate::invoice::payment("Payment refunded", &payment.currency, payment.total_amount)
        }
        Action::PhoneCall(call) => {
            let kind = if call.video {
                "Video call"
            } else {
                "Voice call"
            };
            match call.reason.as_ref() {
                Some(enums::PhoneCallDiscardReason::Missed(_)) => {
                    format!("Missed {}", kind.to_lowercase())
                }
                Some(enums::PhoneCallDiscardReason::Busy(_)) => {
                    format!("Busy {}", kind.to_lowercase())
                }
                Some(enums::PhoneCallDiscardReason::Disconnect(_)) => {
                    format!("{kind} disconnected")
                }
                Some(
                    enums::PhoneCallDiscardReason::Hangup(_)
                    | enums::PhoneCallDiscardReason::MigrateConferenceCall(_),
                )
                | None => {
                    if let Some(secs) = call.duration.filter(|&d| d > 0) {
                        format!("{kind} ({}:{:02})", secs / 60, secs % 60)
                    } else {
                        kind.to_owned()
                    }
                }
            }
        }
        Action::PinMessage(_) => "Pinned a message".to_owned(),
        Action::ChatCreate(c) => format!("Created group \"{}\"", c.title),
        Action::ChannelCreate(c) => format!("Created channel \"{}\"", c.title),
        Action::ChatEditTitle(c) => format!("Changed title to \"{}\"", c.title),
        Action::ChatEditPhoto(_) => "Changed group photo".to_owned(),
        Action::ChatDeletePhoto(_) => "Removed group photo".to_owned(),
        Action::ChatAddUser(c) => {
            let names: Vec<String> = c
                .users
                .iter()
                .map(|uid| {
                    users
                        .get(uid)
                        .map_or_else(|| format!("User {uid}"), UserRecord::display_name)
                })
                .collect();
            if names.is_empty() {
                "Joined the group".to_owned()
            } else {
                format!("Added {}", names.join(", "))
            }
        }
        Action::ChatDeleteUser(c) => {
            let name = users
                .get(&c.user_id)
                .map_or_else(|| format!("User {}", c.user_id), UserRecord::display_name);
            format!("{name} left the group")
        }
        Action::ChatJoinedByLink(_) => "Joined via invite link".to_owned(),
        Action::ChatJoinedByRequest(_) => "Joined the group".to_owned(),
        Action::ChatMigrateTo(_) => "Upgraded to supergroup".to_owned(),
        Action::ChannelMigrateFrom(c) => format!("Upgraded from \"{}\"", c.title),
        Action::HistoryClear(_) => "History cleared".to_owned(),
        Action::ScreenshotTaken(_) => "Took a screenshot".to_owned(),
        Action::SetMessagesTtl(t) => {
            if t.period > 0 {
                format!("Auto-delete set to {}s", t.period)
            } else {
                "Auto-delete disabled".to_owned()
            }
        }
        Action::GroupCall(g) => {
            if let Some(secs) = g.duration.filter(|&d| d > 0) {
                format!("Voice chat ended ({}:{:02})", secs / 60, secs % 60)
            } else {
                "Started a voice chat".to_owned()
            }
        }
        Action::CustomAction(a) => a.message.clone(),
        Action::ContactSignUp(_) => "Joined Telegram".to_owned(),
        Action::PaidMessagesPrice(p) => {
            if p.broadcast_messages_allowed {
                "Enabled channel direct messages".to_owned()
            } else {
                "Disabled channel direct messages".to_owned()
            }
        }
        Action::SuggestedPostApproval(a) => {
            if a.rejected {
                "Rejected a suggested post".to_owned()
            } else {
                "Approved a suggested post".to_owned()
            }
        }
        Action::SuggestedPostSuccess(_) => "Published a suggested post".to_owned(),
        Action::SuggestedPostRefund(_) => "Suggested post refunded".to_owned(),
        Action::TodoCompletions(c) => {
            let done = c.completed.len();
            let undone = c.incompleted.len();
            match (done, undone) {
                (d, 0) if d > 0 => format!(
                    "Completed {d} checklist {}",
                    if d == 1 { "task" } else { "tasks" }
                ),
                (0, u) if u > 0 => format!(
                    "Reopened {u} checklist {}",
                    if u == 1 { "task" } else { "tasks" }
                ),
                _ => "Updated checklist tasks".to_owned(),
            }
        }
        Action::TodoAppendTasks(a) => {
            let added = a.list.len();
            format!(
                "Added {added} checklist {}",
                if added == 1 { "task" } else { "tasks" }
            )
        }
        Action::SuggestProfilePhoto(_) => "Suggested a profile photo".to_owned(),
        Action::NoForwardsToggle(t) => {
            if t.new_value {
                "Restricted sharing and forwarding in this chat".to_owned()
            } else {
                "Re-enabled sharing and forwarding in this chat".to_owned()
            }
        }
        Action::NoForwardsRequest(req) => {
            if req.expired {
                "Sharing restriction request expired".to_owned()
            } else if req.new_value {
                "Requested to restrict sharing and forwarding in this chat".to_owned()
            } else {
                "Requested to allow sharing and forwarding in this chat".to_owned()
            }
        }
        Action::GiftPremium(gift) => {
            with_note(premium("Premium gift", gift.days), gift.message.as_ref())
        }
        Action::GiftCode(gift) => {
            let label = if gift.unclaimed {
                "Unclaimed Premium gift"
            } else if gift.via_giveaway {
                "Premium giveaway"
            } else {
                "Premium gift"
            };
            with_note(premium(label, gift.days), gift.message.as_ref())
        }
        Action::GiftStars(gift) => payment("Gift", "XTR", gift.stars),
        Action::PrizeStars(gift) => {
            let label = if gift.unclaimed {
                "Unclaimed prize"
            } else {
                "Giveaway prize"
            };
            payment(label, "XTR", gift.stars)
        }
        Action::GiveawayLaunch(start) => match start.stars {
            Some(stars) => payment("Giveaway started", "XTR", stars),
            None => "Premium giveaway started".into(),
        },
        Action::GiveawayResults(result) => giveaway(result),
        Action::StarGift(event) => {
            let label = if event.refunded {
                "Gift refunded"
            } else if event.converted {
                "Gift converted to Stars"
            } else if event.upgraded {
                "Gift upgraded"
            } else if event.auction_acquired {
                "Auction gift"
            } else {
                "Star gift"
            };
            with_note(named(label, &event.gift), event.message.as_ref())
        }
        Action::StarGiftUnique(event) => {
            let label = if event.refunded {
                "Collectible refunded"
            } else if event.transferred {
                "Collectible transferred"
            } else if event.craft {
                "Collectible crafted"
            } else if event.upgrade {
                "Gift upgraded"
            } else {
                "Collectible gift"
            };
            with_note(named(label, &event.gift), event.message.as_ref())
        }
        Action::StarGiftPurchaseOffer(offer) => {
            let label = if offer.accepted {
                "Gift offer accepted"
            } else if offer.declined {
                "Gift offer declined"
            } else {
                "Gift purchase offer"
            };
            named(label, &offer.gift)
        }
        Action::StarGiftPurchaseOfferDeclined(offer) => {
            let label = if offer.expired {
                "Gift offer expired"
            } else {
                "Gift offer declined"
            };
            named(label, &offer.gift)
        }

        Action::GiftTon(_) => "TON gift".into(),
        Action::StarGiftOnchainOffer(offer) => named(service_event::offer(offer), &offer.gift),
        Action::TopicCreate(topic) if !topic.title_missing && !topic.title.trim().is_empty() => {
            format!("Topic created · {}", topic.title.trim())
        }
        Action::TopicCreate(_) => "Topic created".into(),
        Action::TopicEdit(edit) => service_event::topic(edit),
        Action::PaidMessagesRefunded(refund) => {
            let label = match refund.count {
                1 => "Paid message refunded".into(),
                n if n > 1 => format!("{n} paid messages refunded"),
                _ => "Paid messages refunded".into(),
            };
            payment(&label, "XTR", refund.stars)
        }
        Action::NoPaidMessagesTokenUsed(_) => "Free messaging pass used".into(),
        Action::BoostApply(event) => {
            if event.boosts > 1 {
                format!("Applied {} boosts", event.boosts)
            } else {
                "Applied a boost".into()
            }
        }
        Action::SetChatTheme(_) => "Chat theme changed".into(),
        Action::SetChatWallPaper(event) => {
            if event.for_both {
                "Chat wallpaper changed for both participants".into()
            } else {
                "Chat wallpaper changed".into()
            }
        }
        Action::GameScore(event) => format!("Game score · {}", event.score),
        Action::GeoProximityReached(event) => {
            format!("Proximity alert · {} m", event.distance.max(0))
        }
        Action::InviteToGroupCall(_) => "Group call invitation".into(),
        Action::GroupCallScheduled(event) => service_event::scheduled_call(event.schedule_date),
        Action::ConferenceCall(event) => service_event::conference(event),
        Action::NewCreatorPending(_) => "Ownership transfer pending".into(),
        Action::ChangeCreator(_) => "Ownership transferred".into(),
        Action::ChangeCommunity(event) => {
            if event.community_id.is_some() {
                "Community updated".into()
            } else {
                "Community removed".into()
            }
        }
        Action::ChatJoinedViaCommunity(_) => "Joined through a community".into(),
        Action::SuggestBirthday(_) => "Birthday suggestion".into(),
        Action::PollAppendAnswer(_) => "Poll option added".into(),
        Action::PollDeleteAnswer(_) => "Poll option removed".into(),
        Action::BotAllowed(_) => "Bot access allowed".into(),
        Action::BotInvite(_) => "Bot invitation".into(),
        Action::ManagedBotCreated(_) => "Managed bot created".into(),
        Action::WebViewDataSentMe(_) => "Received Mini App data".into(),
        Action::WebViewDataSent(_) => "Sent Mini App data".into(),
        Action::RequestedPeer(_) => "Shared a chat with a bot".into(),
        Action::RequestedPeerSentMe(_) => "Received shared chat details".into(),
        Action::SecureValuesSent(_) => "Shared Telegram Passport details".into(),
        Action::SecureValuesSentMe(_) => "Received Telegram Passport details".into(),
        Action::GramTransfer(_) => "Gram transfer".into(),
        Action::WalletTonConnectRequest(request) => {
            if request.declined {
                "Wallet connection declined".into()
            } else if request.accepted {
                "Wallet connection accepted".into()
            } else {
                "Wallet connection request".into()
            }
        }
        Action::Empty(_) => "Service message".into(),
    }
}

pub(crate) fn extract_ephemeral_media(
    chat: ChatId,
    m: &types::Message,
    caption: &str,
) -> Option<(MessageAttachment, Option<DownloadTarget>)> {
    let message_id = i64::from(m.id);
    let outgoing = m.out;
    let media_unread = m.media_unread;
    let media = m.media.as_ref()?;
    match media {
        enums::MessageMedia::Photo(p) => {
            let mode = p
                .ttl_seconds
                .and_then(crate::EphemeralMediaMode::from_ttl_seconds)?;
            if let Some(enums::Photo::Photo(photo)) = p.photo.as_ref() {
                let (_, download, _, _) = photo_source(chat, message_id, photo);
                let opened_by_recipient = outgoing && !media_unread;
                let lifecycle = if opened_by_recipient {
                    crate::EphemeralMediaLifecycle::Expired
                } else {
                    crate::EphemeralMediaLifecycle::Unopened
                };
                let eph_dl = if !outgoing && lifecycle == crate::EphemeralMediaLifecycle::Unopened {
                    download
                } else {
                    None
                };
                let summary = crate::EphemeralMediaSummary {
                    kind: crate::EphemeralMediaKind::Photo,
                    mode,
                    lifecycle,
                    duration_secs: 0,
                    waveform: Vec::new(),
                    mime_type: "image/jpeg".to_owned(),
                    opened_by_recipient,
                    caption: caption.to_owned(),
                };
                Some((MessageAttachment::EphemeralMedia(summary), eph_dl))
            } else {
                let summary = crate::EphemeralMediaSummary {
                    kind: crate::EphemeralMediaKind::Photo,
                    mode,
                    lifecycle: crate::EphemeralMediaLifecycle::Expired,
                    duration_secs: 0,
                    waveform: Vec::new(),
                    mime_type: "image/jpeg".to_owned(),
                    opened_by_recipient: outgoing,
                    caption: String::new(),
                };
                Some((MessageAttachment::EphemeralMedia(summary), None))
            }
        }
        enums::MessageMedia::Document(d) => {
            let mode = d
                .ttl_seconds
                .and_then(crate::EphemeralMediaMode::from_ttl_seconds)?;
            if let Some(enums::Document::Document(doc)) = d.document.as_ref() {
                let mut file_name = String::new();
                let mut voice_info: Option<(i32, Vec<f32>)> = None;
                let mut video_info: Option<(i32, bool)> = None;
                for attr in &doc.attributes {
                    match attr {
                        enums::DocumentAttribute::Filename(f) => {
                            file_name.clone_from(&f.file_name);
                        }
                        enums::DocumentAttribute::Audio(a) if a.voice || d.voice => {
                            let bars = a.waveform.as_deref().map_or_else(
                                || vec![0.2; 32],
                                |raw| extract_waveform_bars(raw, 32),
                            );
                            voice_info = Some((a.duration, bars));
                        }
                        enums::DocumentAttribute::Video(v) => {
                            #[expect(
                                clippy::cast_possible_truncation,
                                reason = "video duration in seconds fits cleanly in i32"
                            )]
                            let dur = v.duration.max(0.0).round() as i32;
                            video_info = Some((dur, v.round_message || d.round));
                        }
                        _ => {}
                    }
                }
                let (kind, duration_secs, waveform, doc_kind, default_name) =
                    if let Some((dur, bars)) = voice_info {
                        (
                            crate::EphemeralMediaKind::VoiceNote,
                            dur,
                            bars,
                            CloudDocKind::Voice,
                            "voice.ogg",
                        )
                    } else if d.voice {
                        (
                            crate::EphemeralMediaKind::VoiceNote,
                            0,
                            vec![0.2; 32],
                            CloudDocKind::Voice,
                            "voice.ogg",
                        )
                    } else {
                        let (dur, is_round) = video_info.unwrap_or((0, d.round));
                        (
                            crate::EphemeralMediaKind::Video { is_round },
                            dur,
                            Vec::new(),
                            CloudDocKind::Video,
                            if is_round {
                                "video_note.mp4"
                            } else {
                                "video.mp4"
                            },
                        )
                    };
                let opened_by_recipient = outgoing && !media_unread;
                let lifecycle = if opened_by_recipient {
                    crate::EphemeralMediaLifecycle::Expired
                } else {
                    crate::EphemeralMediaLifecycle::Unopened
                };
                let eph_dl = if !outgoing && lifecycle == crate::EphemeralMediaLifecycle::Unopened {
                    Some(DownloadTarget::CloudDocument {
                        alternatives: Default::default(),
                        chat,
                        message_id,
                        doc_id: doc.id,
                        access_hash: doc.access_hash,
                        file_reference: doc.file_reference.clone(),
                        dc_id: doc.dc_id as i16,
                        kind: doc_kind,
                        file_name: if file_name.is_empty() {
                            default_name.to_owned()
                        } else {
                            file_name
                        },
                        mime_type: doc.mime_type.clone(),
                    })
                } else {
                    None
                };
                let summary = crate::EphemeralMediaSummary {
                    kind,
                    mode,
                    lifecycle,
                    duration_secs,
                    waveform,
                    mime_type: doc.mime_type.clone(),
                    opened_by_recipient,
                    caption: caption.to_owned(),
                };
                Some((MessageAttachment::EphemeralMedia(summary), eph_dl))
            } else {
                let kind = if d.voice {
                    crate::EphemeralMediaKind::VoiceNote
                } else {
                    crate::EphemeralMediaKind::Video { is_round: d.round }
                };
                let summary = crate::EphemeralMediaSummary {
                    kind,
                    mode,
                    lifecycle: crate::EphemeralMediaLifecycle::Expired,
                    duration_secs: 0,
                    waveform: Vec::new(),
                    mime_type: if d.voice {
                        "audio/ogg".to_owned()
                    } else {
                        "video/mp4".to_owned()
                    },
                    opened_by_recipient: outgoing,
                    caption: String::new(),
                };
                Some((MessageAttachment::EphemeralMedia(summary), None))
            }
        }
        _ => None,
    }
}

pub(crate) fn extract_media(
    chat: ChatId,
    message_id: i64,
    media: &enums::MessageMedia,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
) -> (
    Option<MessageAttachment>,
    Option<DownloadTarget>,
    Option<DownloadTarget>,
) {
    let media = match media {
        enums::MessageMedia::PaidMedia(post) => {
            crate::paid_media::single(&post.extended_media).unwrap_or(media)
        }
        other => other,
    };
    match media {
        enums::MessageMedia::Photo(p) => {
            let Some(enums::Photo::Photo(photo)) = p.photo.as_ref() else {
                let card = if p.ttl_seconds.is_some() {
                    MessageAttachment::InfoCard {
                        badge: "PHOTO".to_owned(),
                        title: "Self-destructing photo".to_owned(),
                        subtitle: "Expired".to_owned(),
                    }
                } else {
                    MessageAttachment::InfoCard {
                        badge: "PHOTO".to_owned(),
                        title: "Photo unavailable".to_owned(),
                        subtitle: String::new(),
                    }
                };
                return (Some(card), None, None);
            };
            let (bytes, download, width, height) = photo_source(chat, message_id, photo);
            if let Some(enums::Document::Document(doc)) = p.video.as_ref()
                && p.ttl_seconds.is_none()
                && doc.id != 0
                && let Ok(size) = usize::try_from(doc.size)
                && (1..=crate::media::MAX_FILE_BYTES).contains(&size)
                && doc.mime_type.eq_ignore_ascii_case("video/mp4")
                && let Ok(dc_id) = i16::try_from(doc.dc_id)
            {
                let duration_secs = doc
                    .attributes
                    .iter()
                    .find_map(|attr| match attr {
                        enums::DocumentAttribute::Video(v)
                            if v.duration.is_finite() && v.duration > 0.0 =>
                        {
                            Some(v.duration.ceil() as i32)
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                let motion = DownloadTarget::CloudDocument {
                    alternatives: Default::default(),
                    chat,
                    message_id,
                    doc_id: doc.id,
                    access_hash: doc.access_hash,
                    file_reference: doc.file_reference.clone(),
                    dc_id,
                    kind: CloudDocKind::Motion { size },
                    file_name: format!("motion_{}.mp4", doc.id),
                    mime_type: doc.mime_type.clone(),
                };
                let attachment = MessageAttachment::LivePhoto {
                    still: if download.is_some() {
                        crate::model::LivePhotoStill::Downloading
                    } else {
                        crate::model::LivePhotoStill::Preview
                    },
                    bytes,
                    width,
                    height,
                    video_bytes: None,
                    video_mime_type: doc.mime_type.clone(),
                    duration_secs,
                    mode: crate::LivePhotoMode::Motion,
                    caption: String::new(),
                    downloading: false,
                    spoiler: p.spoiler,
                };
                return (Some(attachment), download, Some(motion));
            }
            let attachment = MessageAttachment::Photo {
                bytes,
                width,
                height,
                caption: String::new(),
                still: if download.is_some() {
                    crate::PhotoStill::Downloading
                } else {
                    crate::PhotoStill::Preview
                },
                spoiler: p.spoiler,
            };
            (Some(attachment), download, None)
        }
        enums::MessageMedia::Document(d) => extract_document_media(chat, message_id, d),
        enums::MessageMedia::WebPage(wp) => extract_webpage_media(chat, message_id, wp),
        enums::MessageMedia::Poll(poll) => (Some(extract_poll_attachment(poll)), None, None),
        enums::MessageMedia::ToDo(todo) => (
            Some(extract_checklist_attachment(todo, users, chats)),
            None,
            None,
        ),
        enums::MessageMedia::Contact(ct) => {
            let name = format!("{} {}", ct.first_name, ct.last_name)
                .trim()
                .to_owned();
            (
                Some(MessageAttachment::Contact {
                    name: if name.is_empty() {
                        ct.phone_number.clone()
                    } else {
                        name
                    },
                    phone: ct.phone_number.clone(),
                }),
                None,
                None,
            )
        }
        enums::MessageMedia::Dice(dice) => (
            Some(MessageAttachment::Dice {
                emoticon: dice.emoticon.clone(),
                value: dice.value,
            }),
            None,
            None,
        ),
        enums::MessageMedia::Geo(g) => match &g.geo {
            enums::GeoPoint::GeoPoint(pt) => (
                Some(MessageAttachment::GeoPoint {
                    lat: pt.lat,
                    lon: pt.long,
                }),
                None,
                None,
            ),
            enums::GeoPoint::Empty(_) => (None, None, None),
        },
        enums::MessageMedia::Venue(v) => match &v.geo {
            enums::GeoPoint::GeoPoint(pt) => (
                Some(MessageAttachment::Venue {
                    title: v.title.clone(),
                    address: v.address.clone(),
                    lat: pt.lat,
                    lon: pt.long,
                }),
                None,
                None,
            ),
            enums::GeoPoint::Empty(_) => (
                Some(MessageAttachment::InfoCard {
                    badge: "VENUE".to_owned(),
                    title: v.title.clone(),
                    subtitle: v.address.clone(),
                }),
                None,
                None,
            ),
        },
        enums::MessageMedia::GeoLive(g) => match &g.geo {
            enums::GeoPoint::GeoPoint(pt) => (
                Some(MessageAttachment::GeoLive {
                    lat: pt.lat,
                    lon: pt.long,
                    period_secs: g.period,
                    proximity_radius: g.proximity_notification_radius.filter(|&r| r > 0),
                }),
                None,
                None,
            ),
            enums::GeoPoint::Empty(_) => (None, None, None),
        },
        enums::MessageMedia::Story(s) => (
            Some(MessageAttachment::InfoCard {
                badge: "STORY".to_owned(),
                title: if s.via_mention {
                    "Mentioned in a story".to_owned()
                } else {
                    "Shared story".to_owned()
                },
                subtitle: format!("Story #{}", s.id),
            }),
            None,
            None,
        ),
        enums::MessageMedia::Giveaway(g) => {
            let title = g
                .prize_description
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("{} prizes", g.quantity));
            let subtitle = match (g.months, g.stars) {
                (Some(m), _) => format!("{} × {m} months Telegram Premium", g.quantity),
                (None, Some(st)) => format!("{st} Telegram Stars · {} winners", g.quantity),
                (None, None) => format!("{} winners", g.quantity),
            };
            (
                Some(MessageAttachment::Giveaway {
                    title,
                    subtitle: if g.only_new_subscribers {
                        format!("{subtitle} · New subscribers only")
                    } else {
                        subtitle
                    },
                    status: crate::GiveawayStatus::Idle,
                }),
                None,
                None,
            )
        }
        enums::MessageMedia::GiveawayResults(g) => (
            Some(MessageAttachment::Giveaway {
                title: if g.refunded {
                    "Giveaway refunded".into()
                } else {
                    format!("{} winners selected", g.winners_count)
                },
                subtitle: g.prize_description.clone().unwrap_or_default(),
                status: crate::GiveawayStatus::Idle,
            }),
            None,
            None,
        ),
        enums::MessageMedia::Game(g) => (
            Some(MessageAttachment::InfoCard {
                badge: "GAME".to_owned(),
                title: g.game.title.clone(),
                subtitle: g.game.description.clone(),
            }),
            None,
            None,
        ),
        enums::MessageMedia::Invoice(inv) => (
            Some(crate::invoice::preview(chat, message_id, inv)),
            None,
            None,
        ),
        enums::MessageMedia::PaidMedia(pm) => (
            Some(
                crate::PaidAlbum::from_extended(chat, message_id, &pm.extended_media).map_or_else(
                    || crate::paid_media::summary(pm),
                    MessageAttachment::PaidAlbum,
                ),
            ),
            None,
            None,
        ),
        enums::MessageMedia::VideoStream(_) => (
            Some(MessageAttachment::InfoCard {
                badge: "LIVE STREAM".to_owned(),
                title: "Live video stream".to_owned(),
                subtitle: String::new(),
            }),
            None,
            None,
        ),
        enums::MessageMedia::Unsupported(_) => (Some(MessageAttachment::Unsupported), None, None),
        enums::MessageMedia::Widget(w) => (
            Some(MessageAttachment::InfoCard {
                badge: "WIDGET".to_owned(),
                title: "Interactive widget".to_owned(),
                subtitle: w.public_data.clone().unwrap_or_default(),
            }),
            None,
            None,
        ),
        enums::MessageMedia::Empty(_) => (None, None, None),
    }
}

pub(crate) fn pending_webpage_id(media: Option<&enums::MessageMedia>) -> Option<i64> {
    match media {
        Some(enums::MessageMedia::WebPage(wp)) => match &wp.webpage {
            enums::WebPage::Pending(p) => Some(p.id),
            _ => None,
        },
        _ => None,
    }
}

/// Converts a resolved TL [`types::WebPage`] into a [`MessageAttachment::WebPage`] and optional photo auto-download.
#[must_use]
pub fn extract_webpage_from_page(
    chat: ChatId,
    message_id: i64,
    page: &types::WebPage,
) -> (MessageAttachment, Option<DownloadTarget>) {
    let (photo_bytes, auto_dl) = match page.photo.as_ref() {
        Some(enums::Photo::Photo(photo)) => {
            let (preview, dl, _, _) = photo_source(chat, message_id, photo);
            (preview, dl)
        }
        _ => match page.document.as_ref() {
            Some(enums::Document::Document(doc)) => {
                let inline = inline_photo_preview(doc.thumbs.as_deref().unwrap_or(&[]));
                let dl = doc
                    .thumbs
                    .as_deref()
                    .and_then(pick_doc_thumb_size)
                    .map(|thumb_size| DownloadTarget::CloudDocumentThumb {
                        chat,
                        message_id,
                        doc_id: doc.id,
                        access_hash: doc.access_hash,
                        file_reference: doc.file_reference.clone(),
                        thumb_size,
                        dc_id: doc.dc_id as i16,
                    });
                (inline, dl)
            }
            _ => (None, None),
        },
    };
    let attachment = MessageAttachment::WebPage {
        page_id: page.id,
        layout: crate::PreviewLayout::default(),
        url: page.url.clone(),
        site_name: page.site_name.clone().filter(|s| !s.is_empty()),
        title: page.title.clone().filter(|s| !s.is_empty()),
        description: page.description.clone().filter(|s| !s.is_empty()),
        photo_bytes,
        video: crate::YouTubePreview::from_url(&page.url, page.duration).map_or(
            crate::PreviewVideo::Unavailable,
            crate::PreviewVideo::YouTube,
        ),
        has_instant_view: page.cached_page.is_some(),
    };
    (attachment, auto_dl)
}

fn extract_webpage_media(
    chat: ChatId,
    message_id: i64,
    media: &types::MessageMediaWebPage,
) -> (
    Option<MessageAttachment>,
    Option<DownloadTarget>,
    Option<DownloadTarget>,
) {
    let (mut attachment, auto_dl) = match &media.webpage {
        enums::WebPage::WebPage(page) => extract_webpage_from_page(chat, message_id, page),
        enums::WebPage::Pending(page) => (
            MessageAttachment::WebPage {
                page_id: page.id,
                url: page.url.clone().unwrap_or_default(),
                layout: crate::PreviewLayout::default(),
                site_name: None,
                title: None,
                description: None,
                photo_bytes: None,
                video: crate::PreviewVideo::Pending,
                has_instant_view: false,
            },
            None,
        ),
        _ => return (None, None, None),
    };
    if let MessageAttachment::WebPage { layout, .. } = &mut attachment {
        layout.size = if media.force_small_media {
            crate::PreviewSize::Small
        } else if media.force_large_media {
            crate::PreviewSize::Large
        } else {
            crate::PreviewSize::Automatic
        };
    }
    (Some(attachment), auto_dl, None)
}

/// Extracts lightweight preview metadata for media attached to a poll question,
/// answer option, or quiz explanation.
pub fn extract_poll_embedded_media(
    media: &enums::MessageMedia,
) -> Option<crate::model::PollEmbeddedMedia> {
    match media {
        enums::MessageMedia::Photo(p) => {
            let enums::Photo::Photo(photo) = p.photo.as_ref()? else {
                return None;
            };
            let mut preview_bytes = None;
            let mut width = 0u32;
            let mut height = 0u32;
            for size in &photo.sizes {
                match size {
                    enums::PhotoSize::PhotoStrippedSize(s) => {
                        if preview_bytes.is_none() {
                            preview_bytes = expand_stripped_jpeg(&s.bytes);
                        }
                    }
                    enums::PhotoSize::PhotoCachedSize(s) => {
                        if !s.bytes.is_empty() {
                            preview_bytes = Some(SharedBytes::from(s.bytes.clone()));
                        }
                        width = width.max(u32::try_from(s.w).unwrap_or(0));
                        height = height.max(u32::try_from(s.h).unwrap_or(0));
                    }
                    enums::PhotoSize::PhotoSize(s) => {
                        width = width.max(u32::try_from(s.w).unwrap_or(0));
                        height = height.max(u32::try_from(s.h).unwrap_or(0));
                    }
                    enums::PhotoSize::Progressive(s) => {
                        width = width.max(u32::try_from(s.w).unwrap_or(0));
                        height = height.max(u32::try_from(s.h).unwrap_or(0));
                    }
                    enums::PhotoSize::Empty(_) | enums::PhotoSize::PhotoPathSize(_) => {}
                }
            }
            Some(crate::model::PollEmbeddedMedia {
                kind_label: "Photo".to_owned(),
                file_name: None,
                mime_type: Some("image/jpeg".to_owned()),
                preview_bytes,
                width,
                height,
            })
        }
        enums::MessageMedia::Document(d) => {
            let enums::Document::Document(doc) = d.document.as_ref()? else {
                return None;
            };
            let mut file_name = None;
            let mut kind_label = "File".to_owned();
            let mut width = 0u32;
            let mut height = 0u32;
            for attr in &doc.attributes {
                match attr {
                    enums::DocumentAttribute::Filename(f) if !f.file_name.trim().is_empty() => {
                        file_name = Some(f.file_name.clone());
                    }
                    enums::DocumentAttribute::Video(v) => {
                        kind_label = if v.round_message {
                            "Video Note".to_owned()
                        } else {
                            "Video".to_owned()
                        };
                        width = u32::try_from(v.w).unwrap_or(0);
                        height = u32::try_from(v.h).unwrap_or(0);
                    }
                    enums::DocumentAttribute::Audio(a) => {
                        kind_label = if a.voice {
                            "Voice".to_owned()
                        } else {
                            "Audio".to_owned()
                        };
                    }
                    enums::DocumentAttribute::Sticker(_) => {
                        "Sticker".clone_into(&mut kind_label);
                    }
                    enums::DocumentAttribute::Animated(_) => {
                        "GIF".clone_into(&mut kind_label);
                    }
                    enums::DocumentAttribute::ImageSize(sz) => {
                        width = width.max(u32::try_from(sz.w).unwrap_or(0));
                        height = height.max(u32::try_from(sz.h).unwrap_or(0));
                    }
                    _ => {}
                }
            }
            let preview_bytes = doc.thumbs.as_deref().and_then(|thumbs| {
                thumbs.iter().find_map(|thumb| match thumb {
                    enums::PhotoSize::PhotoCachedSize(s) if !s.bytes.is_empty() => {
                        Some(SharedBytes::from(s.bytes.clone()))
                    }
                    enums::PhotoSize::PhotoStrippedSize(s) => expand_stripped_jpeg(&s.bytes),
                    _ => None,
                })
            });
            Some(crate::model::PollEmbeddedMedia {
                kind_label,
                file_name,
                mime_type: (!doc.mime_type.is_empty()).then(|| doc.mime_type.clone()),
                preview_bytes,
                width,
                height,
            })
        }
        enums::MessageMedia::Geo(_) | enums::MessageMedia::Venue(_) => {
            Some(crate::model::PollEmbeddedMedia {
                kind_label: "Location".to_owned(),
                file_name: None,
                mime_type: None,
                preview_bytes: None,
                width: 0,
                height: 0,
            })
        }
        enums::MessageMedia::Contact(c) => Some(crate::model::PollEmbeddedMedia {
            kind_label: format!("Contact: {} {}", c.first_name, c.last_name)
                .trim()
                .to_owned(),
            file_name: None,
            mime_type: None,
            preview_bytes: None,
            width: 0,
            height: 0,
        }),
        _ => None,
    }
}

/// Converts a TL `MessageMediaPoll` (or poll + results pair) into a [`MessageAttachment::Poll`].
#[must_use]
pub fn build_poll_attachment(
    poll: &types::Poll,
    results: &types::PollResults,
    attached_media: Option<crate::model::PollEmbeddedMedia>,
) -> MessageAttachment {
    let voters_list = results.results.as_deref().unwrap_or(&[]);
    let question_entities = parse_entities(&poll.question.text, &poll.question.entities);
    let options = poll
        .answers
        .iter()
        .filter_map(|ans| match ans {
            enums::PollAnswer::PollAnswer(a) => {
                let tally = voters_list.iter().find(|v| v.option == a.option);
                let entities = parse_entities(&a.text.text, &a.text.entities);
                let media = a.media.as_ref().and_then(extract_poll_embedded_media);
                Some(PollOptionView {
                    text: a.text.text.clone(),
                    entities,
                    option: a.option.clone(),
                    voters: tally.and_then(|v| v.voters),
                    chosen: tally.is_some_and(|v| v.chosen),
                    correct: tally.is_some_and(|v| v.correct),
                    media,
                })
            }
            enums::PollAnswer::InputPollAnswer(_) => None,
        })
        .collect();
    let solution = results.solution.clone().filter(|s| !s.is_empty());
    let solution_entities = solution
        .as_deref()
        .zip(results.solution_entities.as_deref())
        .map_or_else(Vec::new, |(text, ents)| parse_entities(text, ents));
    let solution_media = results
        .solution_media
        .as_deref()
        .and_then(extract_poll_embedded_media);
    MessageAttachment::Poll {
        poll_id: poll.id,
        question: poll.question.text.clone(),
        question_entities,
        options,
        total_voters: results.total_voters.unwrap_or(0),
        closed: poll.closed,
        public_voters: poll.public_voters,
        quiz: poll.quiz,
        multiple_choice: poll.multiple_choice,
        revoting_disabled: poll.revoting_disabled,
        hide_results_until_close: poll.hide_results_until_close,
        open_answers: poll.open_answers,
        creator: poll.creator,
        poll_hash: poll.hash,
        solution,
        solution_entities,
        attached_media: attached_media.map(Box::new),
        solution_media: solution_media.map(Box::new),
    }
}

fn extract_poll_attachment(media: &types::MessageMediaPoll) -> MessageAttachment {
    let attached_media = media
        .attached_media
        .as_deref()
        .and_then(extract_poll_embedded_media);
    build_poll_attachment(&media.poll, &media.results, attached_media)
}

fn extract_checklist_attachment(
    media: &types::MessageMediaToDo,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
) -> MessageAttachment {
    let completions = media.completions.as_deref().unwrap_or(&[]);
    let items = media
        .todo
        .list
        .iter()
        .map(|item| {
            let completion = completions.iter().find(|c| c.id == item.id);
            crate::ChecklistItemView {
                id: item.id,
                title: item.title.text.clone(),
                completed: completion.is_some(),
                completed_by: completion.map(|c| peer_to_chat_id(&c.completed_by)),
                completed_by_name: completion
                    .map(|c| peer_display_name(users, chats, &c.completed_by))
                    .filter(|name| !name.is_empty()),
                completed_date: completion.map(|c| c.date),
            }
        })
        .collect();
    MessageAttachment::Checklist {
        title: media.todo.title.text.clone(),
        items,
        others_can_append: media.todo.others_can_append,
        others_can_complete: media.todo.others_can_complete,
    }
}

fn extract_document_media(
    chat: ChatId,
    message_id: i64,
    media: &types::MessageMediaDocument,
) -> (
    Option<MessageAttachment>,
    Option<DownloadTarget>,
    Option<DownloadTarget>,
) {
    let Some(enums::Document::Document(doc)) = media.document.as_ref() else {
        let card = if media.ttl_seconds.is_some() {
            MessageAttachment::InfoCard {
                badge: "MEDIA".to_owned(),
                title: "Self-destructing media".to_owned(),
                subtitle: "Expired".to_owned(),
            }
        } else {
            MessageAttachment::InfoCard {
                badge: "MEDIA".to_owned(),
                title: "Attachment unavailable".to_owned(),
                subtitle: String::new(),
            }
        };
        return (Some(card), None, None);
    };
    let mut file_name = String::new();
    let mut voice_info: Option<(i32, Vec<f32>)> = None;
    let mut audio_info = None;
    let mut video_info: Option<(i32, i32, i32, bool)> = None;
    let mut sticker_alt: Option<String> = None;
    let mut animated = false;
    for attr in &doc.attributes {
        match attr {
            enums::DocumentAttribute::Filename(f) => {
                file_name.clone_from(&f.file_name);
            }
            enums::DocumentAttribute::Audio(a) if a.voice || media.voice => {
                let bars = a
                    .waveform
                    .as_deref()
                    .map_or_else(|| vec![0.2; 32], |raw| extract_waveform_bars(raw, 32));
                voice_info = Some((a.duration, bars));
            }
            enums::DocumentAttribute::Audio(a) => {
                audio_info = Some(a.as_ref());
            }
            enums::DocumentAttribute::Video(v) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "video duration in seconds fits cleanly in i32"
                )]
                let dur = v.duration.max(0.0).round() as i32;
                video_info = Some((dur, v.w, v.h, v.round_message || media.round));
            }
            enums::DocumentAttribute::Sticker(s) => {
                sticker_alt = Some(s.alt.clone());
            }
            enums::DocumentAttribute::Animated(_) => {
                animated = true;
            }
            _ => {}
        }
    }
    let cover_source = match media.video_cover.as_ref() {
        Some(enums::Photo::Photo(photo)) => {
            let (preview, dl, _, _) = photo_source(chat, message_id, photo);
            (preview, dl)
        }
        _ => (None, None),
    };
    let thumb_bytes = doc
        .thumbs
        .as_deref()
        .and_then(inline_photo_preview)
        .or(cover_source.0);
    let doc_thumb_dl = cover_source.1.or_else(|| {
        doc.thumbs
            .as_deref()
            .and_then(pick_doc_thumb_size)
            .map(|thumb_size| DownloadTarget::CloudDocumentThumb {
                chat,
                message_id,
                doc_id: doc.id,
                access_hash: doc.access_hash,
                file_reference: doc.file_reference.clone(),
                thumb_size,
                dc_id: doc.dc_id as i16,
            })
    });
    if let Some((duration_secs, waveform)) = voice_info {
        let attachment = MessageAttachment::VoiceNote {
            duration_secs,
            waveform,
            playing: false,
            progress: 0.0,
            ogg_bytes: None,
        };
        let download = Some(DownloadTarget::CloudDocument {
            alternatives: Default::default(),
            chat,
            message_id,
            doc_id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            dc_id: doc.dc_id as i16,
            kind: CloudDocKind::Voice,
            file_name: if file_name.is_empty() {
                "voice.ogg".to_owned()
            } else {
                file_name
            },
            mime_type: doc.mime_type.clone(),
        });
        return (Some(attachment), download, None);
    }
    if let Some(alt) = sticker_alt {
        let is_tgs = doc.mime_type == "application/x-tgsticker";
        let is_webm = doc.mime_type == "video/webm";
        let is_animated_sticker = animated || is_tgs || is_webm;
        let is_static_image =
            !is_animated_sticker && (doc.mime_type == "image/webp" || doc.mime_type == "image/png");
        let auto_dl = if (is_static_image || is_tgs || is_webm) && doc.size <= 512 * 1024 {
            Some(DownloadTarget::CloudDocument {
                alternatives: Default::default(),
                chat,
                message_id,
                doc_id: doc.id,
                access_hash: doc.access_hash,
                file_reference: doc.file_reference.clone(),
                dc_id: doc.dc_id as i16,
                kind: CloudDocKind::Sticker,
                file_name: if file_name.is_empty() {
                    if is_tgs {
                        "sticker.tgs".to_owned()
                    } else if is_webm {
                        "sticker.webm".to_owned()
                    } else {
                        "sticker.webp".to_owned()
                    }
                } else {
                    file_name
                },
                mime_type: doc.mime_type.clone(),
            })
        } else {
            doc_thumb_dl
        };
        return (
            Some(MessageAttachment::Sticker {
                alt,
                animated: is_animated_sticker,
                bytes: thumb_bytes,
            }),
            auto_dl,
            None,
        );
    }
    // Telegram also sends animation documents with ImageSize and no Video attribute.
    let image_gif = doc.mime_type.eq_ignore_ascii_case("image/gif");
    if image_gif || (animated && doc.mime_type.eq_ignore_ascii_case("video/mp4")) {
        animated = true;
        video_info.get_or_insert_with(|| {
            let (width, height) = doc
                .attributes
                .iter()
                .find_map(|attr| match attr {
                    enums::DocumentAttribute::ImageSize(size) => Some((size.w, size.h)),
                    _ => None,
                })
                .unwrap_or_default();
            (0, width, height, false)
        });
    }
    if let Some((duration_secs, width, height, is_round)) = video_info {
        let display_name = if file_name.is_empty() {
            if is_round {
                "video_note.mp4".to_owned()
            } else if image_gif {
                "animation.gif".to_owned()
            } else if animated {
                "animation.mp4".to_owned()
            } else {
                "video.mp4".to_owned()
            }
        } else {
            file_name
        };
        let attachment = MessageAttachment::Video {
            file_name: display_name.clone(),
            mime_type: doc.mime_type.clone(),
            duration_secs,
            width,
            height,
            is_gif: animated,
            is_round,
            size_bytes: doc.size,
            thumb_bytes,
            downloaded: false,
            downloading: false,
            spoiler: media.spoiler,
        };
        let deferred = Some(DownloadTarget::CloudDocument {
            alternatives: if animated || is_round {
                Default::default()
            } else {
                crate::VideoAlternatives::from_media(media, doc)
            },
            chat,
            message_id,
            doc_id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            dc_id: doc.dc_id as i16,
            kind: CloudDocKind::Video,
            file_name: display_name,
            mime_type: doc.mime_type.clone(),
        });
        // The client decides whether to fetch the full animation for this connection.
        return (Some(attachment), doc_thumb_dl, deferred);
    }
    if let Some(audio) = audio_info {
        let track =
            crate::track_metadata::TrackMetadata::new(Some(audio), &file_name, &doc.mime_type);
        let fallback_name = if file_name.trim().is_empty() {
            "audio.mp3".to_owned()
        } else {
            file_name
        };
        let attachment = MessageAttachment::Audio {
            title: track.title,
            performer: track.performer,
            mime_type: track.mime_type,
            duration_secs: audio.duration,
            size_bytes: doc.size,
            downloaded: false,
            downloading: false,
        };
        let deferred = Some(DownloadTarget::CloudDocument {
            alternatives: Default::default(),
            chat,
            message_id,
            doc_id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            dc_id: doc.dc_id as i16,
            kind: CloudDocKind::Audio,
            file_name: fallback_name,
            mime_type: doc.mime_type.clone(),
        });
        return (Some(attachment), None, deferred);
    }
    let resolved_name = if file_name.is_empty() {
        "file".to_owned()
    } else {
        file_name
    };
    let attachment = MessageAttachment::Document {
        file_name: resolved_name.clone(),
        mime_type: doc.mime_type.clone(),
        size_bytes: doc.size,
        downloaded: false,
        downloading: false,
    };
    let deferred = (doc.size <= 64 * 1024 * 1024).then(|| DownloadTarget::CloudDocument {
        alternatives: Default::default(),
        chat,
        message_id,
        doc_id: doc.id,
        access_hash: doc.access_hash,
        file_reference: doc.file_reference.clone(),
        dc_id: doc.dc_id as i16,
        kind: CloudDocKind::File,
        file_name: resolved_name,
        mime_type: doc.mime_type.clone(),
    });
    (Some(attachment), None, deferred)
}

pub(crate) fn inline_photo_preview(sizes: &[enums::PhotoSize]) -> Option<SharedBytes> {
    sizes
        .iter()
        .find_map(|size| match size {
            enums::PhotoSize::PhotoCachedSize(c) if !c.bytes.is_empty() => {
                Some(SharedBytes::from(c.bytes.clone()))
            }
            _ => None,
        })
        .or_else(|| {
            sizes.iter().find_map(|size| match size {
                enums::PhotoSize::PhotoStrippedSize(st) => expand_stripped_jpeg(&st.bytes),
                _ => None,
            })
        })
}

fn pick_doc_thumb_size(thumbs: &[enums::PhotoSize]) -> Option<String> {
    let mut fallback: Option<String> = None;
    for thumb in thumbs {
        let size_type = match thumb {
            enums::PhotoSize::PhotoSize(s) if !s.r#type.is_empty() => s.r#type.as_str(),
            enums::PhotoSize::Progressive(s) if !s.r#type.is_empty() => s.r#type.as_str(),
            _ => continue,
        };
        if size_type == "m" {
            return Some(size_type.to_owned());
        }
        if matches!(size_type, "s" | "i" | "j") || fallback.is_none() {
            fallback = Some(size_type.to_owned());
        }
    }
    fallback
}

fn photo_source(
    chat: ChatId,
    message_id: i64,
    photo: &types::Photo,
) -> (Option<SharedBytes>, Option<DownloadTarget>, i32, i32) {
    let preview = inline_photo_preview(&photo.sizes);
    let best = photo
        .sizes
        .iter()
        .filter_map(|size| {
            let (name, w, h, length) = match size {
                enums::PhotoSize::PhotoSize(s) => (&s.r#type, s.w, s.h, Some(s.size)),
                enums::PhotoSize::Progressive(s) => {
                    (&s.r#type, s.w, s.h, s.sizes.iter().copied().max())
                }
                _ => return None,
            };
            let bytes = length
                .filter(|&n| n > 0)
                .and_then(|n| u64::try_from(n).ok());
            (w > 0 && h > 0 && !name.is_empty()).then_some((name, w, h, bytes))
        })
        .max_by_key(|&(_, w, h, _)| i64::from(w) * i64::from(h));
    let Some((kind, w, h, size)) = best else {
        return (preview, None, 0, 0);
    };
    let target = DownloadTarget::CloudPhoto {
        chat,
        message_id,
        photo_id: photo.id,
        access_hash: photo.access_hash,
        file_reference: photo.file_reference.clone(),
        thumb_size: kind.clone(),
        size,
        dc_id: photo.dc_id as i16,
    };
    (preview, Some(target), w, h)
}

// Official Telegram stripped thumbnail JFIF/JPEG header template (SOF0 height=byte[164], width=byte[166]).
const STRIPPED_JPEG_HEADER: [u8; 623] = [
    0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01,
    0x00, 0x01, 0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x28, 0x1c, 0x1e, 0x23, 0x1e, 0x19, 0x28,
    0x23, 0x21, 0x23, 0x2d, 0x2b, 0x28, 0x30, 0x3c, 0x64, 0x41, 0x3c, 0x37, 0x37, 0x3c, 0x7b, 0x58,
    0x5d, 0x49, 0x64, 0x91, 0x80, 0x99, 0x96, 0x8f, 0x80, 0x8c, 0x8a, 0xa0, 0xb4, 0xe6, 0xc3, 0xa0,
    0xaa, 0xda, 0xad, 0x8a, 0x8c, 0xc8, 0xff, 0xcb, 0xda, 0xee, 0xf5, 0xff, 0xff, 0xff, 0x9b, 0xc1,
    0xff, 0xff, 0xff, 0xfa, 0xff, 0xe6, 0xfd, 0xff, 0xf8, 0xff, 0xdb, 0x00, 0x43, 0x01, 0x2b, 0x2d,
    0x2d, 0x3c, 0x35, 0x3c, 0x76, 0x41, 0x41, 0x76, 0xf8, 0xa5, 0x8c, 0xa5, 0xf8, 0xf8, 0xf8, 0xf8,
    0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8,
    0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8,
    0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xf8, 0xff, 0xc0,
    0x00, 0x11, 0x08, 0x00, 0x00, 0x00, 0x00, 0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11,
    0x01, 0xff, 0xc4, 0x00, 0x1f, 0x00, 0x00, 0x01, 0x05, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09,
    0x0a, 0x0b, 0xff, 0xc4, 0x00, 0xb5, 0x10, 0x00, 0x02, 0x01, 0x03, 0x03, 0x02, 0x04, 0x03, 0x05,
    0x05, 0x04, 0x04, 0x00, 0x00, 0x01, 0x7d, 0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21,
    0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23,
    0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17,
    0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a,
    0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a,
    0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a,
    0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
    0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7,
    0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5,
    0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1,
    0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xff, 0xc4, 0x00, 0x1f, 0x01, 0x00, 0x03,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0xff, 0xc4, 0x00, 0xb5, 0x11, 0x00,
    0x02, 0x01, 0x02, 0x04, 0x04, 0x03, 0x04, 0x07, 0x05, 0x04, 0x04, 0x00, 0x01, 0x02, 0x77, 0x00,
    0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13,
    0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15,
    0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26, 0x27,
    0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88,
    0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6,
    0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4,
    0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9,
    0xfa, 0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3f, 0x00,
];

// Howard Hinnant's civil-from-days algorithm returning (year, month, day) in UTC.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

pub(crate) fn chat_protected(chat: ChatId, chats: &HashMap<i64, ChatRecord>) -> bool {
    match chat {
        ChatId::Group(id) | ChatId::Channel(id) => {
            chats.get(&id).is_some_and(|record| record.protected)
        }
        ChatId::Secret(_) => true,
        ChatId::User(_) => false,
    }
}

pub(crate) fn avatar_cache_key(chat: ChatId, photo_id: i64) -> String {
    format!("avatar_{}_{photo_id}", chat.stable_key())
}
