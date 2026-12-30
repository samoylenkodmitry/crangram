//! Watch companion sync protocol, state, and quick-reply settings built on
//! Cranpose's cross-platform `cranpose_services::wearable` link (Apple Watch
//! WatchConnectivity & Wear OS Data Layer).

use crate::{ChatId, SharedBytes};

/// Wearable message path carrying phone-to-watch chat and unread summaries.
pub const WATCH_PATH_SYNC: &str = "/crangram/watch/v1/sync";

/// Wearable message path carrying a watch-to-phone quick reply.
pub const WATCH_PATH_REPLY: &str = "/crangram/watch/v1/reply";

/// Wearable message path carrying a watch-to-phone mark-chat-read action.
pub const WATCH_PATH_MARK_READ: &str = "/crangram/watch/v1/mark_read";

/// Wearable message path asking the phone for a fresh chat snapshot.
pub const WATCH_PATH_REQUEST_SYNC: &str = "/crangram/watch/v1/request_sync";

/// Maximum recent non-archived chats synced to a paired watch at once.
pub const MAX_WATCH_CHATS: usize = 12;

/// Maximum customizable quick-reply presets synced to a paired watch.
pub const MAX_WATCH_QUICK_REPLIES: usize = 8;

/// Maximum UTF-8 bytes per quick-reply preset.
pub const MAX_WATCH_QUICK_REPLY_BYTES: usize = 120;

/// Default quick-reply presets offered on the watch companion.
pub const DEFAULT_WATCH_QUICK_REPLIES: &[&str] =
    &["On my way", "OK 👍", "Call you back", "Thanks!"];

const WIRE_MAGIC: &[u8; 4] = b"CGW1";
const MAX_WIRE_BYTES: usize = 60 * 1024;

/// Whether the phone automatically pushes unread and dialog updates to paired watches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WatchSyncMode {
    /// Push dialog and unread updates to paired watch apps automatically.
    #[default]
    Enabled,
    /// Only sync when requested manually.
    Disabled,
}

/// Whether the host platform exposes a wearable link (Apple Watch / Wear OS).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WatchLinkAvailability {
    /// No paired-device link is available on this platform or build.
    #[default]
    Unavailable,
    /// Platform wearable link is active and ready to discover watches.
    Available,
}

/// Summary of one connected watch or companion device reported by `wearable_peers()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchPeerSummary {
    /// Platform device identifier passed to `send_wearable_message`.
    pub id: String,
    /// Human-readable watch name (e.g. `"Apple Watch"`, `"Pixel Watch 3"`).
    pub name: String,
    /// Whether the CranGram watch companion app is installed on this watch.
    pub has_app: bool,
}

/// Compact chat row synced to the watch companion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchChatSummary {
    /// Target chat identifier.
    pub chat: ChatId,
    /// Display title of the conversation.
    pub title: String,
    /// Short preview of the latest message.
    pub preview: String,
    /// Unread message count for this chat.
    pub unread_count: u32,
    /// Latest message ID for watch mark-as-read actions.
    pub last_message_id: i64,
    /// Whether notifications are muted for this chat.
    pub muted: bool,
    /// Compact formatted time label (e.g. `"14:20"`).
    pub timestamp_label: String,
}

/// Complete snapshot pushed from phone to watch over [`WATCH_PATH_SYNC`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchSyncPayload {
    /// Total unmuted unread badge count across visible chats.
    pub total_unread: u32,
    /// Unix timestamp in seconds when the snapshot was built.
    pub synced_at_secs: i64,
    /// Recent non-archived conversations for quick watch triage.
    pub chats: Vec<WatchChatSummary>,
    /// Quick-reply templates offered when replying from the wrist.
    pub quick_replies: Vec<String>,
}

/// Outbound wearable packet prepared by the client for off-thread delivery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchPushRequest {
    /// Monotonic sequence number used by the UI effect to avoid duplicate sends.
    pub seq: u64,
    /// Target peer IDs to deliver the packet to (`None` broadcasts to every peer with `has_app`).
    pub target_peer: Option<String>,
    /// Encoded [`WatchSyncPayload`] bytes for [`WATCH_PATH_SYNC`].
    pub payload_bytes: SharedBytes,
    /// Number of chats included in this snapshot.
    pub chat_count: usize,
}

/// Decoded watch-to-phone action received via `WearableReceiver`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchCommand {
    /// Send a quick reply text to a chat.
    Reply {
        /// Destination chat.
        chat: ChatId,
        /// Trimmed reply text.
        text: String,
    },
    /// Mark messages up to `max_id` read in `chat`.
    MarkRead {
        /// Target chat.
        chat: ChatId,
        /// Highest read message ID (`0` marks all read).
        max_id: i64,
    },
    /// Watch requests an immediate snapshot refresh.
    RequestSync,
}

