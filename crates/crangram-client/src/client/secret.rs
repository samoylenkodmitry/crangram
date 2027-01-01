//! End-to-end encrypted Secret Chat lifecycle, persistence, TTL expiry, and safe PFS rekeying.

use crangram_secret::{
    DhConfig as SecretDhConfig, DocumentDescriptor, EncryptedMediaMeta, IncomingSecretEvent,
    PhotoDimensions, RekeyOutcome, SecretChat, SecretChatId, SecretChatState, SecretMessage,
    build_document_media, build_photo_media, build_voice_note_attribute_packed,
};
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
    secret::{
        enums::{
            DecryptedMessageAction, DecryptedMessageMedia as SecretDecryptedMedia,
            DocumentAttribute as SecretDocAttr,
        },
        types::{
            DecryptedMessageActionResend, DecryptedMessageActionScreenshotMessages,
            DocumentAttributeFilename as SecretFilenameAttr,
        },
    },
};
use crangram_voip::audio::extract_waveform_bars;
use cranpose_services::{fill_random, unix_time_ms, unix_time_secs};
use zeroize::Zeroize;

use super::{PendingRpc, TelegramClient, messaging, random_i32, random_i64, sync};
use crate::{
    media::{DownloadTarget, UploadPayload},
    model::{ChatId, ChatMessage, DeliveryState, DialogSummary, MessageAttachment, SecretChatInfo},
    storage::{
        StoredSecretMessage, clear_secret_messages_for_session, load_secret_messages_for_session,
        remove_media, save_secret_messages_for_session, save_secrets,
    },
    updates::{UserRecord, format_time_label, message_preview},
};

pub(crate) fn restore_secret_messages(c: &mut TelegramClient) {
    let now_ms = unix_time_ms();
    let chat_ids: Vec<i32> = c.secret_chats.iter().map(|s| s.id().0).collect();
    for chat_id in chat_ids {
        let items = match load_secret_messages_for_session(&c.session, chat_id) {
            Ok(list) => list,
            Err(err) => {
                log::warn!("failed to load secret messages for chat {chat_id}: {err}");
                continue;
            }
        };
        let mut msgs = Vec::with_capacity(items.len());
        let mut purged = false;
        for item in items {
            if let Some(deadline) = item.expires_at_ms {
                let rem = deadline.saturating_sub(now_ms).div_ceil(1_000) as u32;
                if rem == 0 {
                    remove_media(&format!("sec_{chat_id}_{}", item.message.id));
                    purged = true;
                    continue;
                }
                let mut m = item.message;
                m.ttl_remaining_secs = Some(rem);
                c.secret_expiry_ms.insert((chat_id, m.id), deadline);
                msgs.push(m);
            } else {
                msgs.push(item.message);
            }
        }
        if !msgs.is_empty() {
            c.secret_messages.insert(chat_id, msgs);
        }
        if purged {
            persist_secret_messages(c, chat_id);
        }
    }
}

pub(crate) fn persist_secret_messages(c: &TelegramClient, chat_id: i32) {
    let Some(list) = c.secret_messages.get(&chat_id) else {
        if let Err(err) = clear_secret_messages_for_session(&c.session, chat_id) {
            log::warn!("failed to clear secret messages for chat {chat_id}: {err}");
        }
        return;
    };
    let stored: Vec<StoredSecretMessage> = list
        .iter()
        .map(|msg| StoredSecretMessage {
            message: msg.clone(),
            expires_at_ms: c.secret_expiry_ms.get(&(chat_id, msg.id)).copied(),
        })
        .collect();
    if let Err(err) = save_secret_messages_for_session(&c.session, chat_id, &stored) {
        log::warn!("failed to save secret messages for chat {chat_id}: {err}");
    }
}

pub(crate) fn handle_start_secret_chat(c: &mut TelegramClient, user_id: i64, access_hash: i64) {
    c.pending_secret_requests.push((user_id, access_hash));
    request_dh_config(c);
}

pub(crate) fn handle_accept_secret_chat(c: &mut TelegramClient, chat_id: i32) {
    let Some(req) = c.pending_secret_accepts.remove(&chat_id) else {
        return;
    };
    c.posted_alerts.read_secret(chat_id);
    c.accepted_secret_queue.push(req);
    request_dh_config(c);
    seed_secret_dialogs(c);
    c.mark_dirty();
}

pub(crate) fn handle_set_secret_ttl(c: &mut TelegramClient, chat_id: i32, ttl_seconds: i32) {
    let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == chat_id) else {
        return;
    };
    let random_id = random_i64();
    let mut entropy = [0u8; 64];
    if fill_random(&mut entropy).is_err() {
        return;
    }
    let now_secs = unix_time_secs() as i32;
    if let Ok(data) = chat.encrypt_set_ttl(ttl_seconds.max(0), random_id, &entropy, now_secs) {
        let access_hash = chat.access_hash();
        send_encrypted_service(c, chat_id, access_hash, random_id, data);
        let notice = if ttl_seconds > 0 {
            format!("Self-destruct timer set to {ttl_seconds}s")
        } else {
            "Self-destruct timer disabled".to_owned()
        };
        push_secret_service_notice(c, chat_id, notice, now_secs);
        save_chats_logged(&c.secret_chats);
        persist_secret_messages(c, chat_id);
        c.mark_dirty();
    }
}

pub(crate) fn send_flush_secret_history_tracked(
    c: &mut TelegramClient,
    chat_id: i32,
    snapshot_ids: Vec<i64>,
) -> bool {
    let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == chat_id) else {
        return false;
    };
    if !matches!(chat.state(), SecretChatState::Active) {
        return false;
    }
    let random_id = random_i64();
    let mut entropy = [0u8; 64];
    if fill_random(&mut entropy).is_err() {
        return false;
    }
    let now_secs = unix_time_secs() as i32;
    let Ok(data) = chat.encrypt_flush_history(random_id, &entropy, now_secs) else {
        return false;
    };
    let access_hash = chat.access_hash();
    save_chats_logged(&c.secret_chats);
    send_service_tracked(
        c,
        chat_id,
        access_hash,
        random_id,
        data,
        PendingRpc::FlushSecretHistory {
            chat_id,
            snapshot_ids,
        },
    );
    true
}

