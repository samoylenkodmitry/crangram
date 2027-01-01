//! Pending messages are local user input. Rebuild them with the current
//! account's peers only when the user explicitly chooses Retry.

pub(crate) mod album;
pub(crate) mod document;
pub(crate) mod edits;

use super::{
    AccountKey, ChatId, ClientError, MAX_STORED_BYTES, MAX_STORED_ITEMS, STORE_NAMESPACE,
    SessionRecord, SliceReader, account_blob_key, blob_store, read_entities, remove_and_flush,
    write_and_flush, write_entities, write_opt_i64, write_string,
};
use crate::{
    LinkPreview, NotificationLink, PreviewLayout, PreviewSize, RichText,
    client::DraftTarget,
    notification_link::{MessageScope, Target},
};

// Old records start the preview with 0, 1 or 2. The prefix ensures that
// truncation never silently turns a selected quote into a plain reply.
const QUOTED: u8 = 3;
const CROSS_CHAT: u8 = 4;
// The account, conversation, root and parent already live in the record key
// and header. Only the native reply origin needs its own discriminator.
const ALERT_CHAT: u8 = 5;
const ALERT_TOPIC: u8 = 6;
const ALERT_THREAD: u8 = 7;

#[derive(Clone, Copy)]
pub(crate) struct ExternalPost {
    pub(crate) chat: ChatId,
    pub(crate) id: i32,
}

#[derive(Clone, Copy)]
pub(crate) struct QuoteAnchor {
    pub(crate) external: Option<ExternalPost>,
    offset: i32,
    bytes: usize,
    digest: [u8; 32],
}

impl QuoteAnchor {
    pub(crate) fn capture(quote: &crate::MessageQuote) -> Self {
        Self {
            external: None,
            offset: quote.offset(),
            bytes: quote.text().len(),
            digest: fingerprint(quote.text(), quote.spans()),
        }
    }

    pub(crate) fn cross_chat(selection: &crate::SelectedQuote) -> Self {
        Self {
            external: Some(ExternalPost {
                chat: selection.source,
                id: selection.message_id,
            }),
            ..Self::capture(&selection.excerpt)
        }
    }

    fn write(self, bytes: &mut Vec<u8>, parent: Option<i64>) -> Result<(), ClientError> {
        if parent.is_some() == self.external.is_some() || self.bytes > MAX_STORED_BYTES {
            return Err(ClientError::InvalidState("invalid quoted reply"));
        }
        if let Some(post) = self.external {
            bytes.push(CROSS_CHAT);
            write_peer(bytes, post.chat)?;
            bytes.extend_from_slice(&post.id.to_le_bytes());
        } else {
            bytes.push(QUOTED);
        }
        bytes.extend_from_slice(&self.offset.to_le_bytes());
        let len = u32::try_from(self.bytes)
            .map_err(|_| ClientError::InvalidState("quote exceeds limit"))?;
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&self.digest);
        Ok(())
    }

    fn read(
        input: &mut SliceReader<'_>,
        tag: u8,
        chat: ChatId,
        parent: Option<i64>,
    ) -> Result<Self, ClientError> {
        let invalid = || ClientError::InvalidState("invalid quoted reply");
        let external = if tag == CROSS_CHAT {
            let source = peer(input)?;
            let id = input.i32()?;
            if source == chat || id <= 0 || parent.is_some() {
                return Err(invalid());
            }
            Some(ExternalPost { chat: source, id })
        } else if tag == QUOTED {
            parent.ok_or_else(invalid)?;
            None
        } else {
            return Err(invalid());
        };
        let offset = input.i32()?;
        let bytes = input.u32()? as usize;
        if offset < 0 || bytes == 0 || bytes > MAX_STORED_BYTES {
            return Err(invalid());
        }
        let digest = input.fixed()?;
        Ok(Self {
            external,
            offset,
            bytes,
            digest,
        })
    }

    pub(crate) fn resolve(&self, message: &crate::ChatMessage) -> Option<crate::MessageQuote> {
        crate::MessageQuote::at(message, self.offset, self.bytes)
            .filter(|quote| fingerprint(quote.text(), quote.spans()) == self.digest)
    }
}

pub(crate) fn fingerprint(text: &str, spans: &[crate::TextSpan]) -> [u8; 32] {
    let mut bytes = Vec::new();
    write_string(&mut bytes, text);
    write_entities(&mut bytes, spans);
    crangram_crypto::sha256(&bytes)
}

fn write_preview(bytes: &mut Vec<u8>, preview: &LinkPreview) {
    match preview {
        LinkPreview::Automatic => bytes.push(0),
        LinkPreview::Hidden => bytes.push(1),
        LinkPreview::Selected { url, layout } => {
            bytes.push(2);
            bytes.push(u8::from(layout.above));
            bytes.push(match layout.size {
                PreviewSize::Automatic => 0,
                PreviewSize::Small => 1,
                PreviewSize::Large => 2,
            });
            write_string(bytes, url);
        }
    }
}