/// Snapshot slice exposing watch companion pairing, sync, and quick-reply state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchCompanionState {
    /// Whether the platform provides a wearable companion link.
    pub availability: WatchLinkAvailability,
    /// Automatic background sync policy.
    pub sync_mode: WatchSyncMode,
    /// Connected watch peers discovered via `cranpose_services::wearable_peers`.
    pub peers: Vec<WatchPeerSummary>,
    /// Quick-reply presets pushed to the watch.
    pub quick_replies: Vec<String>,
    /// Most recent snapshot built for preview and watch delivery.
    pub latest_snapshot: WatchSyncPayload,
    /// Pending off-thread push awaiting delivery by `WatchCompanionEffects`.
    pub pending_push: Option<WatchPushRequest>,
    /// Unix timestamp in seconds of the last successful push.
    pub last_sync_secs: Option<i64>,
    /// Short summary of the most recent action handled from a watch.
    pub last_received_action: Option<String>,
    /// Status banner for watch settings UI.
    pub status_message: Option<String>,
    /// Latest wearable transport error, if any.
    pub error: Option<String>,
}

impl Default for WatchCompanionState {
    fn default() -> Self {
        Self {
            availability: WatchLinkAvailability::Unavailable,
            sync_mode: WatchSyncMode::Enabled,
            peers: Vec::new(),
            quick_replies: default_quick_replies(),
            latest_snapshot: WatchSyncPayload::default(),
            pending_push: None,
            last_sync_secs: None,
            last_received_action: None,
            status_message: None,
            error: None,
        }
    }
}

/// Returns the default set of watch quick-reply templates.
#[must_use]
pub fn default_quick_replies() -> Vec<String> {
    DEFAULT_WATCH_QUICK_REPLIES
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

/// Sanitizes, deduplicates, and bounds user-edited watch quick-reply templates.
#[must_use]
pub fn sanitize_quick_replies(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for raw in items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let clipped = truncate_utf8(trimmed, MAX_WATCH_QUICK_REPLY_BYTES);
        if !out.iter().any(|existing| existing == clipped) {
            out.push(clipped.to_owned());
        }
        if out.len() >= MAX_WATCH_QUICK_REPLIES {
            break;
        }
    }
    if out.is_empty() {
        default_quick_replies()
    } else {
        out
    }
}

/// Encodes a [`WatchSyncPayload`] into a compact length-prefixed binary packet
/// for delivery over [`WATCH_PATH_SYNC`].
#[must_use]
pub fn encode_watch_sync(payload: &WatchSyncPayload) -> Vec<u8> {
    let mut out = Vec::with_capacity(512);
    out.extend_from_slice(WIRE_MAGIC);
    out.push(1); // kind: sync
    out.extend_from_slice(&payload.total_unread.to_le_bytes());
    out.extend_from_slice(&payload.synced_at_secs.to_le_bytes());

    let chat_count = payload.chats.len().min(MAX_WATCH_CHATS);
    out.push(chat_count as u8);
    for chat in payload.chats.iter().take(chat_count) {
        encode_chat_id(&mut out, chat.chat);
        write_str(&mut out, truncate_utf8(&chat.title, 96));
        write_str(&mut out, truncate_utf8(&chat.preview, 180));
        out.extend_from_slice(&chat.unread_count.to_le_bytes());
        out.extend_from_slice(&chat.last_message_id.to_le_bytes());
        out.push(u8::from(chat.muted));
        write_str(&mut out, truncate_utf8(&chat.timestamp_label, 32));
    }

    let reply_count = payload.quick_replies.len().min(MAX_WATCH_QUICK_REPLIES);
    out.push(reply_count as u8);
    for reply in payload.quick_replies.iter().take(reply_count) {
        write_str(&mut out, truncate_utf8(reply, MAX_WATCH_QUICK_REPLY_BYTES));
    }
    out
}

/// Decodes a [`WatchSyncPayload`] received on [`WATCH_PATH_SYNC`].
pub fn decode_watch_sync(bytes: &[u8]) -> Result<WatchSyncPayload, &'static str> {
    if bytes.len() > MAX_WIRE_BYTES {
        return Err("watch sync packet exceeds size limit");
    }
    let mut reader = WireReader::new(bytes);
    reader.expect_magic()?;
    let kind = reader.read_u8()?;
    if kind != 1 {
        return Err("unexpected watch sync packet kind");
    }
    let total_unread = reader.read_u32()?;
    let synced_at_secs = reader.read_i64()?;
    let chat_count = usize::from(reader.read_u8()?);
    if chat_count > MAX_WATCH_CHATS {
        return Err("watch sync chat count exceeds limit");
    }
    let mut chats = Vec::with_capacity(chat_count);
    for _ in 0..chat_count {
        let chat = reader.read_chat_id()?;
        let title = reader.read_string()?;
        let preview = reader.read_string()?;
        let unread_count = reader.read_u32()?;
        let last_message_id = reader.read_i64()?;
        let muted = reader.read_u8()? != 0;
        let timestamp_label = reader.read_string()?;
        chats.push(WatchChatSummary {
            chat,
            title,
            preview,
            unread_count,
            last_message_id,
            muted,
            timestamp_label,
        });
    }
    let reply_count = usize::from(reader.read_u8()?);
    if reply_count > MAX_WATCH_QUICK_REPLIES {
        return Err("watch quick reply count exceeds limit");
    }
    let mut quick_replies = Vec::with_capacity(reply_count);
    for _ in 0..reply_count {
        quick_replies.push(reader.read_string()?);
    }
    Ok(WatchSyncPayload {
        total_unread,
        synced_at_secs,
        chats,
        quick_replies,
    })
}