pub(crate) fn handle_rekey_secret_chat(c: &mut TelegramClient, chat_id: i32) {
    trigger_rekey(c, chat_id);
}

pub(crate) fn handle_discard_secret_chat(c: &mut TelegramClient, chat_id: i32) {
    c.posted_alerts.read_secret(chat_id);
    c.pending_secret_accepts.remove(&chat_id);
    c.accepted_secret_queue.retain(|r| r.id != chat_id);
    if let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == chat_id) {
        chat.discard();
    }
    let req = functions::messages::DiscardEncryption {
        delete_history: false,
        chat_id,
    };
    c.send_rpc_tracked(&req, PendingRpc::DiscardEncryption { chat_id });
    save_chats_logged(&c.secret_chats);
    seed_secret_dialogs(c);
    c.mark_dirty();
}

pub(crate) fn request_dh_config(c: &mut TelegramClient) {
    if let Some((version, p, g)) = c.dh_config.clone() {
        process_ready_dh_config(c, version, &p, g);
        return;
    }
    let req = functions::messages::GetDhConfig {
        version: 0,
        random_length: 256,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetDhConfig);
}

pub(crate) fn on_dh_config(c: &mut TelegramClient, body: &[u8]) {
    if let Ok(enums::messages::DhConfig::DhConfig(cfg)) =
        enums::messages::DhConfig::from_bytes(body)
    {
        let Ok(g) = u32::try_from(cfg.g) else {
            return;
        };
        c.dh_config = Some((cfg.version, cfg.p.clone(), g));
        process_ready_dh_config(c, cfg.version, &cfg.p, g);
    }
}

fn process_ready_dh_config(c: &mut TelegramClient, _version: i32, p: &[u8], g: u32) {
    let secret_reqs = core::mem::take(&mut c.pending_secret_requests);
    for (user_id, access_hash) in secret_reqs {
        let mut private_a = [0u8; 256];
        if fill_random(&mut private_a).is_err() {
            continue;
        }
        let Ok(g_a) = crangram_crypto::dh_compute_public(g, &private_a, p) else {
            private_a.zeroize();
            continue;
        };
        let random_id = random_i32();
        let req = functions::messages::RequestEncryption {
            user_id: enums::InputUser::InputUser(types::InputUser {
                user_id,
                access_hash,
            }),
            random_id,
            g_a: g_a.to_vec(),
        };
        c.send_rpc_tracked(
            &req,
            PendingRpc::RequestEncryption {
                private_a: Box::new(private_a),
                user_id,
                access_hash,
                g_a: g_a.to_vec(),
            },
        );
    }

    let accepts = core::mem::take(&mut c.accepted_secret_queue);
    let now_secs = unix_time_secs() as i32;
    for req in accepts {
        let mut private_b = [0u8; 256];
        if fill_random(&mut private_b).is_err() {
            continue;
        }
        let dh = SecretDhConfig { p, g };
        match SecretChat::accept_incoming(
            SecretChatId(req.id),
            req.access_hash,
            req.admin_id,
            dh,
            &req.g_a,
            &private_b,
            now_secs,
        ) {
            Ok((chat, g_b, key_fingerprint)) => {
                upsert_secret_chat(c, chat);
                let accept_rpc = functions::messages::AcceptEncryption {
                    peer: types::InputEncryptedChat {
                        chat_id: req.id,
                        access_hash: req.access_hash,
                    },
                    g_b,
                    key_fingerprint,
                };
                c.send_rpc_tracked(
                    &accept_rpc,
                    PendingRpc::AcceptEncryption { chat_id: req.id },
                );
            }
            Err(err) => {
                c.status_banner = Some(err.to_string());
            }
        }
        private_b.zeroize();
    }

    super::voip::on_dh_config_ready(c, p, g);
    c.mark_dirty();
}

pub(crate) fn on_encryption_requested(
    c: &mut TelegramClient,
    mut private_a: Box<[u8; 256]>,
    user_id: i64,
    _access_hash: i64,
    _g_a: Vec<u8>,
    body: &[u8],
) {
    let Ok(enums::EncryptedChat::Waiting(w)) = enums::EncryptedChat::from_bytes(body) else {
        private_a.zeroize();
        return;
    };
    let Some((_, ref p, g)) = c.dh_config else {
        private_a.zeroize();
        return;
    };
    let now_secs = unix_time_secs() as i32;
    let dh = SecretDhConfig { p, g };
    if let Ok((chat, _g_a_out)) = SecretChat::new_outgoing(
        SecretChatId(w.id),
        w.access_hash,
        user_id,
        dh,
        &private_a,
        now_secs,
    ) {
        upsert_secret_chat(c, chat);
        save_chats_logged(&c.secret_chats);
        seed_secret_dialogs(c);
        c.active_chat = Some(ChatId::Secret(w.id));
        c.mark_dirty();
    }
    private_a.zeroize();
}

pub(crate) fn on_encryption_accepted(c: &mut TelegramClient, chat_id: i32, body: &[u8]) {
    if let Ok(enums::EncryptedChat::EncryptedChat(ec)) = enums::EncryptedChat::from_bytes(body) {
        send_notify_layer(c, ec.id, ec.access_hash);
        save_chats_logged(&c.secret_chats);
        seed_secret_dialogs(c);
        c.active_chat = Some(ChatId::Secret(ec.id));
        c.mark_dirty();
    } else {
        send_notify_layer(c, chat_id, 0);
    }
}