fn read_preview(input: &mut SliceReader<'_>, tag: u8) -> Result<LinkPreview, ClientError> {
    Ok(match tag {
        0 => LinkPreview::Automatic,
        1 => LinkPreview::Hidden,
        2 => {
            let above = input.bool_u8()?;
            let size = match input.u8()? {
                0 => PreviewSize::Automatic,
                1 => PreviewSize::Small,
                2 => PreviewSize::Large,
                _ => return Err(ClientError::InvalidState("invalid link preview")),
            };
            LinkPreview::Selected {
                url: input.string()?,
                layout: PreviewLayout { above, size },
            }
        }
        _ => return Err(ClientError::InvalidState("invalid link preview")),
    })
}

pub(crate) struct Options {
    pub(crate) notification: Option<NotificationLink>,
    pub(crate) silent: bool,
    pub(crate) effect: Option<i64>,
    pub(crate) send_as: Option<ChatId>,
    pub(crate) preview: LinkPreview,
    pub(crate) quote: Option<QuoteAnchor>,
}

pub(crate) enum Content {
    Text(Options),
    Document(document::Document, crate::MessageAttachment),
}

pub(crate) struct Entry {
    pub(crate) target: DraftTarget,
    pub(crate) random_id: i64,
    pub(crate) date: i32,
    pub(crate) parent: Option<i64>,
    pub(crate) body: RichText,
    pub(crate) content: Content,
}

const PREFIX: &str = "pending_text_v1";

pub(super) fn prefix(account: AccountKey) -> String {
    format!("{}_", account_blob_key(account, PREFIX))
}

fn key(account: AccountKey, id: i64) -> String {
    format!("{}{id}", prefix(account))
}

pub(super) fn write_peer(out: &mut Vec<u8>, chat: ChatId) -> Result<(), ClientError> {
    let (kind, id) = match chat {
        ChatId::User(id) => (1, id),
        ChatId::Group(id) => (2, id),
        ChatId::Channel(id) => (3, id),
        ChatId::Secret(_) => return Err(ClientError::InvalidState("secret chat in cloud outbox")),
    };
    out.push(kind);
    out.extend_from_slice(&id.to_le_bytes());
    Ok(())
}

pub(super) fn peer(input: &mut SliceReader<'_>) -> Result<ChatId, ClientError> {
    let kind = input.u8()?;
    let id = input.i64()?;
    if !(1..ChatId::CHANNEL_OFFSET).contains(&id) {
        return Err(ClientError::InvalidState("invalid outbox peer ID"));
    }
    match kind {
        1 => Ok(ChatId::User(id)),
        2 => Ok(ChatId::Group(id)),
        3 => Ok(ChatId::Channel(id)),
        _ => Err(ClientError::InvalidState("invalid outbox peer")),
    }
}

fn header(target: DraftTarget, message: &crate::ChatMessage) -> Result<Vec<u8>, ClientError> {
    let mut bytes = Vec::new();
    write_peer(&mut bytes, target.chat)?;
    write_opt_i64(&mut bytes, target.topic_id.map(i64::from));
    bytes.extend_from_slice(&message.date.to_le_bytes());
    write_opt_i64(&mut bytes, message.reply_to_id);
    Ok(bytes)
}

pub(crate) fn save(
    session: &SessionRecord,
    target: DraftTarget,
    message: &crate::ChatMessage,
    options: &Options,
) -> Result<(), ClientError> {
    let Some(account) = session.account_key() else {
        return Ok(());
    };
    if message.text.len() > MAX_STORED_BYTES || message.entities.len() > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("outbox message exceeds limit"));
    }
    let mut bytes = header(target, message)?;
    bytes.push(u8::from(options.silent));
    write_opt_i64(&mut bytes, options.effect);
    bytes.push(u8::from(options.send_as.is_some()));
    if let Some(sender) = options.send_as {
        write_peer(&mut bytes, sender)?;
    }
    write_string(&mut bytes, &message.text);
    write_entities(&mut bytes, &message.entities);
    if let Some(link) = options.notification {
        let Target::Message { chat, id, scope } = link.target else {
            return Err(ClientError::InvalidState("invalid notification reply"));
        };
        if link.account_key() != account
            || chat != target.chat
            || message.reply_to_id != Some(i64::from(id))
            || options.quote.is_some()
        {
            return Err(ClientError::InvalidState("mismatched notification reply"));
        }
        bytes.push(match scope {
            MessageScope::Chat if target.topic_id.is_none() => ALERT_CHAT,
            MessageScope::Topic(root) if Some(root) == target.topic_id => ALERT_TOPIC,
            MessageScope::Reply(root) if Some(root) == target.topic_id && root < id => ALERT_THREAD,
            _ => return Err(ClientError::InvalidState("invalid notification thread")),
        });
    } else if let Some(quote) = options.quote {
        quote.write(&mut bytes, message.reply_to_id)?;
    }
    write_preview(&mut bytes, &options.preview);
    if bytes.len() > MAX_STORED_BYTES {
        return Err(ClientError::InvalidState("outbox record exceeds limit"));
    }
    write_and_flush(&key(account, message.id), &bytes)
}

