//! Telegram maintains a separate schedule and message ID sequence for each cloud chat.

use std::sync::Arc;

use crangram_tl::{TlSerialize, api::enums};
use cranpose_services::unix_time_secs;

use crate::{
    ChatId,
    updates::{attachment_preview, extract_media, peer_to_chat_id},
};

/// Telegram sends messages immediately inside this window.
/// See <https://core.telegram.org/api/scheduled-messages>.
const IMMEDIATE_WINDOW_SECONDS: i64 = 10;
const WHEN_ONLINE: i32 = 0x7fff_fffe;

/// A queue identifier scoped to one chat. This never addresses regular chat history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScheduledId(pub i32);

/// Production intervals for [repeating scheduled messages](https://core.telegram.org/api/scheduled-messages#repeating-scheduled-messages).
/// Telegram measures these in days, even across calendar and time zone changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum ScheduleRepeat {
    /// One day.
    Daily = 1,
    /// Seven days.
    Weekly = 7,
    /// Fourteen days.
    Fortnightly = 14,
    /// Thirty days.
    Monthly = 30,
    /// Ninety-one days.
    Quarterly = 91,
    /// One hundred and eighty-two days.
    HalfYearly = 182,
    /// Three hundred and sixty-five days.
    Yearly = 365,
}

impl ScheduleRepeat {
    /// All supported periods in ascending order.
    pub const ALL: [Self; 7] = [
        Self::Daily,
        Self::Weekly,
        Self::Fortnightly,
        Self::Monthly,
        Self::Quarterly,
        Self::HalfYearly,
        Self::Yearly,
    ];

    /// Accept only intervals that Telegram exposes in its schedule picker.
    #[must_use]
    pub fn from_seconds(seconds: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.seconds() == seconds)
    }

    /// Telegram's schedule_repeat_period field in seconds.
    #[must_use]
    pub const fn seconds(self) -> i32 {
        self as i32 * 24 * 60 * 60
    }
}

/// The time or presence condition reported by Telegram.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScheduleDate {
    /// Unix seconds in UTC.
    At(i32),
    /// Deliver when the recipient comes online.
    WhenOnline,
}

impl ScheduleDate {
    pub(crate) const fn from_wire(at: i32) -> Self {
        if at == WHEN_ONLINE {
            Self::WhenOnline
        } else {
            Self::At(at)
        }
    }

    // The server may process the request after the scheduled time entered its immediate window.
    pub(crate) fn permits_immediate_delivery(self, server_date: i32) -> bool {
        server_date > 0
            && match self {
                Self::At(at) => i64::from(at) - i64::from(server_date) < IMMEDIATE_WINDOW_SECONDS,
                Self::WhenOnline => true,
            }
    }

    /// The MTProto schedule_date field, including Telegram's presence condition.
    #[must_use]
    pub const fn wire_date(self) -> i32 {
        match self {
            Self::At(at) => at,
            Self::WhenOnline => WHEN_ONLINE,
        }
    }
}

/// Checks the protocol range and excludes dates that Telegram treats as immediate.
pub fn scheduled_timestamp(seconds: i64, now: i64) -> Option<i32> {
    let at = i32::try_from(seconds).ok()?;
    (at > 0 && at < WHEN_ONLINE && seconds.saturating_sub(now) >= IMMEDIATE_WINDOW_SECONDS)
        .then_some(at)
}

/// The platform clock in Unix seconds for scheduling.
pub fn schedule_now() -> i64 {
    unix_time_secs().ceil() as i64
}

/// The part of a scheduled item that Telegram can replace without uploading media.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduledField {
    /// A standalone text message.
    Text,
    /// A photo or document caption, which may be empty.
    Caption,
}

/// A local entry whose scheduled edit has no confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduledRecovery {
    /// Telegram still has the original revision.
    Resume(Arc<str>),
    /// Another device changed the scheduled item.
    Changed(Arc<str>),
}

/// The destination and reply shown in the scheduled queue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledContext {
    /// Explicit forum topic. An unthreaded message in a forum belongs to General.
    pub topic_id: Option<i32>,
    /// Safe preview of a selected quote or a description of the reply.
    pub reply: Option<Arc<str>>,
    // Two selected passages can have the same preview but different sources or offsets.
    pub(crate) reply_key: Option<[u8; 32]>,
}

