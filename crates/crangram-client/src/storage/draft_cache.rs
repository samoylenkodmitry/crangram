//! Account-scoped draft text and the information required to resume a reply.

use std::{collections::HashMap, hash::Hash};

use super::{
    ClientError, MAX_STORED_BYTES, MAX_STORED_ITEMS, SliceReader, read_entities, write_entities,
    write_string,
};
use crate::{AttachmentReply, ChatId, MessageQuote, SelectedQuote};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DraftReply {
    Local(AttachmentReply),
    External(SelectedQuote),
}

impl DraftReply {
    pub(crate) fn source(&self) -> Option<ChatId> {
        match self {
            Self::Local(_) => None,
            Self::External(selection) => Some(selection.source),
        }
    }

    pub(crate) fn id(&self) -> i64 {
        match self {
            Self::Local(reply) => reply.message_id,
            Self::External(selection) => selection.message_id.into(),
        }
    }

    pub(crate) fn quote(&self) -> Option<&MessageQuote> {
        match self {
            Self::Local(reply) => reply.quote.as_ref(),
            Self::External(selection) => Some(&selection.excerpt),
        }
    }
}

/// Last Telegram update and the status of a local edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DraftSync {
    pub(crate) date: Option<i32>,
    pub(crate) pending: bool,
}

/// A page can supply a temporary reply before the first durable change.
#[derive(Default)]
pub(crate) struct DraftState {
    pub(crate) sync: Option<DraftSync>,
    pub(crate) reply: Option<DraftReply>,
}

#[derive(Default)]
pub(crate) struct DraftCache<K> {
    pub(crate) texts: HashMap<K, String>,
    pub(crate) states: HashMap<K, DraftState>,
}

impl<K: Eq + Hash> DraftCache<K> {
    pub(crate) fn get(&self, key: &K) -> Option<&String> {
        self.texts.get(key)
    }

    pub(crate) fn pending_clear(&self, key: &K) -> bool {
        self.states
            .get(key)
            .and_then(|s| s.sync)
            .is_some_and(|s| s.pending)
            && !self.texts.contains_key(key)
    }

    pub(crate) fn clear(&mut self) {
        self.texts.clear();
        self.states.clear();
    }

    pub(crate) fn checkpoint(&mut self, key: K, state: DraftSync) {
        if state.pending
            || self.texts.contains_key(&key)
            || self.states.get(&key).is_some_and(|s| s.reply.is_some())
        {
            self.states.entry(key).or_default().sync = Some(state);
        } else {
            self.states.remove(&key);
        }
    }

    pub(crate) fn forget_replies(&mut self, matches: impl Fn(&K, &DraftReply) -> bool) -> bool {
        let mut changed = false;
        self.states.retain(|key, state| {
            if state
                .reply
                .as_ref()
                .is_some_and(|reply| matches(key, reply))
            {
                state.reply = None;
                changed = true;
                return self.texts.contains_key(key);
            }
            true
        });
        changed
    }
}

// Older CGDR and CGTD readers stop after the last text.
const SYNC_MAGIC: [u8; 4] = *b"CGDS";
const SOURCES_MAGIC: [u8; 4] = *b"CGDX";
const REPLIES_MAGIC: [u8; 4] = *b"CGDQ";

pub(super) fn write_sync<K>(
    out: &mut Vec<u8>,
    states: &HashMap<K, DraftState>,
    write_key: impl Fn(&mut Vec<u8>, &K),
) -> Result<(), ClientError> {
    let count = states.values().filter(|s| s.sync.is_some()).count();
    if count == 0 {
        return Ok(());
    }
    if count > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many draft states"));
    }
    let count = u32::try_from(count)
        .map_err(|_| ClientError::InvalidState("draft state count overflow"))?;
    let sources = states
        .values()
        .any(|s| matches!(s.reply, Some(DraftReply::External(_))));
    out.extend_from_slice(if sources {
        &SOURCES_MAGIC
    } else {
        &REPLIES_MAGIC
    });
    out.extend_from_slice(&count.to_le_bytes());
    for (target, state) in states {
        let Some(sync) = state.sync else { continue };
        write_key(out, target);
        out.push(u8::from(sync.pending));
        out.push(u8::from(sync.date.is_some()));
        if let Some(date) = sync.date {
            out.extend_from_slice(&date.to_le_bytes());
        }
        out.push(u8::from(state.reply.is_some()));
        if let Some(reply) = &state.reply {
            if sources {
                out.push(u8::from(reply.source().is_some()));
                if let Some(source) = reply.source() {
                    super::outbox::write_peer(out, source)?;
                }
            }
            out.extend_from_slice(&reply.id().to_le_bytes());
            out.push(u8::from(reply.quote().is_some()));
            if let Some(quote) = reply.quote() {
                if quote.text().len() > MAX_STORED_BYTES || quote.spans().len() > MAX_STORED_ITEMS {
                    return Err(ClientError::InvalidState("draft quote exceeds limit"));
                }
                out.extend_from_slice(&quote.offset().to_le_bytes());
                write_string(out, quote.text());
                write_entities(out, quote.spans());
            }
        }
    }
    Ok(())
}

pub(super) fn read_sync<K: Eq + Hash>(
    r: &mut SliceReader<'_>,
    read_key: impl Fn(&mut SliceReader<'_>) -> Result<K, ClientError>,
) -> Result<HashMap<K, DraftState>, ClientError> {
    if r.remaining() == 0 {
        return Ok(HashMap::new());
    }
    let (replies, sources) = match r.fixed::<4>()? {
        SYNC_MAGIC => (false, false),
        REPLIES_MAGIC => (true, false),
        SOURCES_MAGIC => (true, true),
        _ => return Err(ClientError::InvalidState("invalid draft state record")),
    };
    let count = usize::try_from(r.u32()?)
        .map_err(|_| ClientError::InvalidState("draft state count overflow"))?;
    if count > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many draft states"));
    }
    let mut states = HashMap::with_capacity(count);
    for _ in 0..count {
        let key = read_key(r)?;
        let pending = r.bool_u8()?;
        let date = r.bool_u8()?.then(|| r.i32()).transpose()?;
        let reply = (replies && r.bool_u8()?)
            .then(|| read_reply(r, sources))
            .transpose()?;
        states.insert(
            key,
            DraftState {
                sync: Some(DraftSync { date, pending }),
                reply,
            },
        );
    }
    Ok(states)
}

fn read_reply(r: &mut SliceReader<'_>, sources: bool) -> Result<DraftReply, ClientError> {
    let source = (sources && r.bool_u8()?)
        .then(|| super::outbox::peer(r))
        .transpose()?;
    let message_id = r.i64()?;
    if message_id <= 0 || i32::try_from(message_id).is_err() {
        return Err(ClientError::InvalidState("invalid reply message ID"));
    }
    let quote = if r.bool_u8()? {
        let offset = usize::try_from(r.i32()?)
            .map_err(|_| ClientError::InvalidState("invalid draft offset"))?;
        let text = r.string()?;
        let entities = read_entities(r)?;
        Some(
            MessageQuote::selected_in(&text, &entities, offset, 0, text.len())
                .ok_or(ClientError::InvalidState("invalid draft quote"))?,
        )
    } else {
        None
    };
    Ok(match source {
        Some(source) => DraftReply::External(SelectedQuote {
            source,
            message_id: i32::try_from(message_id)
                .map_err(|_| ClientError::InvalidState("invalid reply message ID"))?,
            excerpt: quote.ok_or(ClientError::InvalidState("missing external quote"))?,
        }),
        None => DraftReply::Local(AttachmentReply { message_id, quote }),
    })
}