fn decode(
    account: AccountKey,
    random_id: i64,
    is_document: bool,
    bytes: &[u8],
) -> Result<Entry, ClientError> {
    let invalid = || ClientError::InvalidState("invalid outbox record");
    if bytes.len() > MAX_STORED_BYTES {
        return Err(invalid());
    }
    let mut input = SliceReader::new(bytes);
    let chat = peer(&mut input)?;
    let topic_id = input
        .opt_i64()?
        .map(i32::try_from)
        .transpose()
        .map_err(|_| invalid())?;
    let date = input.i32()?;
    let parent = input.opt_i64()?;
    let positive = |id| (1..=i64::from(i32::MAX)).contains(&id);
    if topic_id.is_some_and(|id| id <= 0 || !matches!(chat, ChatId::Channel(_)))
        || parent.is_some_and(|id| !positive(id))
    {
        return Err(invalid());
    }
    if is_document {
        let (body, content) = document::decode(&mut input, chat, parent)?;
        return Ok(Entry {
            target: DraftTarget { chat, topic_id },
            random_id,
            date,
            parent,
            body,
            content,
        });
    }
    let silent = input.bool_u8()?;
    let effect = input.opt_i64()?;
    let send_as = input.bool_u8()?.then(|| peer(&mut input)).transpose()?;
    let text = input.string()?;
    let entities = read_entities(&mut input)?;
    if text.trim().is_empty()
        || entities
            .iter()
            .any(|span| span.start >= span.end || text.get(span.start..span.end).is_none())
    {
        return Err(invalid());
    }
    let mut tag = input.u8()?;
    let quote = if matches!(tag, QUOTED | CROSS_CHAT) {
        let anchor = QuoteAnchor::read(&mut input, tag, chat, parent)?;
        tag = input.u8()?;
        Some(anchor)
    } else {
        None
    };
    let notification = if quote.is_none() && matches!(tag, ALERT_CHAT | ALERT_TOPIC | ALERT_THREAD)
    {
        let id = i32::try_from(parent.ok_or_else(invalid)?).map_err(|_| invalid())?;
        let scope = match (tag, topic_id) {
            (ALERT_CHAT, None) => MessageScope::Chat,
            (ALERT_TOPIC, Some(root)) => MessageScope::Topic(root),
            (ALERT_THREAD, Some(root)) if root < id => MessageScope::Reply(root),
            _ => return Err(invalid()),
        };
        tag = input.u8()?;
        Some(NotificationLink {
            owner: account.user_id,
            environment: account.env,
            target: Target::Message { chat, id, scope },
        })
    } else {
        None
    };
    let preview = read_preview(&mut input, tag)?.checked(&text, &entities);
    if input.remaining() != 0 {
        return Err(invalid());
    }
    Ok(Entry {
        target: DraftTarget { chat, topic_id },
        random_id,
        date,
        parent,
        body: RichText { text, entities },
        content: Content::Text(Options {
            notification,
            silent,
            effect,
            send_as,
            preview,
            quote,
        }),
    })
}

pub(crate) fn load(session: &SessionRecord) -> Result<Vec<Entry>, ClientError> {
    let Some(account) = session.account_key() else {
        return Ok(Vec::new());
    };
    let store = blob_store();
    let prefix = prefix(account);
    let mut entries = Vec::new();
    for name in store.list_keys(STORE_NAMESPACE)? {
        let Some(suffix) = name.strip_prefix(&prefix) else {
            continue;
        };
        if suffix.starts_with(album::MARKER) {
            continue;
        }
        let is_document = suffix.starts_with(document::MARKER);
        let Some(id) = suffix
            .rsplit('_')
            .next()
            .and_then(|s| s.parse::<i64>().ok())
        else {
            continue;
        };
        let bytes = match store.read(STORE_NAMESPACE, &name) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(err) => {
                log::warn!("failed to read pending message: {err}");
                continue;
            }
        };
        match decode(account, id, is_document, &bytes) {
            Ok(entry) => {
                let expected = if is_document {
                    document::key(account, entry.target.chat, id)
                } else {
                    key(account, id)
                };
                if expected == name {
                    entries.push(entry);
                }
            }
            Err(err) => log::warn!("skipped invalid pending message: {err}"),
        }
    }
    entries.sort_by_key(|entry| (entry.date, entry.random_id));
    Ok(entries)
}

pub(crate) fn remove(session: &SessionRecord, id: i64) -> Result<(), ClientError> {
    if let Some(account) = session.account_key() {
        remove_and_flush(&key(account, id))?;
    }
    Ok(())
}