pub(crate) fn handle_update_encryption(c: &mut TelegramClient, chat_enum: &enums::EncryptedChat) {
    let now_secs = unix_time_secs() as i32;
    match chat_enum {
        enums::EncryptedChat::Requested(req) => {
            // Queue for explicit user Accept/Decline instead of auto-accepting.
            let peer_name = c.users.get(&req.admin_id).map_or_else(
                || format!("User {}", req.admin_id),
                UserRecord::display_name,
            );
            super::notifications::secret(c, req.id, &peer_name, "Secret chat request");
            c.pending_secret_accepts.insert(req.id, (**req).clone());
            seed_secret_dialogs(c);
            c.mark_dirty();
        }
        enums::EncryptedChat::EncryptedChat(ec) => {
            let mut completed = false;
            if let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == ec.id)
                && chat
                    .complete_outgoing(&ec.g_a_or_b, ec.key_fingerprint, now_secs)
                    .is_ok()
            {
                completed = true;
            }
            if completed {
                send_notify_layer(c, ec.id, ec.access_hash);
            }
            save_chats_logged(&c.secret_chats);
            seed_secret_dialogs(c);
            super::history_cleanup::refresh_chat_info_capabilities(c, ChatId::Secret(ec.id));
            c.mark_dirty();
        }
        enums::EncryptedChat::Discarded(d) => {
            c.posted_alerts.read_secret(d.id);
            c.pending_secret_accepts.remove(&d.id);
            c.accepted_secret_queue.retain(|r| r.id != d.id);
            if let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == d.id) {
                chat.discard();
            }
            if d.history_deleted {
                if let Some(removed) = c.secret_messages.remove(&d.id) {
                    for msg in removed {
                        remove_media(&format!("sec_{}_{}", d.id, msg.id));
                    }
                }
                c.secret_expiry_ms.retain(|&(cid, _), _| cid != d.id);
                persist_secret_messages(c, d.id);
            }
            save_chats_logged(&c.secret_chats);
            seed_secret_dialogs(c);
            super::history_cleanup::refresh_chat_info_capabilities(c, ChatId::Secret(d.id));
            c.mark_dirty();
        }
        enums::EncryptedChat::Empty(_) | enums::EncryptedChat::Waiting(_) => {}
    }
}

/// Decrypts an incoming encrypted message and returns `true` when decryption succeeded (safe to advance `qts`).
pub(crate) fn handle_incoming_encrypted_message(
    c: &mut TelegramClient,
    enc: &enums::EncryptedMessage,
    now_ms: u64,
) -> bool {
    let (chat_id, random_id, date, bytes, enc_file) = match enc {
        enums::EncryptedMessage::EncryptedMessage(m) => (
            m.chat_id,
            m.random_id,
            m.date,
            m.bytes.as_slice(),
            Some(&m.file),
        ),
        enums::EncryptedMessage::Service(s) => {
            (s.chat_id, s.random_id, s.date, s.bytes.as_slice(), None)
        }
    };
    let now_secs = unix_time_secs() as i32;
    let Some(pos) = c.secret_chats.iter().position(|s| s.id().0 == chat_id) else {
        return false;
    };
    let access_hash = c.secret_chats[pos].access_hash();
    let events = match c.secret_chats[pos].decrypt_payload(bytes, now_secs) {
        Ok(ev) => ev,
        Err(err) => {
            log::warn!("secret chat {chat_id} decrypt failed (holding qts): {err}");
            c.status_banner = Some(err.to_string());
            c.mark_dirty();
            return false;
        }
    };
    let mut need_rekey = c.secret_chats[pos].needs_rekey(now_secs);
    let mut msgs_dirty = false;
    for event in events {
        match event {
            IncomingSecretEvent::Message(msg) => {
                let effective_id = if msg.random_id != 0 {
                    msg.random_id
                } else {
                    random_id
                };
                ingest_decrypted_secret_message(
                    c,
                    chat_id,
                    effective_id,
                    date,
                    msg,
                    enc_file,
                    now_ms,
                );
                msgs_dirty = true;
            }
            IncomingSecretEvent::TtlChanged(ttl) => {
                push_secret_service_notice(
                    c,
                    chat_id,
                    format!("Self-destruct timer changed to {ttl}s"),
                    date,
                );
                msgs_dirty = true;
            }
            IncomingSecretEvent::PeerLayerUpdated(layer) => {
                log::info!("secret chat {chat_id} peer updated layer to {layer}");
            }
            IncomingSecretEvent::ReadMessages(ids) => {
                if mark_secret_messages_read_by_peer(c, chat_id, &ids, now_ms) {
                    msgs_dirty = true;
                }
            }
            IncomingSecretEvent::Screenshot(_) => {
                push_secret_service_notice(c, chat_id, "Peer took a screenshot".to_owned(), date);
                msgs_dirty = true;
            }
            IncomingSecretEvent::ResendRequested {
                start_seq_no,
                end_seq_no,
            } => {
                log::warn!(
                    "secret chat {chat_id} requested resend seq {start_seq_no}..={end_seq_no} (ciphertext log not retained)"
                );
            }
            IncomingSecretEvent::GapDetected {
                start_seq_no,
                end_seq_no,
            } => {
                let action = DecryptedMessageAction::Resend(DecryptedMessageActionResend {
                    start_seq_no,
                    end_seq_no,
                });
                send_rekey_action(c, pos, chat_id, access_hash, action, now_secs);
            }
            IncomingSecretEvent::RekeyEvent(RekeyOutcome::SendAction(action)) => {
                send_rekey_action(c, pos, chat_id, access_hash, action, now_secs);
                need_rekey = false;
            }
            IncomingSecretEvent::Action(DecryptedMessageAction::RequestKey(req_key)) => {
                let mut priv_b = [0u8; 256];
                if fill_random(&mut priv_b).is_ok()
                    && let Ok(RekeyOutcome::SendAction(action)) =
                        c.secret_chats[pos].accept_rekey(req_key.exchange_id, &req_key.g_a, &priv_b)
                {
                    send_rekey_action(c, pos, chat_id, access_hash, action, now_secs);
                }
                priv_b.zeroize();
                need_rekey = false;
            }
            IncomingSecretEvent::DeleteMessages(ids) => {
                if let Some(list) = c.secret_messages.get_mut(&chat_id) {
                    list.retain(|m| !ids.contains(&m.id));
                    if list.is_empty() {
                        c.secret_messages.remove(&chat_id);
                    }
                }
                for id in ids {
                    c.secret_expiry_ms.remove(&(chat_id, id));
                    remove_media(&format!("sec_{chat_id}_{id}"));
                }
                msgs_dirty = true;
            }
            IncomingSecretEvent::FlushHistory => {
                if let Some(removed) = c.secret_messages.remove(&chat_id) {
                    for msg in removed {
                        remove_media(&format!("sec_{chat_id}_{}", msg.id));
                    }
                }
                c.secret_expiry_ms.retain(|&(cid, _), _| cid != chat_id);
                msgs_dirty = true;
            }
            IncomingSecretEvent::Typing(action) => {
                let label = secret_typing_label(&action);
                messaging::update_typing(c, ChatId::Secret(chat_id).stable_key(), label, now_ms);
            }
            _ => {}
        }
    }
    save_chats_logged(&c.secret_chats);
    if msgs_dirty {
        persist_secret_messages(c, chat_id);
    }
    if need_rekey {
        trigger_rekey(c, chat_id);
    }
    seed_secret_dialogs(c);
    c.mark_dirty();
    true
}