impl ScheduledContext {
    fn decode(message: &enums::Message) -> Self {
        let enums::Message::Message(m) = message else {
            return Self::default();
        };
        let Some(header) = m.reply_to.as_ref() else {
            return Self::default();
        };
        let mut context = Self::default();
        if let enums::MessageReplyHeader::MessageReplyHeader(h) = header {
            if h.forum_topic {
                context.topic_id = Some(crate::forum::topic_of(message));
                // A topic root alone is a destination, not a quoted reply.
                if h.reply_to_top_id.is_none()
                    && h.reply_to_peer_id.is_none()
                    && h.quote_text.is_none()
                    && h.todo_item_id.is_none()
                    && !h.reply_to_scheduled
                {
                    return context;
                }
            }
            context.reply = Some(
                if let Some(text) = h.quote_text.as_deref().filter(|s| !s.is_empty()) {
                    let preview = crate::updates::wire_preview(text, h.quote_entities.as_deref());
                    Arc::from(preview.as_ref())
                } else if h.todo_item_id.is_some() {
                    "Reply to a checklist item".into()
                } else if h.reply_to_scheduled {
                    "Reply to a scheduled message".into()
                } else if h.reply_to_peer_id.is_some() {
                    "Reply to another chat".into()
                } else {
                    "Reply to a message".into()
                },
            );
        } else {
            context.reply = Some("Reply to a story".into());
        }
        context.reply_key = Some(crangram_crypto::sha256(&header.to_bytes()));
        context
    }
}

/// Identifies a specific scheduled message revision without retaining the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduledRevision([u8; 32]);

impl ScheduledRevision {
    fn capture(
        message: &enums::Message,
        context: &ScheduledContext,
        field: ScheduledField,
        no_webpage: bool,
    ) -> Option<Self> {
        use crate::client::{MediaObjectId, media_object_id};
        let enums::Message::Message(m) = message else {
            return None;
        };
        if m.noforwards
            || m.ttl_period.is_some()
            || matches!(&m.media,Some(enums::MessageMedia::Photo(photo)) if photo.ttl_seconds.is_some())
            || matches!(&m.media,Some(enums::MessageMedia::Document(doc)) if doc.ttl_seconds.is_some())
        {
            return None;
        }
        let mut bytes = crate::forum::topic_of(message).to_le_bytes().to_vec();
        bytes.extend_from_slice(&m.date.to_le_bytes());
        bytes.extend([u8::from(m.invert_media), u8::from(no_webpage)]);
        if let Some(period) = m.schedule_repeat_period {
            bytes.extend_from_slice(&period.to_le_bytes());
        }
        if field == ScheduledField::Caption {
            let (kind, id) = match media_object_id(m.media.as_ref())? {
                MediaObjectId::Photo(id) => (b'p', id),
                MediaObjectId::Document(id) => (b'd', id),
                MediaObjectId::WebPagePhoto(_)
                | MediaObjectId::PaidPreview
                | MediaObjectId::PaidAlbum => return None,
            };
            bytes.push(kind);
            bytes.extend_from_slice(&id.to_le_bytes());
        }
        if let Some(key) = context.reply_key {
            bytes.extend_from_slice(&key);
        }
        Some(Self(crangram_crypto::sha256(&bytes)))
    }

    pub(crate) fn identify(self, text: &str, entities: &[crate::TextSpan]) -> [u8; 32] {
        let mut bytes = self.0.to_vec();
        bytes.extend_from_slice(&crate::storage::outbox::fingerprint(text, entities));
        crangram_crypto::sha256(&bytes)
    }
}

/// Editable content. An attachment description must never become the caption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledBody {
    /// Revision eligible for local recovery.
    pub revision: Option<ScheduledRevision>,
    /// Proposed content kept separately from the server text.
    pub recovery: Option<ScheduledRecovery>,
    /// The kind of content.
    pub field: ScheduledField,
    /// The actual message or caption from the server.
    pub text: Arc<str>,
    /// Formatting ranges in UTF-8 bytes.
    pub entities: Arc<[crate::TextSpan]>,
    /// Preserve a suppressed preview when a link survives an edit.
    pub no_webpage: bool,
}

impl ScheduledBody {
    /// A changed caption may be removed. A text message must have content.
    #[must_use]
    pub fn accepts(&self, replacement: &str) -> bool {
        !matches!(self.recovery, Some(ScheduledRecovery::Changed(_)))
            && replacement != self.text.as_ref()
            && (!replacement.trim().is_empty()
                || (self.field == ScheduledField::Caption && replacement.is_empty()))
    }

