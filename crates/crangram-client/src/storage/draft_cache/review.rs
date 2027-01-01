//! Optional trailer after the existing reply records. Earlier clients can
//! still recover the local editor and its sync status from the same blob.

use std::{collections::HashMap, hash::Hash, sync::Arc};

use super::{DraftState, ReplyFormat, read_reply, write_reply};
use crate::{
    ChatId, ClientError, DraftPreviewPreference,
    client::{DraftConflict, DraftTarget},
    storage::{MAX_STORED_BYTES, SliceReader, write_opt_i64, write_string},
};

const MAGIC: [u8; 4] = *b"CGDC";

pub(super) fn write<K>(
    out: &mut Vec<u8>,
    states: &HashMap<K, DraftState>,
    write_key: impl Fn(&mut Vec<u8>, &K),
) -> Result<(), ClientError> {
    let records = states.iter().filter(|(_, state)| {
        state.sync.is_some() && (state.conflict.is_some() || state.effect.is_some())
    });
    let count = u32::try_from(records.clone().count())
        .map_err(|_| ClientError::InvalidState("draft review count overflow"))?;
    if count == 0 {
        return Ok(());
    }
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&count.to_le_bytes());
    for (key, state) in records {
        write_key(out, key);
        write_opt_i64(out, state.effect);
        out.push(u8::from(state.conflict.is_some()));
        let Some(copy) = &state.conflict else {
            continue;
        };
        if copy.text.len() > MAX_STORED_BYTES {
            return Err(ClientError::InvalidState("draft alternative exceeds limit"));
        }
        write_string(out, &copy.text);
        out.push(copy.preview.to_byte());
        write_opt_i64(out, copy.effect);
        out.push(u8::from(copy.date.is_some()));
        if let Some(date) = copy.date {
            out.extend_from_slice(&date.to_le_bytes());
        }
        out.push(u8::from(copy.reply.is_some()));
        if let Some(reply) = &copy.reply {
            write_reply(out, reply, ReplyFormat::Sources)?;
        }
    }
    Ok(())
}

pub(super) fn read<K: Eq + Hash>(
    r: &mut SliceReader<'_>,
    states: &mut HashMap<K, DraftState>,
    read_key: impl Fn(&mut SliceReader<'_>) -> Result<K, ClientError>,
    target: impl Fn(&K) -> Option<DraftTarget>,
) -> Result<(), ClientError> {
    if r.fixed::<4>()? != MAGIC {
        return Err(ClientError::InvalidState("invalid draft review header"));
    }
    let count = r.u32()? as usize;
    if count > states.len() {
        return Err(ClientError::InvalidState("invalid draft review count"));
    }
    for _ in 0..count {
        let key = read_key(r)?;
        let target = target(&key)
            .filter(|target| {
                let id = match target.chat {
                    ChatId::User(id) | ChatId::Group(id) | ChatId::Channel(id) => id,
                    ChatId::Secret(_) => return false,
                };
                target.valid() && (1..ChatId::CHANNEL_OFFSET).contains(&id)
            })
            .ok_or(ClientError::InvalidState("invalid draft review target"))?;
        let state = states
            .get_mut(&key)
            .filter(|row| row.conflict.is_none() && row.effect.is_none())
            .ok_or(ClientError::InvalidState(
                "missing or duplicate draft review",
            ))?;
        let effect = r.opt_i64()?;
        let copy = r.bool_u8()?.then(|| read_copy(r, target)).transpose()?;
        if let Some(remote) = &copy
            && !state.sync.is_some_and(|sync| {
                sync.pending && (remote.date.is_none() || sync.date == remote.date)
            })
        {
            return Err(ClientError::InvalidState("outdated draft alternative"));
        }
        if !matches!(target.chat, ChatId::User(_))
            && (effect.is_some() || copy.as_ref().is_some_and(|draft| draft.effect.is_some()))
        {
            return Err(ClientError::InvalidState("invalid draft effect target"));
        }
        state.effect = effect;
        state.conflict = copy.map(Arc::new);
    }
    Ok(())
}

fn read_copy(r: &mut SliceReader<'_>, target: DraftTarget) -> Result<DraftConflict, ClientError> {
    let text = r.string()?;
    let preview = DraftPreviewPreference::from_byte(r.u8()?);
    let effect = r.opt_i64()?;
    let date = r.bool_u8()?.then(|| r.i32()).transpose()?;
    let reply = r
        .bool_u8()?
        .then(|| read_reply(r, ReplyFormat::Sources))
        .transpose()?;
    Ok(DraftConflict {
        target,
        text,
        preview,
        reply,
        effect,
        date,
    })
}