fn send_rekey_action(
    c: &mut TelegramClient,
    pos: usize,
    chat_id: i32,
    access_hash: i64,
    action: DecryptedMessageAction,
    now_secs: i32,
) {
    let act_id = random_i64();
    let mut entropy = [0u8; 64];
    if fill_random(&mut entropy).is_err() {
        return;
    }
    if let DecryptedMessageAction::CommitKey(commit) = action {
        let exchange_id = commit.exchange_id;
        let key_fingerprint = commit.key_fingerprint;
        match c.secret_chats[pos].encrypt_commit_key(
            exchange_id,
            key_fingerprint,
            act_id,
            &entropy,
            now_secs,
        ) {
            Ok(data) => {
                let req = functions::messages::SendEncryptedService {
                    peer: types::InputEncryptedChat {
                        chat_id,
                        access_hash,
                    },
                    random_id: act_id,
                    data,
                };
                c.send_rpc_tracked(
                    &req,
                    PendingRpc::SendEncryptedCommit {
                        chat_id,
                        exchange_id,
                        key_fingerprint,
                    },
                );
            }
            Err(err) => {
                log::warn!("secret chat {chat_id} encrypt_commit_key failed: {err}");
            }
        }
        return;
    }
    if let Ok(data) = c.secret_chats[pos].encrypt_action(action, act_id, &entropy, now_secs) {
        send_encrypted_service(c, chat_id, access_hash, act_id, data);
    }
}

pub(crate) fn on_rekey_commit_result(
    c: &mut TelegramClient,
    chat_id: i32,
    _exchange_id: i64,
    _key_fingerprint: i64,
) {
    if let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == chat_id) {
        if let Some(fp) = chat.confirm_rekey_commit() {
            log::info!("secret chat {chat_id} rotated key (fp {fp:#x})");
        } else {
            log::warn!("secret chat {chat_id} confirm_rekey_commit found no staged commit");
        }
        save_chats_logged(&c.secret_chats);
        c.mark_dirty();
    }
}

pub(crate) fn on_rekey_commit_error(c: &mut TelegramClient, chat_id: i32, _exchange_id: i64) {
    if let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == chat_id) {
        chat.abort_rekey_commit();
        save_chats_logged(&c.secret_chats);
        c.mark_dirty();
    }
}

pub(crate) fn on_secret_send_error(c: &mut TelegramClient, chat_id: i32, random_id: i64) {
    if let Some(list) = c.secret_messages.get_mut(&chat_id)
        && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
    {
        msg.delivery = DeliveryState::Failed;
        persist_secret_messages(c, chat_id);
        c.mark_dirty();
    }
}

fn mark_secret_messages_read_by_peer(
    c: &mut TelegramClient,
    chat_id: i32,
    ids: &[i64],
    now_ms: u64,
) -> bool {
    let mut changed = false;
    if let Some(list) = c.secret_messages.get_mut(&chat_id) {
        for msg in list {
            if msg.outgoing && ids.contains(&msg.id) {
                if msg.delivery != DeliveryState::Read {
                    msg.delivery = DeliveryState::Read;
                    changed = true;
                }
                if msg.ttl_seconds > 0 && !c.secret_expiry_ms.contains_key(&(chat_id, msg.id)) {
                    let deadline = now_ms.saturating_add(msg.ttl_seconds as u64 * 1_000);
                    c.secret_expiry_ms.insert((chat_id, msg.id), deadline);
                    msg.ttl_remaining_secs = Some(msg.ttl_seconds as u32);
                    changed = true;
                }
            }
        }
    }
    changed
}