    fn decode(
        message: &enums::Message,
        context: &ScheduledContext,
        original: &Arc<str>,
    ) -> Option<Self> {
        let enums::Message::Message(m) = message else {
            return None;
        };
        if m.fwd_from.is_some() || m.via_bot_id.is_some() || m.rich_message.is_some() {
            return None;
        }
        let field = match &m.media {
            None | Some(enums::MessageMedia::Empty(_) | enums::MessageMedia::WebPage(_))
                if !m.message.is_empty() =>
            {
                ScheduledField::Text
            }
            Some(enums::MessageMedia::Photo(_) | enums::MessageMedia::Document(_)) => {
                ScheduledField::Caption
            }
            _ => return None,
        };
        let raw = m.entities.as_deref().unwrap_or_default();
        let entities = crate::updates::parse_entities(&m.message, raw);
        // Do not strip unsupported entities on a plain text save.
        if entities.len() != raw.len() {
            return None;
        }
        let no_webpage = field == ScheduledField::Text
            && !matches!(m.media, Some(enums::MessageMedia::WebPage(_)))
            && entities
                .iter()
                .any(|span| matches!(span.kind, crate::TextStyleKind::Link(_)));
        let text = if m.message.is_empty() {
            Arc::from("")
        } else {
            Arc::clone(original)
        };
        Some(Self {
            revision: ScheduledRevision::capture(message, context, field, no_webpage),
            recovery: None,
            field,
            text,
            entities: entities.into(),
            no_webpage,
        })
    }
}

/// A queued text or media preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledMessage {
    /// ID in this chat's schedule.
    pub id: ScheduledId,
    /// Delivery condition.
    pub date: ScheduleDate,
    /// UTC offset at delivery when this device first saw this exact schedule.
    pub original_offset: Option<i32>,
    /// Forum and reply context at the time this row was reviewed.
    pub context: ScheduledContext,
    /// Message text, caption or attachment preview with spoiler text concealed.
    pub text: Arc<str>,
    /// Original editable body. Unsupported attachments have a preview only.
    pub body: Option<ScheduledBody>,
    /// Repeat interval in seconds for a recurring message.
    pub repeat_period: Option<i32>,
    /// Telegram groups album entries under the same identifier.
    pub album_id: Option<i64>,
    /// Preserve the media position when changing the date.
    pub invert_media: bool,
}

impl ScheduledMessage {
    /// The current interval, if Telegram uses a supported fixed period.
    #[must_use]
    pub fn repeat(&self) -> Option<ScheduleRepeat> {
        self.repeat_period.and_then(ScheduleRepeat::from_seconds)
    }

    /// Only single, fixed-time items without an unresolved edit can change their repeat interval.
    #[must_use]
    pub fn can_edit_repeat(&self) -> bool {
        matches!(self.date, ScheduleDate::At(_))
            && self.album_id.is_none()
            && self.body.as_ref().is_some_and(|b| b.recovery.is_none())
            && (self.repeat_period.is_none() || self.repeat().is_some())
    }

    pub(crate) fn from_message(chat: ChatId, message: &enums::Message) -> Option<Self> {
        let enums::Message::Message(m) = message else {
            return None;
        };
        if peer_to_chat_id(&m.peer_id) != chat || m.id <= 0 {
            return None;
        }
        let original: Arc<str> = if !m.message.is_empty() {
            Arc::from(m.message.as_str())
        } else {
            let empty_users = std::collections::HashMap::new();
            let empty_chats = std::collections::HashMap::new();
            let attachment = m.media.as_ref().and_then(|media| {
                extract_media(chat, i64::from(m.id), media, &empty_users, &empty_chats).0
            });
            let preview = attachment_preview(&attachment);
            if preview.is_empty() {
                "Attachment".into()
            } else {
                Arc::from(preview)
            }
        };
        let context = ScheduledContext::decode(message);
        let body = ScheduledBody::decode(message, &context, &original);
        let text = match crate::updates::wire_preview(&m.message, m.entities.as_deref()) {
            std::borrow::Cow::Borrowed(_) => original,
            std::borrow::Cow::Owned(masked) => Arc::from(masked),
        };
        Some(Self {
            id: ScheduledId(m.id),
            date: ScheduleDate::from_wire(m.date),
            original_offset: None,
            body,
            context,
            text,
            repeat_period: m.schedule_repeat_period,
            album_id: m.grouped_id,
            invert_media: m.invert_media,
        })
    }
}

/// A local attachment whose upload stopped before submission to Telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledUpload {
    /// Local request ID. This is never a scheduled message ID.
    pub random_id: i64,
    /// The original topic, if any.
    pub topic_id: Option<i32>,
    /// Original file name from the attachment picker.
    pub file_name: String,
    /// Delivery instant or presence condition from the composer.
    pub date: ScheduleDate,
    /// Interval requested for a recurring delivery.
    pub repeat: Option<ScheduleRepeat>,
}

