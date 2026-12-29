// On-demand refresh of incomplete Telegram fact checks (`messages.getFactCheck`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlReader,
    api::{functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error};
use crate::{ChatId, DirtySlices, MessageFactCheck, fact_check::extract_fact_check};

pub(crate) fn handle_refresh_fact_check(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if chat.is_secret() {
        return;
    }
    let Ok(msg_id_i32) = i32::try_from(message_id) else {
        return;
    };
    if msg_id_i32 <= 0 {
        return;
    }
    if !c.link.is_ready() {
        mutate_fact_check(c, chat, message_id, |fc| {
            fc.loading = false;
            fc.error = Some("Reconnect to refresh fact-check".into());
        });
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let Some(expected_hash) = current_fact_check_hash(c, chat, message_id) else {
        return;
    };
    let marked = mutate_fact_check(c, chat, message_id, |fc| {
        fc.loading = true;
        fc.error = None;
    });
    if !marked {
        return;
    }
    let req = functions::messages::GetFactCheck {
        peer,
        msg_id: vec![msg_id_i32],
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::GetFactCheck {
            chat,
            requests: vec![(message_id, expected_hash)],
        },
    );
}

pub(crate) fn on_fact_check_result(
    c: &mut TelegramClient,
    chat: ChatId,
    requests: &[(i64, i64)],
    body: &[u8],
) {
    let Ok(items) = decode_fact_check_vector(body) else {
        for &(message_id, expected_hash) in requests {
            mutate_fact_check_if_hash(c, chat, message_id, expected_hash, |fc| {
                fc.loading = false;
                fc.error = Some("Fact-check lookup returned an unexpected reply".into());
            });
        }
        return;
    };
    if items.len() != requests.len() {
        for &(message_id, expected_hash) in requests {
            mutate_fact_check_if_hash(c, chat, message_id, expected_hash, |fc| {
                fc.loading = false;
                fc.error = Some("Fact-check lookup was incomplete".into());
            });
        }
        return;
    }
    for (&(message_id, expected_hash), item) in requests.iter().zip(&items) {
        if current_fact_check_hash(c, chat, message_id) != Some(expected_hash) {
            continue;
        }
        let updated = extract_fact_check(item);
        replace_fact_check(c, chat, message_id, updated);
    }
}

pub(crate) fn on_fact_check_error(
    c: &mut TelegramClient,
    chat: ChatId,
    requests: &[(i64, i64)],
    err: &RpcErrorInfo,
) {
    let reason = format_rpc_error(err);
    for &(message_id, expected_hash) in requests {
        mutate_fact_check_if_hash(c, chat, message_id, expected_hash, |fc| {
            fc.loading = false;
            fc.error = Some(reason.clone());
        });
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut dirty = false;
    for list in c.messages.values_mut() {
        for msg in list {
            if let Some(fc) = msg.fact_check.as_mut()
                && fc.loading
            {
                fc.loading = false;
                fc.error = Some("Disconnected from Telegram".into());
                dirty = true;
            }
        }
    }
    if super::discussion::on_fact_check_disconnected(c) {
        dirty = true;
    }
    if dirty {
        c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION));
    }
}

fn current_fact_check_hash(c: &TelegramClient, chat: ChatId, message_id: i64) -> Option<i64> {
    if let Some(hash) = c
        .messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|m| m.id == message_id))
        .and_then(|m| m.fact_check.as_ref().map(|fc| fc.hash))
    {
        return Some(hash);
    }
    super::discussion::fact_check_hash(c, chat, message_id)
}

fn mutate_fact_check_if_hash(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    expected_hash: i64,
    mut f: impl FnMut(&mut MessageFactCheck),
) {
    if current_fact_check_hash(c, chat, message_id) != Some(expected_hash) {
        return;
    }
    mutate_fact_check(c, chat, message_id, &mut f);
}

fn mutate_fact_check(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    mut f: impl FnMut(&mut MessageFactCheck),
) -> bool {
    let mut found = false;
    if let Some(list) = c.messages.get_mut(&chat.stable_key())
        && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
        && let Some(fc) = msg.fact_check.as_mut()
    {
        f(fc);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        found = true;
    }
    if super::discussion::mutate_fact_check(c, chat, message_id, &mut f) {
        found = true;
    }
    found
}

fn replace_fact_check(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    updated: Option<MessageFactCheck>,
) {
    if let Some(list) = c.messages.get_mut(&chat.stable_key())
        && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
    {
        msg.fact_check.clone_from(&updated);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
    super::discussion::replace_fact_check(c, chat, message_id, updated);
}

fn decode_fact_check_vector(body: &[u8]) -> Result<Vec<types::FactCheck>, crangram_tl::TlError> {
    let mut reader = TlReader::new(body);
    reader.read_vector()
}