fn ingest_decrypted_secret_message(
    c: &mut TelegramClient,
    chat_id: i32,
    random_id: i64,
    date: i32,
    msg: SecretMessage,
    enc_file: Option<&enums::EncryptedFile>,
    now_ms: u64,
) {
    let peer_name = c
        .secret_chats
        .iter()
        .find(|s| s.id().0 == chat_id)
        .and_then(|s| c.users.get(&s.peer_user_id()))
        .map_or_else(|| format!("Secret {chat_id}"), UserRecord::display_name);
    let (attachment, dl_target) = extract_secret_media(chat_id, random_id, &msg, enc_file);
    if let Some(target) = dl_target {
        let key = format!("sec_{chat_id}_{random_id}");
        c.media.enqueue_download(key, target);
    }
    let ttl = msg.ttl;
    let reply_preview = msg
        .reply_to_random_id
        .and_then(|rid| messaging::resolve_reply_preview(c, ChatId::Secret(chat_id), rid));
    let is_open = c.viewing(ChatId::Secret(chat_id));
    let chat_msg = ChatMessage {
        protected: true,
        comments: None,
        id: random_id,
        sender_id: c
            .secret_chats
            .iter()
            .find(|s| s.id().0 == chat_id)
            .map(|s| ChatId::User(s.peer_user_id())),
        sender_name: peer_name.clone(),
        outgoing: false,
        text: msg.text.clone(),
        entities: Vec::new(),
        date,
        time_label: format_time_label(date, unix_time_secs() as i32),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: msg.reply_to_random_id,
        reply_preview: reply_preview.map(Into::into),
        delivery: DeliveryState::Read,
        reactions: Vec::new(),
        attachment,
        ttl_seconds: ttl,
        ttl_remaining_secs: (ttl > 0).then_some(ttl as u32),
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    super::notifications::secret(c, chat_id, &peer_name, "Encrypted message");
    c.secret_messages.entry(chat_id).or_default().push(chat_msg);
    if is_open {
        // Message is viewed immediately; start TTL countdown and send ReadMessages ack.
        messaging::mark_secret_chat_read(c, chat_id);
        let _ = now_ms;
    } else if let Some(d) = c.dialogs.get_mut(&ChatId::Secret(chat_id).stable_key()) {
        d.unread_count = d.unread_count.saturating_add(1);
    }
    sync::recompute_folder_unreads(c);
}

pub(crate) fn send_secret_text(
    c: &mut TelegramClient,
    chat_id: i32,
    text: String,
    reply_to_id: Option<i64>,
    random_id: i64,
    now_secs: i32,
) -> Result<(), String> {
    let Some(pos) = c.secret_chats.iter().position(|s| s.id().0 == chat_id) else {
        return Err("This secret chat is unavailable.".into());
    };
    let ttl = c.secret_chats[pos].ttl_seconds();
    let access_hash = c.secret_chats[pos].access_hash();
    let mut entropy = [0u8; 64];
    fill_random(&mut entropy).map_err(|_| "Could not prepare the secret message.")?;
    let secret_msg = SecretMessage {
        random_id,
        ttl,
        text: text.clone(),
        media: None,
        entities: None,
        reply_to_random_id: reply_to_id,
        grouped_id: None,
        silent: false,
        no_webpage: false,
    };
    let data = c.secret_chats[pos]
        .encrypt_message(secret_msg, &entropy, now_secs)
        .map_err(|err| err.to_string())?;
    let req = functions::messages::SendEncrypted {
        silent: false,
        peer: types::InputEncryptedChat {
            chat_id,
            access_hash,
        },
        random_id,
        data,
    };
    save_chats_logged(&c.secret_chats);
    super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SendEncrypted { chat_id, random_id },
    )?;
    let reply_preview = reply_to_id
        .and_then(|rid| messaging::resolve_reply_preview(c, ChatId::Secret(chat_id), rid));
    let local = ChatMessage {
        protected: true,
        comments: None,
        id: random_id,
        sender_id: c.session.user_id.map(ChatId::User),
        sender_name: "You".to_owned(),
        outgoing: true,
        text,
        entities: Vec::new(),
        date: now_secs,
        time_label: format_time_label(now_secs, now_secs),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id,
        reply_preview: reply_preview.map(Into::into),
        delivery: DeliveryState::Pending,
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: ttl,
        ttl_remaining_secs: (ttl > 0).then_some(ttl as u32),
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    c.secret_messages.entry(chat_id).or_default().push(local);
    persist_secret_messages(c, chat_id);
    if c.secret_chats[pos].needs_rekey(now_secs) {
        trigger_rekey(c, chat_id);
    }
    seed_secret_dialogs(c);
    c.mark_dirty();
    Ok(())
}

pub(crate) fn send_uploaded_secret_media(
    c: &mut TelegramClient,
    input_file: enums::InputEncryptedFile,
    payload: UploadPayload,
) {
    let now_secs = unix_time_secs() as i32;
    let (chat_id, random_id, caption, media_res) = match payload {
        UploadPayload::SecretPhoto {
            chat_id,
            meta,
            dims,
            caption,
            random_id,
        } => (
            chat_id,
            random_id,
            caption.clone(),
            build_photo_media(
                &meta,
                PhotoDimensions {
                    thumb: &[],
                    thumb_w: 0,
                    thumb_h: 0,
                    width: dims.0,
                    height: dims.1,
                },
                caption,
            ),
        ),
        UploadPayload::SecretDocument {
            chat_id,
            meta,
            file_name,
            mime_type,
            caption,
            random_id,
        } => (
            chat_id,
            random_id,
            caption.clone(),
            build_document_media(
                &meta,
                DocumentDescriptor {
                    thumb: &[],
                    thumb_w: 0,
                    thumb_h: 0,
                    mime_type,
                    attributes: vec![SecretDocAttr::Filename(SecretFilenameAttr { file_name })],
                    caption,
                },
            ),
        ),
        UploadPayload::SecretVoice {
            chat_id,
            meta,
            duration_secs,
            waveform,
            random_id,
        } => (
            chat_id,
            random_id,
            String::new(),
            build_document_media(
                &meta,
                DocumentDescriptor {
                    thumb: &[],
                    thumb_w: 0,
                    thumb_h: 0,
                    mime_type: "audio/ogg".to_owned(),
                    attributes: vec![build_voice_note_attribute_packed(duration_secs, waveform)],
                    caption: String::new(),
                },
            ),
        ),
        _ => return,
    };
    let Ok(media) = media_res else {
        on_secret_send_error(c, chat_id, random_id);
        return;
    };
    let Some(pos) = c.secret_chats.iter().position(|s| s.id().0 == chat_id) else {
        return;
    };
    let mut entropy = [0u8; 64];
    if fill_random(&mut entropy).is_err() {
        on_secret_send_error(c, chat_id, random_id);
        return;
    }
    let secret_msg = SecretMessage {
        random_id,
        ttl: c.secret_chats[pos].ttl_seconds(),
        text: caption,
        media: Some(media),
        entities: None,
        reply_to_random_id: None,
        grouped_id: None,
        silent: false,
        no_webpage: false,
    };
    match c.secret_chats[pos].encrypt_message(secret_msg, &entropy, now_secs) {
        Ok(data) => {
            let access_hash = c.secret_chats[pos].access_hash();
            let req = functions::messages::SendEncryptedFile {
                silent: false,
                peer: types::InputEncryptedChat {
                    chat_id,
                    access_hash,
                },
                random_id,
                data,
                file: input_file,
            };
            c.send_rpc_tracked(&req, PendingRpc::SendEncryptedFile { chat_id, random_id });
            save_chats_logged(&c.secret_chats);
            if c.secret_chats[pos].needs_rekey(now_secs) {
                trigger_rekey(c, chat_id);
            }
            seed_secret_dialogs(c);
            c.mark_dirty();
        }
        Err(err) => {
            log::warn!("failed to encrypt secret media message: {err}");
            on_secret_send_error(c, chat_id, random_id);
        }
    }
}

pub(crate) fn send_notify_layer(c: &mut TelegramClient, chat_id: i32, fallback_hash: i64) {
    let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == chat_id) else {
        return;
    };
    let access_hash = if chat.access_hash() != 0 {
        chat.access_hash()
    } else {
        fallback_hash
    };
    let random_id = random_i64();
    let mut entropy = [0u8; 64];
    if fill_random(&mut entropy).is_ok()
        && let Ok(data) = chat.encrypt_notify_layer(random_id, &entropy, unix_time_secs() as i32)
    {
        send_encrypted_service(c, chat_id, access_hash, random_id, data);
    }
}

