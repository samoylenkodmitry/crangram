//! Layer 237 TL update conversion, UTF-16 entity mapping, sync state, and base64url encoding.

use core::net::{IpAddr, SocketAddr};
use std::collections::HashMap;

use crangram_mtproto::{DcId, Environment};
use crangram_tl::api::{enums, types};
use crangram_voip::{
    audio::extract_waveform_bars,
    protocol::{CallEndReason, CallEndpoint, EndpointKind},
};

use crate::{
    media::DownloadTarget,
    model::{
        AccountProfile, ChatId, ChatMessage, ContactSummary, DeliveryState, DialogSummary,
        FolderTab, MessageAttachment, MessageReaction, TextSpan, TextStyleKind,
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
    /// Phone number if visible.
    pub phone: Option<String>,
    /// Whether the user is currently online.
    pub online: bool,
    /// Whether this record describes the logged-in user.
    pub is_self: bool,
    /// Whether the user is a bot.
    pub is_bot: bool,
}

impl UserRecord {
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

/// Extracts a [`UserRecord`] from a TL `User`.
#[must_use]
pub fn extract_user_record(user: &enums::User) -> Option<UserRecord> {
    let enums::User::User(u) = user else {
        return None;
    };
    let online = matches!(u.status, Some(enums::UserStatus::Online(_)));
    Some(UserRecord {
        id: u.id,
        access_hash: u.access_hash.unwrap_or(0),
        first_name: u.first_name.clone().unwrap_or_default(),
        last_name: u.last_name.clone().unwrap_or_default(),
        username: u.username.clone(),
        phone: u.phone.clone(),
        online,
        is_self: u.self_,
        is_bot: u.bot,
    })
}

/// Extracts a [`ChatRecord`] from a TL `Chat` or `Channel`.
#[must_use]
pub fn extract_chat_record(chat: &enums::Chat) -> Option<ChatRecord> {
    match chat {
        enums::Chat::Chat(c) => Some(ChatRecord {
            id: c.id,
            access_hash: 0,
            title: c.title.clone(),
            username: None,
            is_channel: false,
        }),
        enums::Chat::Channel(c) => Some(ChatRecord {
            id: c.id,
            access_hash: c.access_hash.unwrap_or(0),
            title: c.title.clone(),
            username: c.username.clone(),
            is_channel: true,
        }),
        enums::Chat::Forbidden(c) => Some(ChatRecord {
            id: c.id,
            access_hash: 0,
            title: c.title.clone(),
            username: None,
            is_channel: false,
        }),
        enums::Chat::ChannelForbidden(c) => Some(ChatRecord {
            id: c.id,
            access_hash: c.access_hash,
            title: c.title.clone(),
            username: None,
            is_channel: true,
        }),
        enums::Chat::Empty(_) | enums::Chat::CommunityForbidden(_) | enums::Chat::Community(_) => {
            None
        }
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
#[must_use]
pub fn extract_account_profile(
    self_user: Option<&UserRecord>,
    fallback_user_id: i64,
    dc_id: DcId,
    env: Environment,
    push_status: String,
    cached_blobs: usize,
    secret_chat_count: usize,
) -> AccountProfile {
    let environment = match env {
        Environment::Production => "Production".to_owned(),
        Environment::Test => "Test".to_owned(),
    };
    if let Some(user) = self_user {
        AccountProfile {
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
            title: f.title.text.clone(),
            unread_count: 0,
        }),
        enums::DialogFilter::Chatlist(f) => Some(FolderTab {
            id: f.id,
            title: f.title.text.clone(),
            unread_count: 0,
        }),
        enums::DialogFilter::Default(_) => Some(FolderTab {
            id: 0,
            title: "All Chats".to_owned(),
            unread_count: 0,
        }),
    }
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
            enums::MessageEntity::Hashtag(e) => (e.offset, e.length, TextStyleKind::Hashtag),
            enums::MessageEntity::Blockquote(e) => (e.offset, e.length, TextStyleKind::Blockquote),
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
    let title = peer_display_name(users, chats, &d.peer);
    let (username, online, supports_calls, access_hash) = match &d.peer {
        enums::Peer::User(u) => users.get(&u.user_id).map_or((None, false, false, 0), |r| {
            (
                r.username.clone(),
                r.online,
                !r.is_bot && !r.is_self,
                r.access_hash,
            )
        }),
        enums::Peer::Chat(_) => (None, false, false, 0),
        enums::Peer::Channel(c) => chats
            .get(&c.channel_id)
            .map_or((None, false, false, 0), |r| {
                (r.username.clone(), false, false, r.access_hash)
            }),
    };
    let (preview, last_date) = top_message.map_or_else(
        || (String::new(), 0),
        |msg| (message_preview(msg), msg.date),
    );
    let time_label = format_time_label(last_date, now_secs);
    let avatar_color = (id.stable_key().unsigned_abs() % 8) as u8;
    let muted = d
        .notify_settings
        .mute_until
        .is_some_and(|until| until > now_secs);

    Some(DialogSummary {
        id,
        title,
        username,
        preview,
        time_label,
        last_date,
        unread_count: u32::try_from(d.unread_count.max(0)).unwrap_or(0),
        pinned: d.pinned,
        muted,
        online,
        activity_label: None,
        is_secret: false,
        secret_status: None,
        avatar_color,
        avatar_bytes: None,
        folder_id: d.folder_id.unwrap_or(0),
        supports_calls,
        access_hash,
    })
}

/// Converts a TL `Message` into `(chat_id, ChatMessage, optional_download_target)`.
#[must_use]
pub fn extract_chat_message(
    msg: &enums::Message,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
    now_secs: i32,
) -> Option<(ChatId, ChatMessage, Option<DownloadTarget>)> {
    match msg {
        enums::Message::Message(m) => {
            let chat = peer_to_chat_id(&m.peer_id);
            let sender_name = m.from_id.as_ref().map_or_else(
                || peer_display_name(users, chats, &m.peer_id),
                |peer| peer_display_name(users, chats, peer),
            );
            let entities = m
                .entities
                .as_deref()
                .map_or_else(Vec::new, |list| parse_entities(&m.message, list));
            let (attachment, download) = m.media.as_ref().map_or((None, None), |media| {
                extract_media(chat, i64::from(m.id), media)
            });
            let reactions = m
                .reactions
                .as_ref()
                .map_or_else(Vec::new, extract_reactions);
            let forwarded_from = m.fwd_from.as_ref().and_then(|fwd| {
                fwd.from_name.clone().or_else(|| {
                    fwd.from_id
                        .as_ref()
                        .map(|peer| peer_display_name(users, chats, peer))
                })
            });
            let reply_to_id = m.reply_to.as_ref().and_then(|reply| match reply {
                enums::MessageReplyHeader::MessageReplyHeader(h) => {
                    h.reply_to_msg_id.map(i64::from)
                }
                enums::MessageReplyHeader::MessageReplyStoryHeader(_) => None,
            });
            let delivery = if m.out {
                DeliveryState::Sent
            } else {
                DeliveryState::Read
            };
            let chat_msg = ChatMessage {
                id: i64::from(m.id),
                sender_name,
                outgoing: m.out,
                text: m.message.clone(),
                entities,
                date: m.date,
                time_label: format_time_label(m.date, now_secs),
                edited: m.edit_date.is_some(),
                pinned: m.pinned,
                forwarded_from,
                reply_to_id,
                reply_preview: None,
                delivery,
                reactions,
                attachment,
                ttl_seconds: m.ttl_period.unwrap_or(0),
                ttl_remaining_secs: None,
                is_service: false,
            };
            Some((chat, chat_msg, download))
        }
        enums::Message::Service(s) => {
            let chat = peer_to_chat_id(&s.peer_id);
            let sender_name = s
                .from_id
                .as_ref()
                .map_or_else(String::new, |peer| peer_display_name(users, chats, peer));
            let chat_msg = ChatMessage {
                id: i64::from(s.id),
                sender_name,
                outgoing: s.out,
                text: "Service message".to_owned(),
                entities: Vec::new(),
                date: s.date,
                time_label: format_time_label(s.date, now_secs),
                edited: false,
                pinned: false,
                forwarded_from: None,
                reply_to_id: None,
                reply_preview: None,
                delivery: DeliveryState::Read,
                reactions: Vec::new(),
                attachment: None,
                ttl_seconds: 0,
                ttl_remaining_secs: None,
                is_service: true,
            };
            Some((chat, chat_msg, None))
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
    if !msg.text.is_empty() {
        return msg.text.lines().next().unwrap_or_default().to_owned();
    }
    match &msg.attachment {
        Some(MessageAttachment::Photo { caption, .. }) => {
            if caption.is_empty() {
                "Photo".to_owned()
            } else {
                caption.clone()
            }
        }
        Some(MessageAttachment::VoiceNote { .. }) => "Voice message".to_owned(),
        Some(MessageAttachment::Document { file_name, .. }) => file_name.clone(),
        Some(MessageAttachment::Sticker { alt, .. }) => format!("{alt} Sticker"),
        Some(MessageAttachment::GeoPoint { .. }) => "Location".to_owned(),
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

fn extract_reactions(reactions: &types::MessageReactions) -> Vec<MessageReaction> {
    let mut out = Vec::with_capacity(reactions.results.len());
    for item in &reactions.results {
        if let enums::Reaction::Emoji(e) = &item.reaction {
            out.push(MessageReaction {
                emoji: e.emoticon.clone(),
                count: u32::try_from(item.count.max(0)).unwrap_or(0),
                chosen: item.chosen_order.is_some(),
            });
        }
    }
    out
}

fn extract_media(
    chat: ChatId,
    message_id: i64,
    media: &enums::MessageMedia,
) -> (Option<MessageAttachment>, Option<DownloadTarget>) {
    match media {
        enums::MessageMedia::Photo(p) => {
            let Some(enums::Photo::Photo(photo)) = p.photo.as_ref() else {
                return (None, None);
            };
            let (thumb_size, width, height) = pick_photo_size(&photo.sizes);
            let attachment = MessageAttachment::Photo {
                bytes: None,
                width,
                height,
                caption: String::new(),
            };
            let download = Some(DownloadTarget::CloudPhoto {
                chat,
                message_id,
                photo_id: photo.id,
                access_hash: photo.access_hash,
                file_reference: photo.file_reference.clone(),
                thumb_size,
                dc_id: photo.dc_id as i16,
            });
            (Some(attachment), download)
        }
        enums::MessageMedia::Document(d) => extract_document_media(chat, message_id, d),
        enums::MessageMedia::Geo(g) => match &g.geo {
            enums::GeoPoint::GeoPoint(pt) => (
                Some(MessageAttachment::GeoPoint {
                    lat: pt.lat,
                    lon: pt.long,
                }),
                None,
            ),
            enums::GeoPoint::Empty(_) => (None, None),
        },
        _ => (None, None),
    }
}

fn extract_document_media(
    chat: ChatId,
    message_id: i64,
    media: &types::MessageMediaDocument,
) -> (Option<MessageAttachment>, Option<DownloadTarget>) {
    let Some(enums::Document::Document(doc)) = media.document.as_ref() else {
        return (None, None);
    };
    let mut file_name = "file".to_owned();
    let mut voice_info: Option<(i32, Vec<f32>)> = None;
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
            enums::DocumentAttribute::Sticker(s) => {
                sticker_alt = Some(s.alt.clone());
            }
            enums::DocumentAttribute::Animated(_) => {
                animated = true;
            }
            _ => {}
        }
    }
    if let Some((duration_secs, waveform)) = voice_info {
        let attachment = MessageAttachment::VoiceNote {
            duration_secs,
            waveform,
            playing: false,
            progress: 0.0,
            ogg_bytes: None,
        };
        let download = Some(DownloadTarget::CloudDocument {
            chat,
            message_id,
            doc_id: doc.id,
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
            dc_id: doc.dc_id as i16,
            is_voice: true,
            file_name,
            mime_type: doc.mime_type.clone(),
        });
        return (Some(attachment), download);
    }
    if let Some(alt) = sticker_alt {
        return (Some(MessageAttachment::Sticker { alt, animated }), None);
    }
    let attachment = MessageAttachment::Document {
        file_name: file_name.clone(),
        mime_type: doc.mime_type.clone(),
        size_bytes: doc.size,
        downloaded: false,
    };
    let download = (doc.size <= 16 * 1024 * 1024).then(|| DownloadTarget::CloudDocument {
        chat,
        message_id,
        doc_id: doc.id,
        access_hash: doc.access_hash,
        file_reference: doc.file_reference.clone(),
        dc_id: doc.dc_id as i16,
        is_voice: false,
        file_name,
        mime_type: doc.mime_type.clone(),
    });
    (Some(attachment), download)
}

fn pick_photo_size(sizes: &[enums::PhotoSize]) -> (String, i32, i32) {
    let mut best = ("m".to_owned(), 0, 0);
    for size in sizes {
        match size {
            enums::PhotoSize::PhotoSize(s) if s.r#type == "x" || s.r#type == "m" || best.1 == 0 => {
                best = (s.r#type.clone(), s.w, s.h);
                if s.r#type == "x" {
                    return best;
                }
            }
            enums::PhotoSize::Progressive(s)
                if s.r#type == "x" || s.r#type == "m" || best.1 == 0 =>
            {
                best = (s.r#type.clone(), s.w, s.h);
                if s.r#type == "x" {
                    return best;
                }
            }
            _ => {}
        }
    }
    best
}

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
