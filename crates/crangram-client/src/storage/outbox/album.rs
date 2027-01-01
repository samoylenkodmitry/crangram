//! The manifest owns the ordered files of one interrupted cloud album.
//! Only a new user action can turn a restored draft into an upload.
use std::{collections::HashMap, fmt::Write};

use super::{
    AccountKey, ChatId, ClientError, MAX_STORED_BYTES, STORE_NAMESPACE, SessionRecord, SliceReader,
    blob_store, peer, prefix, write_and_flush, write_opt_i64, write_peer, write_string,
};
use crate::{
    AlbumCaptionPosition, AlbumComposerItem, AlbumComposerState, AlbumMediaKind, AlbumSendSilence,
    AlbumSpoilerMode, MAX_ALBUM_ITEMS, ScheduleDate,
    model::SharedBytes,
    storage::draft_cache::{ReplyFormat, read_reply, write_reply},
};

pub(super) const MARKER: &str = "album_v1_";
const INVALID: ClientError = ClientError::InvalidState("incomplete album");

pub(crate) enum Thread {
    Chat(Option<i32>),
    Discussion(Option<i32>),
}

pub(crate) struct Destination(String);

fn chat_prefix(account: AccountKey, chat: ChatId) -> String {
    format!("{}{MARKER}{}_", prefix(account), chat.stable_key())
}

impl Destination {
    pub(crate) fn new(session: &SessionRecord, chat: ChatId, route: Thread) -> Option<Self> {
        let account = session.account_key()?;
        let (kind, thread) = match route {
            Thread::Discussion(root) => ("discussion", root),
            Thread::Chat(topic) => ("chat", topic),
        };
        let mut key = format!("{}{kind}_", chat_prefix(account, chat));
        if let Some(root) = thread {
            key.push_str(&format!("{root}_"));
        }
        key.push_str("draft");
        Some(Self(key))
    }

    fn file(&self, digest: &[u8; 32]) -> String {
        let mut key = format!("{}_file_", self.0);
        for byte in digest {
            let _ = write!(key, "{byte:02x}");
        }
        key
    }

    pub(crate) fn discard(&self) -> Result<(), ClientError> {
        super::remove_and_flush(&self.0)?;
        remove_except(&format!("{}_file_", self.0), &[])
    }

    pub(crate) fn load(&self) -> Result<Option<Recovered>, ClientError> {
        let Some(bytes) = blob_store().read(STORE_NAMESPACE, &self.0)? else {
            return Ok(None);
        };
        let (record, digest) = bytes
            .split_at_checked(bytes.len().checked_sub(32).ok_or(INVALID)?)
            .ok_or(INVALID)?;
        if crangram_crypto::sha256(record) != digest {
            return Err(INVALID);
        }
        let mut input = SliceReader::new(record);
        if input.string()? != self.0 {
            return Err(INVALID);
        }
        let sender = input.bool_u8()?.then(|| peer(&mut input)).transpose()?;
        let mut state = read_options(&mut input)?;
        let count = usize::from(input.u8()?);
        if !(1..=MAX_ALBUM_ITEMS).contains(&count) {
            return Err(INVALID);
        }
        let mut files = HashMap::with_capacity(count);
        let mut digests = HashMap::with_capacity(count);
        for _ in 0..count {
            let (item, data, digest) = self.read_file(&mut input)?;
            digests.insert(item.id, digest);
            if item.id == 0 || files.insert(item.id, data).is_some() {
                return Err(INVALID);
            }
            state.items.push(item);
        }
        let manifest = record[..record.len() - input.remaining()].to_vec();
        let stage = match input.u8()? {
            0 => Stage::Uploading,
            1 => Stage::Submitted((0..count).map(|_| input.i64()).collect::<Result<_, _>>()?),
            2 => Stage::Paid,
            _ => return Err(INVALID),
        };
        if input.remaining() != 0 {
            return Err(INVALID);
        }
        Ok(Some(Recovered {
            state,
            files,
            checkpoint: Checkpoint {
                manifest,
                digests,
                sender,
                stage,
            },
        }))
    }

    fn read_file(
        &self,
        input: &mut SliceReader<'_>,
    ) -> Result<(AlbumComposerItem, Vec<u8>, [u8; 32]), ClientError> {
        let id = input.u64()?;
        let file_name = input.string()?;
        let mime_type = input.string()?;
        let caption = input.string()?;
        let kind = if input.bool_u8()? {
            AlbumMediaKind::Document
        } else {
            AlbumMediaKind::from_mime_and_name(&mime_type, &file_name).ok_or(INVALID)?
        };
        let spoiler = if input.bool_u8()? {
            AlbumSpoilerMode::Spoiler
        } else {
            AlbumSpoilerMode::Visible
        };
        let digest = input.fixed::<32>()?;
        let data = blob_store()
            .read(STORE_NAMESPACE, &self.file(&digest))?
            .ok_or(INVALID)?;
        if data.is_empty() || crangram_crypto::sha256(&data) != digest {
            return Err(INVALID);
        }
        let item = AlbumComposerItem {
            id,
            file_name,
            mime_type,
            caption,
            kind,
            spoiler,
            size_bytes: data.len(),
            preview_bytes: (kind == AlbumMediaKind::Photo).then(|| SharedBytes::from(data.clone())),
        };
        Ok((item, data, digest))
    }
}

pub(crate) fn forget(session: &SessionRecord, chat: ChatId) -> Result<(), ClientError> {
    if let Some(account) = session.account_key() {
        remove_except(&chat_prefix(account, chat), &[])?;
    }
    Ok(())
}