pub(crate) fn trigger_rekey(c: &mut TelegramClient, chat_id: i32) {
    let Some(chat) = c.secret_chats.iter_mut().find(|s| s.id().0 == chat_id) else {
        return;
    };
    let mut priv_a = [0u8; 256];
    let mut entropy = [0u8; 64];
    if fill_random(&mut priv_a).is_err() || fill_random(&mut entropy).is_err() {
        return;
    }
    let exchange_id = random_i64();
    let action_res = chat.start_rekey(exchange_id, &priv_a);
    priv_a.zeroize();
    if let Ok(action) = action_res {
        let act_id = random_i64();
        if let Ok(data) = chat.encrypt_action(action, act_id, &entropy, unix_time_secs() as i32) {
            let access_hash = chat.access_hash();
            send_encrypted_service(c, chat_id, access_hash, act_id, data);
            save_chats_logged(&c.secret_chats);
        }
    }
}

pub(crate) fn handle_report_screenshot(c: &mut TelegramClient, chat_id: i32) {
    let Some(pos) = c
        .secret_chats
        .iter()
        .position(|s| s.id().0 == chat_id && s.state() == SecretChatState::Active)
    else {
        return;
    };
    let access_hash = c.secret_chats[pos].access_hash();
    let random_ids: Vec<i64> = c
        .secret_messages
        .get(&chat_id)
        .map_or_default(|list| list.iter().rev().take(16).map(|m| m.id).collect());
    let action =
        DecryptedMessageAction::ScreenshotMessages(DecryptedMessageActionScreenshotMessages {
            random_ids,
        });
    let now_secs = unix_time_secs() as i32;
    send_rekey_action(c, pos, chat_id, access_hash, action, now_secs);
    push_secret_service_notice(c, chat_id, "You took a screenshot".to_owned(), now_secs);
    persist_secret_messages(c, chat_id);
    seed_secret_dialogs(c);
    c.mark_dirty();
}

pub(crate) fn send_encrypted_service(
    c: &mut TelegramClient,
    chat_id: i32,
    access_hash: i64,
    random_id: i64,
    data: Vec<u8>,
) {
    send_service_tracked(
        c,
        chat_id,
        access_hash,
        random_id,
        data,
        PendingRpc::SendEncryptedService,
    );
}

pub(super) fn send_service_tracked(
    c: &mut TelegramClient,
    chat_id: i32,
    access_hash: i64,
    random_id: i64,
    data: Vec<u8>,
    pending: PendingRpc,
) {
    let req = functions::messages::SendEncryptedService {
        peer: types::InputEncryptedChat {
            chat_id,
            access_hash,
        },
        random_id,
        data,
    };
    c.send_rpc_tracked(&req, pending);
}