/// An intent addressed to a specific chat's scheduled messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduledAction {
    /// Open the current queue.
    Open,
    /// Fetch the queue again.
    Refresh,
    /// Dismiss the queue.
    Close,
    /// Continue an interrupted upload. A new time preserves its repeat interval.
    ResumeUpload {
        /// The exact local row shown at the time of selection.
        original: ScheduledUpload,
        /// Optional replacement delivery time in UTC Unix seconds.
        at: Option<i32>,
    },
    /// Remove only the interrupted local upload after confirmation.
    DiscardUpload(ScheduledUpload),
    /// Deliver the reviewed revision now.
    SendNow(ScheduledMessage),
    /// Remove only the reviewed revision from Telegram's queue.
    Delete(ScheduledMessage),
    /// Replace text or a caption only if the original scheduled row is still current.
    Edit {
        /// The exact row shown to the user when editing began.
        original: ScheduledMessage,
        /// The replacement as entered, including any literal markup.
        text: String,
    },
    /// Discard only the unconfirmed local edit on the current row.
    DiscardEdit(ScheduledMessage),
    /// Change only the repeat interval of the selected queued message.
    SetRepeat {
        /// The exact queued message at the start of the change.
        original: ScheduledMessage,
        /// A missing interval keeps the next delivery and stops subsequent deliveries.
        every: Option<ScheduleRepeat>,
    },
    /// Move the reviewed revision to another Unix timestamp.
    Reschedule(ScheduledMessage, i32),
}

/// Progress of the current queue request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutboxStatus {
    /// Loading the authoritative queue.
    Loading,
    /// The queue accepts changes.
    Ready,
    /// A change awaits confirmation.
    Updating(ScheduledId),
    /// Refresh before retrying a failed request.
    Failed(String),
}

/// The visible schedule for a single peer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledOutbox {
    /// Owner of all entries.
    pub chat: ChatId,
    /// Topic root, or every topic when the user opens All messages.
    pub topic_id: Option<i32>,
    /// Current network status.
    pub status: OutboxStatus,
    /// Local interruptions. The server history cannot confirm these uploads.
    pub uploads: Vec<ScheduledUpload>,
    /// A failed local recovery leaves the server history usable.
    pub upload_error: Option<String>,
    /// Earliest delivery first.
    pub messages: Vec<ScheduledMessage>,
}

impl ScheduledOutbox {
    /// Starts a queue for a cloud chat.
    pub fn open(chat: ChatId) -> Option<Self> {
        Self::open_for(chat, None)
    }

    /// Opens one forum topic, including General, or the full chat queue.
    pub fn open_for(chat: ChatId, topic_id: Option<i32>) -> Option<Self> {
        if chat.is_secret()
            || topic_id.is_some_and(|id| id <= 0 || !matches!(chat, ChatId::Channel(_)))
        {
            return None;
        }
        Some(Self {
            chat,
            topic_id,
            status: OutboxStatus::Loading,
            uploads: Vec::new(),
            upload_error: None,
            messages: Vec::new(),
        })
    }

    /// Accepts a full Telegram response. A not-modified response has no usable history.
    pub fn replace_history(&mut self, history: enums::messages::Messages) -> bool {
        let messages = match history {
            enums::messages::Messages::Messages(m) => m.messages,
            enums::messages::Messages::Slice(m) => m.messages,
            enums::messages::Messages::ChannelMessages(m) => m.messages,
            enums::messages::Messages::NotModified(_) => return false,
        };
        self.messages = messages
            .iter()
            .filter(|m| in_topic(self.topic_id, m))
            .filter_map(|m| ScheduledMessage::from_message(self.chat, m))
            .collect();
        self.messages.sort_by_key(|row| row.id);
        self.messages.dedup_by_key(|row| row.id);
        self.sort();
        self.status = OutboxStatus::Ready;
        true
    }

    fn sort(&mut self) {
        self.messages.sort_unstable_by_key(|row| (row.date, row.id));
    }