/// Encodes a watch-to-phone quick reply for delivery over [`WATCH_PATH_REPLY`].
#[must_use]
pub fn encode_watch_reply(chat: ChatId, text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(WIRE_MAGIC);
    out.push(2); // kind: reply
    encode_chat_id(&mut out, chat);
    write_str(&mut out, truncate_utf8(text.trim(), 512));
    out
}

/// Encodes a watch-to-phone mark-read action for delivery over [`WATCH_PATH_MARK_READ`].
#[must_use]
pub fn encode_watch_mark_read(chat: ChatId, max_id: i64) -> Vec<u8> {
    let mut out = Vec::with_capacity(24);
    out.extend_from_slice(WIRE_MAGIC);
    out.push(3); // kind: mark_read
    encode_chat_id(&mut out, chat);
    out.extend_from_slice(&max_id.to_le_bytes());
    out
}

/// Decodes a watch-to-phone command arriving on `path` with `data`.
pub fn decode_watch_command(path: &str, data: &[u8]) -> Result<WatchCommand, &'static str> {
    if data.len() > MAX_WIRE_BYTES {
        return Err("watch command exceeds size limit");
    }
    match path {
        WATCH_PATH_REQUEST_SYNC => Ok(WatchCommand::RequestSync),
        WATCH_PATH_REPLY => {
            let mut reader = WireReader::new(data);
            reader.expect_magic()?;
            if reader.read_u8()? != 2 {
                return Err("unexpected watch reply packet kind");
            }
            let chat = reader.read_chat_id()?;
            let text = reader.read_string()?.trim().to_owned();
            if text.is_empty() {
                return Err("empty watch quick reply");
            }
            Ok(WatchCommand::Reply { chat, text })
        }
        WATCH_PATH_MARK_READ => {
            let mut reader = WireReader::new(data);
            reader.expect_magic()?;
            if reader.read_u8()? != 3 {
                return Err("unexpected watch mark-read packet kind");
            }
            let chat = reader.read_chat_id()?;
            let max_id = reader.read_i64()?;
            Ok(WatchCommand::MarkRead { chat, max_id })
        }
        _ => Err("unknown watch companion path"),
    }
}

fn encode_chat_id(out: &mut Vec<u8>, chat: ChatId) {
    match chat {
        ChatId::User(id) => {
            out.push(0);
            out.extend_from_slice(&id.to_le_bytes());
        }
        ChatId::Group(id) => {
            out.push(1);
            out.extend_from_slice(&id.to_le_bytes());
        }
        ChatId::Channel(id) => {
            out.push(2);
            out.extend_from_slice(&id.to_le_bytes());
        }
        ChatId::Secret(id) => {
            out.push(3);
            out.extend_from_slice(&i64::from(id).to_le_bytes());
        }
    }
}

fn write_str(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    let len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&bytes[..usize::from(len)]);
}

fn truncate_utf8(input: &str, max_bytes: usize) -> &str {
    if input.len() <= max_bytes {
        return input;
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    &input[..end]
}

struct WireReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], &'static str> {
        let end = self.pos.checked_add(n).ok_or("watch wire overflow")?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or("truncated watch packet")?;
        self.pos = end;
        Ok(slice)
    }

    fn expect_magic(&mut self) -> Result<(), &'static str> {
        if self.take(4)? == WIRE_MAGIC {
            Ok(())
        } else {
            Err("invalid watch packet magic")
        }
    }

    fn read_u8(&mut self) -> Result<u8, &'static str> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, &'static str> {
        let mut buf = [0u8; 2];
        buf.copy_from_slice(self.take(2)?);
        Ok(u16::from_le_bytes(buf))
    }

    fn read_u32(&mut self) -> Result<u32, &'static str> {
        let mut buf = [0u8; 4];
        buf.copy_from_slice(self.take(4)?);
        Ok(u32::from_le_bytes(buf))
    }

    fn read_i64(&mut self) -> Result<i64, &'static str> {
        let mut buf = [0u8; 8];
        buf.copy_from_slice(self.take(8)?);
        Ok(i64::from_le_bytes(buf))
    }

    fn read_string(&mut self) -> Result<String, &'static str> {
        let len = usize::from(self.read_u16()?);
        let raw = self.take(len)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| "invalid UTF-8 in watch packet")
    }

    fn read_chat_id(&mut self) -> Result<ChatId, &'static str> {
        let tag = self.read_u8()?;
        let raw = self.read_i64()?;
        match tag {
            0 => Ok(ChatId::User(raw)),
            1 => Ok(ChatId::Group(raw)),
            2 => Ok(ChatId::Channel(raw)),
            3 => i32::try_from(raw)
                .map(ChatId::Secret)
                .map_err(|_| "invalid secret chat ID in watch packet"),
            _ => Err("unknown chat ID tag in watch packet"),
        }
    }
}