fn push_secret_service_notice(c: &mut TelegramClient, chat_id: i32, text: String, date: i32) {
    let msg = ChatMessage {
        protected: true,
        comments: None,
        id: random_i64(),
        sender_id: None,
        sender_name: String::new(),
        outgoing: false,
        text,
        entities: Vec::new(),
        date,
        time_label: format_time_label(date, unix_time_secs() as i32),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: true,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    c.secret_messages.entry(chat_id).or_default().push(msg);
}

pub(crate) fn tick_secret_ttl(c: &mut TelegramClient, now_ms: u64) {
    let mut expired = Vec::new();
    let mut changed = false;
    for (&(chat_id, msg_id), &deadline) in &c.secret_expiry_ms {
        let rem_secs = deadline.saturating_sub(now_ms).div_ceil(1_000) as u32;
        if rem_secs == 0 {
            expired.push((chat_id, msg_id));
        } else if let Some(list) = c.secret_messages.get_mut(&chat_id)
            && let Some(msg) = list.iter_mut().find(|m| m.id == msg_id)
            && msg.ttl_remaining_secs != Some(rem_secs)
        {
            msg.ttl_remaining_secs = Some(rem_secs);
            changed = true;
        }
    }
    let mut touched_chats = Vec::new();
    for (chat_id, msg_id) in expired {
        c.secret_expiry_ms.remove(&(chat_id, msg_id));
        remove_media(&format!("sec_{chat_id}_{msg_id}"));
        if let Some(list) = c.secret_messages.get_mut(&chat_id) {
            list.retain(|m| m.id != msg_id);
            if list.is_empty() {
                c.secret_messages.remove(&chat_id);
            }
        }
        if !touched_chats.contains(&chat_id) {
            touched_chats.push(chat_id);
        }
        changed = true;
    }
    for chat_id in touched_chats {
        persist_secret_messages(c, chat_id);
    }
    if changed {
        seed_secret_dialogs(c);
        c.mark_dirty();
    }
}

fn upsert_secret_chat(c: &mut TelegramClient, chat: SecretChat) {
    if let Some(existing) = c.secret_chats.iter_mut().find(|s| s.id() == chat.id()) {
        *existing = chat;
    } else {
        c.secret_chats.push(chat);
    }
}

pub(crate) fn seed_secret_dialogs(c: &mut TelegramClient) {
    let now_secs = unix_time_secs() as i32;
    for req in c.pending_secret_accepts.values() {
        let cid = ChatId::Secret(req.id);
        let key = cid.stable_key();
        let title = c
            .users
            .get(&req.admin_id)
            .map_or_else(|| format!("Secret #{}", req.id), UserRecord::display_name);
        c.dialogs.insert(
            key,
            DialogSummary {
                id: cid,
                title,
                username: None,
                preview: "Incoming secret chat request".to_owned(),
                preview_thumb_bytes: None,
                time_label: format_time_label(req.date, now_secs),
                last_date: req.date,
                unread_count: 1,
                unread_mark: false,
                unread_mentions_count: 0,
                unread_reactions_count: 0,
                pinned: false,
                muted: c.mutes.muted(cid, None, now_secs),
                online: false,
                activity_label: None,
                is_secret: true,
                secret_status: Some("Incoming request".to_owned()),
                pending_secret_request: true,
                draft: None,
                avatar_color: (key.unsigned_abs() % 8) as u8,
                avatar_bytes: None,
                folder_id: 0,
                supports_calls: false,
                access_hash: req.access_hash,
                is_channel: false,
                can_post: false,
                verified: false,
                status_subtitle: "End-to-end encrypted".to_owned(),
            },
        );
    }
    for chat in &c.secret_chats {
        let cid = ChatId::Secret(chat.id().0);
        let key = cid.stable_key();
        let title = c.users.get(&chat.peer_user_id()).map_or_else(
            || format!("Secret #{}", chat.id().0),
            UserRecord::display_name,
        );
        let status = match chat.state() {
            SecretChatState::Active => "Active",
            SecretChatState::WaitingDhConfig
            | SecretChatState::Requested
            | SecretChatState::WaitingAccept => "Waiting for peer",
            SecretChatState::Discarded => "Discarded",
        };
        let last_msg = c
            .secret_messages
            .get(&chat.id().0)
            .and_then(|list| list.last());
        let (preview, last_date) = last_msg.map_or_else(
            || (status.to_owned(), chat.key_created_at()),
            |m| (message_preview(m), m.date),
        );
        let unread = c.dialogs.get(&key).map_or(0, |d| d.unread_count);
        let draft = c.drafts.get(&key).cloned();
        c.dialogs.insert(
            key,
            DialogSummary {
                id: cid,
                title,
                username: None,
                preview,
                preview_thumb_bytes: None,
                time_label: format_time_label(last_date, now_secs),
                last_date,
                unread_count: unread,
                unread_mark: false,
                unread_mentions_count: 0,
                unread_reactions_count: 0,
                pinned: false,
                muted: c.mutes.muted(cid, None, now_secs),
                online: false,
                activity_label: None,
                is_secret: true,
                secret_status: Some(status.to_owned()),
                pending_secret_request: false,
                draft,
                avatar_color: (key.unsigned_abs() % 8) as u8,
                avatar_bytes: None,
                folder_id: 0,
                supports_calls: false,
                access_hash: chat.access_hash(),
                is_channel: false,
                can_post: matches!(chat.state(), SecretChatState::Active),
                verified: false,
                status_subtitle: "End-to-end encrypted".to_owned(),
            },
        );
    }
}

pub(crate) fn build_secret_info(c: &TelegramClient, chat_id: i32) -> Option<SecretChatInfo> {
    if let Some(req) = c.pending_secret_accepts.get(&chat_id) {
        let peer_name = c
            .users
            .get(&req.admin_id)
            .map_or_else(|| format!("Secret #{chat_id}"), UserRecord::display_name);
        return Some(SecretChatInfo {
            chat_id,
            peer_name,
            state_label: "Incoming request".to_owned(),
            layer: 0,
            peer_layer: 0,
            ttl_seconds: 0,
            messages_since_rekey: 0,
            hex_fingerprint: String::new(),
            identicon: None,
            is_active: false,
        });
    }
    let chat = c.secret_chats.iter().find(|s| s.id().0 == chat_id)?;
    let peer_name = c
        .users
        .get(&chat.peer_user_id())
        .map_or_else(|| format!("Secret #{chat_id}"), UserRecord::display_name);
    let state_label = match chat.state() {
        SecretChatState::Active => "Active",
        SecretChatState::WaitingDhConfig
        | SecretChatState::Requested
        | SecretChatState::WaitingAccept => "Waiting for peer",
        SecretChatState::Discarded => "Discarded",
    };
    Some(SecretChatInfo {
        chat_id,
        peer_name,
        state_label: state_label.to_owned(),
        layer: chat.layer(),
        peer_layer: chat.peer_layer(),
        ttl_seconds: chat.ttl_seconds(),
        messages_since_rekey: chat.messages_since_rekey(),
        hex_fingerprint: chat.hex_fingerprint().unwrap_or_default(),
        identicon: chat.identicon_grid(),
        is_active: chat.state() == SecretChatState::Active,
    })
}

pub(crate) fn save_chats_logged(chats: &[SecretChat]) {
    if let Err(err) = save_secrets(chats) {
        log::warn!("failed to save secret chats: {err}");
    }
}

fn secret_typing_label(action: &crangram_tl::secret::enums::SendMessageAction) -> Option<String> {
    match action {
        crangram_tl::secret::enums::SendMessageAction::SendMessageTypingAction(_) => {
            Some("typing...".to_owned())
        }
        crangram_tl::secret::enums::SendMessageAction::SendMessageRecordAudioAction(_) => {
            Some("recording voice...".to_owned())
        }
        crangram_tl::secret::enums::SendMessageAction::SendMessageUploadAudioAction(_) => {
            Some("sending voice...".to_owned())
        }
        crangram_tl::secret::enums::SendMessageAction::SendMessageUploadPhotoAction(_) => {
            Some("sending photo...".to_owned())
        }
        crangram_tl::secret::enums::SendMessageAction::SendMessageUploadDocumentAction(_) => {
            Some("sending file...".to_owned())
        }
        _ => None,
    }
}

fn extract_secret_media(
    chat_id: i32,
    message_id: i64,
    msg: &SecretMessage,
    enc_file: Option<&enums::EncryptedFile>,
) -> (Option<MessageAttachment>, Option<DownloadTarget>) {
    let Some(ref media) = msg.media else {
        return (None, None);
    };
    let file_info = enc_file.and_then(|ef| match ef {
        enums::EncryptedFile::EncryptedFile(f) => Some((f.id, f.access_hash, f.dc_id as i16)),
        enums::EncryptedFile::Empty(_) => None,
    });
    match media {
        SecretDecryptedMedia::PhotoV45(p) => {
            let target = if p.key.len() == 32 && p.iv.len() == 32 {
                let mut key = [0u8; 32];
                let mut iv = [0u8; 32];
                key.copy_from_slice(&p.key);
                iv.copy_from_slice(&p.iv);
                file_info.map(|(file_id, access_hash, dc_id)| DownloadTarget::SecretFile {
                    chat_id,
                    message_id,
                    file_id,
                    access_hash,
                    dc_id,
                    meta: EncryptedMediaMeta {
                        key,
                        iv,
                        key_fingerprint: crangram_crypto::encrypted_file_key_fingerprint(&key, &iv),
                        original_size: p.size.max(0) as usize,
                    },
                    is_photo: true,
                    is_voice: false,
                })
            } else {
                None
            };
            let thumb =
                (!p.thumb.is_empty()).then(|| crate::model::SharedBytes::from(p.thumb.as_slice()));
            let downloading = target.is_some();
            (
                Some(MessageAttachment::Photo {
                    bytes: thumb,
                    width: p.w,
                    height: p.h,
                    caption: p.caption.clone(),
                    still: if downloading {
                        crate::PhotoStill::Downloading
                    } else {
                        crate::PhotoStill::Preview
                    },
                    spoiler: false,
                }),
                target,
            )
        }
        SecretDecryptedMedia::DocumentV143(d) => {
            let mut file_name = "encrypted_file".to_owned();
            let mut voice_info: Option<(i32, Vec<f32>)> = None;
            for attr in &d.attributes {
                match attr {
                    SecretDocAttr::Filename(f) => file_name.clone_from(&f.file_name),
                    SecretDocAttr::AudioV46(a) if a.voice => {
                        let bars = a
                            .waveform
                            .as_deref()
                            .map_or_else(|| vec![0.2; 32], |raw| extract_waveform_bars(raw, 32));
                        voice_info = Some((a.duration, bars));
                    }
                    _ => {}
                }
            }
            let is_voice = voice_info.is_some();
            let target = if d.key.len() == 32 && d.iv.len() == 32 {
                let mut key = [0u8; 32];
                let mut iv = [0u8; 32];
                key.copy_from_slice(&d.key);
                iv.copy_from_slice(&d.iv);
                file_info.map(|(file_id, access_hash, dc_id)| DownloadTarget::SecretFile {
                    chat_id,
                    message_id,
                    file_id,
                    access_hash,
                    dc_id,
                    meta: EncryptedMediaMeta {
                        key,
                        iv,
                        key_fingerprint: crangram_crypto::encrypted_file_key_fingerprint(&key, &iv),
                        original_size: d.size.max(0) as usize,
                    },
                    is_photo: false,
                    is_voice,
                })
            } else {
                None
            };
            let attachment = if let Some((duration_secs, waveform)) = voice_info {
                MessageAttachment::VoiceNote {
                    duration_secs,
                    waveform,
                    playing: false,
                    progress: 0.0,
                    ogg_bytes: None,
                }
            } else {
                MessageAttachment::Document {
                    file_name,
                    mime_type: d.mime_type.clone(),
                    size_bytes: d.size,
                    downloaded: false,
                    downloading: target.is_some(),
                }
            };
            (Some(attachment), target)
        }
        SecretDecryptedMedia::GeoPoint(g) => (
            Some(MessageAttachment::GeoPoint {
                lat: g.lat,
                lon: g.long,
            }),
            None,
        ),
        _ => (None, None),
    }
}