fn remove_except(prefix: &str, keep: &[String]) -> Result<(), ClientError> {
    let store = blob_store();
    for name in store.list_keys(STORE_NAMESPACE)? {
        if name.starts_with(prefix) && !keep.contains(&name) {
            store.remove(STORE_NAMESPACE, &name)?;
        }
    }
    store.flush()?;
    Ok(())
}

pub(crate) struct Recovered {
    pub(crate) state: AlbumComposerState,
    pub(crate) files: HashMap<u64, Vec<u8>>,
    pub(crate) checkpoint: Checkpoint,
}

pub(crate) enum Stage {
    Uploading,
    Submitted(Vec<i64>),
    Paid,
}

pub(crate) struct Checkpoint {
    manifest: Vec<u8>,
    digests: HashMap<u64, [u8; 32]>,
    pub(crate) sender: Option<ChatId>,
    pub(crate) stage: Stage,
}

impl Checkpoint {
    pub(crate) fn save(
        dest: &Destination,
        state: &AlbumComposerState,
        files: &HashMap<u64, Vec<u8>>,
        sender: Option<ChatId>,
        previous: Option<&Self>,
    ) -> Result<Self, ClientError> {
        let mut manifest = Vec::new();
        write_string(&mut manifest, &dest.0);
        manifest.push(u8::from(sender.is_some()));
        if let Some(peer) = sender {
            write_peer(&mut manifest, peer)?;
        }
        write_options(&mut manifest, state)?;
        let mut keys = Vec::with_capacity(state.items.len());
        let mut digests = HashMap::with_capacity(state.items.len());
        manifest.push(u8::try_from(state.items.len()).map_err(|_| INVALID)?);
        let store = blob_store();
        for item in &state.items {
            let data = files.get(&item.id).ok_or(INVALID)?;
            // A replacement file gets a new item ID. Caption changes and retries
            // must not hash or rewrite an entire video again.
            let cached = previous.and_then(|old| old.digests.get(&item.id));
            let digest = cached
                .copied()
                .unwrap_or_else(|| crangram_crypto::sha256(data));
            digests.insert(item.id, digest);
            let key = dest.file(&digest);
            manifest.extend_from_slice(&item.id.to_le_bytes());
            for value in [&item.file_name, &item.mime_type, &item.caption] {
                if value.len() > MAX_STORED_BYTES {
                    return Err(INVALID);
                }
                write_string(&mut manifest, value);
            }
            manifest.push(u8::from(item.kind == AlbumMediaKind::Document));
            manifest.push(u8::from(item.spoiler == AlbumSpoilerMode::Spoiler));
            manifest.extend_from_slice(&digest);
            if !keys.contains(&key) {
                if cached.is_none()
                    || store.stored_bytes(STORE_NAMESPACE, &key)? != Some(data.len() as u64)
                {
                    store.write(STORE_NAMESPACE, &key, data)?;
                }
                keys.push(key);
            }
        }
        // Never publish a manifest until all its files are durable.
        store.flush()?;
        let stage = match previous
            .filter(|old| old.manifest == manifest)
            .map(|old| &old.stage)
        {
            Some(Stage::Submitted(ids)) => Stage::Submitted(ids.clone()),
            Some(Stage::Paid) => Stage::Paid,
            _ => Stage::Uploading,
        };
        let saved = Self {
            manifest,
            digests,
            sender,
            stage,
        };
        saved.commit(dest)?;
        if let Err(err) = remove_except(&format!("{}_file_", dest.0), &keys) {
            log::warn!("could not remove old album files: {err}");
        }
        Ok(saved)
    }

    pub(crate) fn commit(&self, dest: &Destination) -> Result<(), ClientError> {
        let mut bytes = self.manifest.clone();
        match &self.stage {
            Stage::Uploading => bytes.push(0),
            Stage::Submitted(ids) => {
                bytes.push(1);
                for id in ids {
                    bytes.extend_from_slice(&id.to_le_bytes());
                }
            }
            Stage::Paid => bytes.push(2),
        }
        bytes.extend_from_slice(&crangram_crypto::sha256(&bytes));
        write_and_flush(&dest.0, &bytes)
    }
}

fn write_options(out: &mut Vec<u8>, state: &AlbumComposerState) -> Result<(), ClientError> {
    out.push(u8::from(state.reply.is_some()));
    if let Some(reply) = &state.reply {
        write_reply(out, reply, ReplyFormat::Sources)?;
    }
    out.push(u8::from(
        state.caption_position == AlbumCaptionPosition::Above,
    ));
    out.push(u8::from(state.silence == AlbumSendSilence::Silent));
    write_opt_i64(out, state.schedule.map(|date| i64::from(date.wire_date())));
    write_opt_i64(out, state.effect_id);
    Ok(())
}

fn read_options(input: &mut SliceReader<'_>) -> Result<AlbumComposerState, ClientError> {
    let reply = input
        .bool_u8()?
        .then(|| read_reply(input, ReplyFormat::Sources))
        .transpose()?;
    let caption_position = if input.bool_u8()? {
        AlbumCaptionPosition::Above
    } else {
        AlbumCaptionPosition::Below
    };
    let silence = if input.bool_u8()? {
        AlbumSendSilence::Silent
    } else {
        AlbumSendSilence::Normal
    };
    let schedule = match input.opt_i64()? {
        None => None,
        Some(at) if at == i64::from(ScheduleDate::WhenOnline.wire_date()) => {
            Some(ScheduleDate::WhenOnline)
        }
        Some(at) => Some(ScheduleDate::At(i32::try_from(at).map_err(|_| INVALID)?)),
    };
    Ok(AlbumComposerState {
        reply,
        caption_position,
        silence,
        schedule,
        effect_id: input.opt_i64()?,
        ..Default::default()
    })
}