    /// Applies a push update from any device. Returns whether it concerns this queue.
    pub fn apply_update(&mut self, update: &enums::Update) -> bool {
        match update {
            enums::Update::NewScheduledMessage(u) => {
                let Some(item) = ScheduledMessage::from_message(self.chat, &u.message) else {
                    return false;
                };
                self.messages.retain(|row| row.id != item.id);
                // A replacement can move a queued item to another topic, even during a load.
                if !in_topic(self.topic_id, &u.message) {
                    return true;
                }
                self.messages.push(item);
                self.sort();
            }
            enums::Update::DeleteScheduledMessages(u) if peer_to_chat_id(&u.peer) == self.chat => {
                self.messages.retain(|row| !u.messages.contains(&row.id.0));
            }
            _ => return false,
        }
        true
    }
}

/// Delivery result for a newly scheduled text in the active chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScheduledSend {
    /// No submission in this chat.
    #[default]
    Idle,
    /// Awaiting Telegram.
    Pending,
    /// Telegram accepted the text.
    Confirmed,
    /// Telegram accepted the text after a newer draft or conflict arrived.
    ConfirmedWithNewDraft,
    /// The composer must retain the text.
    Failed,
}

/// Telegram can send a message immediately if its date is too close to server time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleReceipt {
    /// A message entered this chat's queue.
    Queued,
    /// The message reached ordinary history instead.
    Sent,
}

fn in_topic(topic_id: Option<i32>, message: &enums::Message) -> bool {
    topic_id.is_none_or(|id| crate::forum::topic_of(message) == id)
}

/// Identifies the delivery result in the response to a scheduled text RPC.
pub fn schedule_receipt(chat: ChatId, updates: &enums::Updates) -> Option<ScheduleReceipt> {
    receipt_for(chat, None, updates, None)
}

pub(crate) fn receipt_for(
    chat: ChatId,
    topic_id: Option<i32>,
    updates: &enums::Updates,
    expected: Option<(crate::SendDeliveryMode, i64)>,
) -> Option<ScheduleReceipt> {
    use crate::updates::receipts::{has_mappings, receipt_ids};
    let repeat = expected
        .and_then(|(delivery, _)| delivery.repeat())
        .map(crate::ScheduleRepeat::seconds);
    if let enums::Updates::UpdateShortSentMessage(short) = updates {
        return (short.out
            && short.id > 0
            && repeat.is_none()
            && expected.is_none_or(|(mode, _)| {
                mode.schedule_date()
                    .is_some_and(|date| date.permits_immediate_delivery(short.date))
            }))
        .then_some(ScheduleReceipt::Sent);
    }
    let mapped = match expected {
        Some((_, random_id)) if has_mappings(updates) => {
            Some(*receipt_ids(&[random_id], updates)?.first()?)
        }
        _ => None,
    };
    let mut matched = None;
    for (message, receipt) in deliveries(chat, updates) {
        let enums::Message::Message(row) = message else {
            continue;
        };
        if !in_topic(topic_id, message) || mapped.is_some_and(|id| id != row.id) {
            continue;
        }
        if let Some((delivery, _)) = expected {
            match receipt {
                ScheduleReceipt::Queued => {
                    if delivery.schedule_date()?.wire_date() != row.date
                        || row.schedule_repeat_period != repeat
                    {
                        continue;
                    }
                }
                ScheduleReceipt::Sent
                    if repeat.is_some()
                        || !delivery
                            .schedule_date()?
                            .permits_immediate_delivery(row.date) =>
                {
                    continue;
                }
                ScheduleReceipt::Sent => {}
            }
            // Without a mapping, a batch of competing matches cannot identify this send.
            if matched.is_some_and(|previous| previous != (row.id, receipt)) {
                return None;
            }
        } else if receipt == ScheduleReceipt::Queued {
            return Some(receipt);
        }
        matched = Some((row.id, receipt));
    }
    matched.map(|(_, receipt)| receipt)
}

pub(crate) fn deliveries(
    chat: ChatId,
    updates: &enums::Updates,
) -> impl Iterator<Item = (&enums::Message, ScheduleReceipt)> {
    let entries = crate::updates::receipts::items(updates);
    entries.iter().filter_map(move |entry| {
        let (msg, receipt) = match entry {
            enums::Update::NewScheduledMessage(u) => (&u.message, ScheduleReceipt::Queued),
            enums::Update::NewMessage(u) => (&u.message, ScheduleReceipt::Sent),
            enums::Update::NewChannelMessage(u) => (&u.message, ScheduleReceipt::Sent),
            _ => return None,
        };
        let enums::Message::Message(m) = msg else {
            return None;
        };
        (peer_to_chat_id(&m.peer_id) == chat
            && m.id > 0
            && (receipt == ScheduleReceipt::Queued || m.out || m.post))
            .then_some((msg, receipt))
    })
}
