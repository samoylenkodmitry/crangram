//! Telegram Business shortcuts use a message namespace separate from history.
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions::messages, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, messaging, random_i64, sync, tracked_rpc};
use crate::{
    AuthStage, ChatId, DirtySlices, QuickReplyAction as Action, QuickReplyStatus as Status,
    ReplyPart, ReplyReview, ReplyShortcut, SendDeliveryMode, ShortcutId, updates,
};

pub(crate) enum Operation {
    List,
    AfterSave,
    Manage,
    Check(String),
    Inspect(ReplyShortcut),
    Save,
    Send,
}

fn publish(c: &mut TelegramClient, status: Status) {
    c.self_extended_profile.quick_replies.status = status;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn pending(c: &TelegramClient) -> bool {
    matches!(
        c.self_extended_profile.quick_replies.status,
        Status::Loading | Status::Uploading | Status::Saving | Status::Sending
    )
}

fn begin(c: &mut TelegramClient, request: &impl TlFunction, action: Operation) {
    c.quick_replies_seq = c.quick_replies_seq.wrapping_add(1);
    let status = match action {
        Operation::Save | Operation::Manage | Operation::AfterSave => Status::Saving,
        Operation::Send => Status::Sending,
        _ => Status::Loading,
    };
    let reply = PendingRpc::QuickReplies(c.quick_replies_seq, action);
    if tracked_rpc(&mut c.link, &mut c.pending_rpcs, request, reply).is_ok() {
        publish(c, status);
    } else {
        publish(c, Status::RefreshRequired);
    }
}

pub(super) fn dispatch(c: &mut TelegramClient, action: Action) {
    if !matches!(c.auth_stage, AuthStage::Authorized) || pending(c) {
        return;
    }
    let state = &c.self_extended_profile.quick_replies;
    let ready = matches!(state.status, Status::Ready | Status::Saved);
    match action {
        Action::Load => begin(c, &messages::GetQuickReplies { hash: 0 }, Operation::List),
        Action::Prepare(raw)
            if ready || matches!(&state.status, Status::Review(r) if r.shortcut.name == raw) =>
        {
            let name = raw.trim();
            let name = name.strip_prefix('/').unwrap_or(name);
            if name.is_empty() || name.contains('/') || name.contains(char::is_whitespace) {
                return publish(c, Status::Unavailable);
            }
            let request = messages::CheckQuickReplyShortcut {
                shortcut: name.to_owned(),
            };
            begin(c, &request, Operation::Check(name.to_owned()));
        }
        Action::Save { name, body } if matches!(&state.status, Status::Compose(checked) if *checked == name) =>
        {
            save(c, name, body);
        }
        Action::SaveFile {
            name,
            file_name,
            mime_type,
            bytes,
            caption,
        } if matches!(&state.status,Status::Compose(checked) if *checked==name) => {
            if bytes.is_empty()
                || file_name.trim().is_empty()
                || file_name.contains(['/', '\\'])
                || file_name.contains(char::is_control)
            {
                return publish(c, Status::Unavailable);
            }
            let seq = c.quick_replies_seq.wrapping_add(1);
            let upload = crate::media::NewUpload {
                file_name: file_name.clone(),
                bytes,
                payload: crate::media::UploadPayload::QuickReplyDocument {
                    seq,
                    name,
                    file_name,
                    mime_type,
                    caption,
                },
            };
            if c.media.enqueue_upload(upload).is_err() {
                return publish(c, Status::RefreshRequired);
            }
            c.quick_replies_seq = seq;
            publish(c, Status::Uploading);
        }
        Action::RemovePart { review, id }
            if matches!(&state.status,Status::Review(shown) if *shown==review)
                && state.entries.contains(&review.shortcut)
                && review.parts.len() > 1
                && review.parts.iter().any(|part| part.id == id) =>
        {
            let request = messages::DeleteQuickReplyMessages {
                shortcut_id: review.shortcut.id.0,
                id: vec![id],
            };
            begin(c, &request, Operation::Save);
        }
        Action::Inspect(id) if ready => {
            if let Some(shortcut) = state.entries.iter().find(|s| s.id == id) {
                let request = messages::GetQuickReplyMessages {
                    shortcut_id: id.0,
                    id: None,
                    hash: 0,
                };
                let op = Operation::Inspect(shortcut.clone());
                begin(c, &request, op);
            }
        }
        Action::Manage { review, change } if matches!(&state.status, Status::Review(shown) if *shown == review) =>
        {
            manage(c, review.shortcut, change);
        }
        Action::Send { chat, review } if matches!(&state.status, Status::Review(shown) if *shown == review) =>
        {
            send(c, chat, review);
        }
        _ => {}
    }
}

fn manage(c: &mut TelegramClient, shortcut: ReplyShortcut, change: crate::ShortcutChange) {
    use crate::ShortcutChange;
    let entries = &c.self_extended_profile.quick_replies.entries;
    let Some(index) = entries.iter().position(|entry| *entry == shortcut) else {
        return;
    };
    let shortcut_id = shortcut.id.0;
    match change {
        ShortcutChange::Rename(raw) => {
            let Some(name) = shortcut.replacement_name(entries, &raw) else {
                return;
            };
            let req = messages::EditQuickReplyShortcut {
                shortcut_id,
                shortcut: name.to_owned(),
            };
            begin(c, &req, Operation::Manage);
        }
        ShortcutChange::Delete => {
            begin(
                c,
                &messages::DeleteQuickReplyShortcut { shortcut_id },
                Operation::Manage,
            );
        }
        ShortcutChange::MoveEarlier | ShortcutChange::MoveLater => {
            let Some(target) = (if change == ShortcutChange::MoveEarlier {
                index.checked_sub(1)
            } else {
                index.checked_add(1).filter(|next| *next < entries.len())
            }) else {
                return;
            };
            let mut order: Vec<_> = entries.iter().map(|e| e.id.0).collect();
            order.swap(index, target);
            begin(
                c,
                &messages::ReorderQuickReplies { order },
                Operation::Manage,
            );
        }
    }
}

fn save(c: &mut TelegramClient, name: String, body: String) {
    let parsed = crate::parse_markdown(&body);
    if parsed.text.trim().is_empty() {
        return;
    }
    let shortcut = shortcut_input(c, name);
    let entities =
        crate::rich_text::encode_entities_with_users(&parsed.text, &parsed.entities, |id| {
            c.input_user_for(id)
        });
    let mut request = messaging::text_request(
        enums::InputPeer::Self_(types::InputPeerSelf),
        parsed.text,
        entities,
        None,
        random_i64(),
        SendDeliveryMode::Normal,
    );
    request.clear_draft = false;
    request.quick_reply_shortcut = Some(shortcut);
    begin(c, &request, Operation::Save);
}

fn shortcut_input(c: &TelegramClient, name: String) -> enums::InputQuickReplyShortcut {
    let entries = &c.self_extended_profile.quick_replies.entries;
    match entries.iter().find(|s| s.name == name) {
        Some(s) => enums::InputQuickReplyShortcut::Id(types::InputQuickReplyShortcutId {
            shortcut_id: s.id.0,
        }),
        None => enums::InputQuickReplyShortcut::InputQuickReplyShortcut(
            types::InputQuickReplyShortcut { shortcut: name },
        ),
    }
}

pub(super) fn uploaded(
    c: &mut TelegramClient,
    seq: u64,
    name: String,
    media: enums::InputMedia,
    caption: &str,
) {
    if seq != c.quick_replies_seq
        || c.self_extended_profile.quick_replies.status != Status::Uploading
    {
        return;
    }
    let Some(owner) = c
        .session
        .user_id
        .filter(|_| matches!(c.auth_stage, AuthStage::Authorized))
    else {
        return publish(c, Status::RefreshRequired);
    };
    let Some(mut request) = super::transfers::upload_request(
        c,
        ChatId::User(owner),
        media,
        caption,
        random_i64(),
        None,
    ) else {
        return publish(c, Status::RefreshRequired);
    };
    request.send_as = None;
    request.quick_reply_shortcut = Some(shortcut_input(c, name));
    begin(c, &request, Operation::Save);
}

fn send(c: &mut TelegramClient, chat: ChatId, review: ReplyReview) {
    let ChatId::User(id) = chat else { return };
    if !c.viewing(chat)
        || !chat.is_other_user(c.session.user_id)
        || c.users.get(&id).is_some_and(|user| user.is_bot)
    {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let request = messages::SendQuickReplyMessages {
        peer,
        shortcut_id: review.shortcut.id.0,
        id: review.parts.iter().map(|part| part.id).collect(),
        random_id: review.parts.iter().map(|_| random_i64()).collect(),
    };
    begin(c, &request, Operation::Send);
}

fn list(c: &mut TelegramClient, body: &[u8], saved: bool) -> Option<Status> {
    let response = types::messages::QuickReplies::from_bytes(body).ok()?;
    let entries = response
        .quick_replies
        .into_iter()
        .map(|item| {
            let count = usize::try_from(item.count).ok()?;
            (count > 0 && !item.shortcut.is_empty()).then_some(ReplyShortcut {
                id: ShortcutId(item.shortcut_id),
                name: item.shortcut,
                count,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    c.self_extended_profile.quick_replies.entries = entries.into();
    Some(if saved { Status::Saved } else { Status::Ready })
}

fn review(c: &TelegramClient, body: &[u8], shortcut: ReplyShortcut) -> Option<Status> {
    let rows = match enums::messages::Messages::from_bytes(body).ok()? {
        enums::messages::Messages::Messages(data) => data.messages,
        enums::messages::Messages::Slice(data)
            if usize::try_from(data.count).ok()? == shortcut.count =>
        {
            data.messages
        }
        _ => return None,
    };
    // An empty vector tells Telegram to send everything. Never submit a partial review.
    if rows.is_empty() || rows.len() != shortcut.count {
        return None;
    }
    let now = unix_time_secs() as i32;
    let mut parts = Vec::with_capacity(rows.len());
    for row in &rows {
        let enums::Message::Message(raw) = row else {
            return None;
        };
        if raw.id <= 0 || raw.quick_reply_shortcut_id != Some(shortcut.id.0) {
            return None;
        }
        let text = updates::draft_markup(&raw.message, raw.entities.as_deref());
        let media = if raw.media.is_some() {
            let parsed = updates::extract_chat_message(row, &c.users, &c.chats, now)?;
            // Dialog previews can replace the media type with its caption. Here
            // the sender reviews the caption separately from the attachment.
            let label = match &parsed.message.attachment {
                Some(crate::MessageAttachment::Photo { .. }) => "Photo".to_owned(),
                Some(crate::MessageAttachment::LivePhoto { .. }) => "Live Photo".to_owned(),
                attachment => updates::attachment_preview(attachment),
            };
            if label.is_empty() {
                return None;
            }
            Some(label)
        } else {
            None
        };
        if text.trim().is_empty() && media.is_none() {
            return None;
        }
        parts.push(ReplyPart {
            id: raw.id,
            text,
            media,
        });
    }
    parts.sort_unstable_by_key(|part| part.id);
    if parts.windows(2).any(|pair| pair[0].id == pair[1].id) {
        return None;
    }
    Some(Status::Review(ReplyReview {
        shortcut,
        parts: parts.into(),
    }))
}

pub(super) fn receive(
    c: &mut TelegramClient,
    seq: u64,
    action: Operation,
    body: &[u8],
    now_ms: u64,
) {
    if c.quick_replies_seq != seq || !pending(c) {
        return;
    }
    let next = match action {
        Operation::List | Operation::AfterSave => {
            list(c, body, matches!(action, Operation::AfterSave))
        }
        Operation::Manage => {
            if matches!(bool::from_bytes(body), Ok(true)) {
                return begin(
                    c,
                    &messages::GetQuickReplies { hash: 0 },
                    Operation::AfterSave,
                );
            }
            None
        }
        Operation::Inspect(shortcut) => review(c, body, shortcut),
        Operation::Check(name) => match bool::from_bytes(body) {
            Ok(true) => Some(Status::Compose(name)),
            Ok(false) => Some(Status::Unavailable),
            Err(_) => None,
        },
        Operation::Save | Operation::Send => {
            let Ok(updates) = enums::Updates::from_bytes(body) else {
                return publish(c, Status::RefreshRequired);
            };
            let uncertain = matches!(updates, enums::Updates::TooLong(_));
            sync::process_updates(c, updates, now_ms);
            if uncertain {
                return publish(c, Status::RefreshRequired);
            }
            if matches!(action, Operation::Save) {
                return begin(
                    c,
                    &messages::GetQuickReplies { hash: 0 },
                    Operation::AfterSave,
                );
            }
            Some(Status::Sent)
        }
    };
    publish(c, next.unwrap_or(Status::RefreshRequired));
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64, error: &str) {
    if seq == c.quick_replies_seq && pending(c) {
        publish(
            c,
            match error {
                "PREMIUM_ACCOUNT_REQUIRED" | "BUSINESS_ACCOUNT_REQUIRED" => {
                    Status::SubscriptionRequired
                }
                "QUICK_REPLIES_TOO_MUCH" | "REPLY_MESSAGES_TOO_MUCH" | "SHORTCUT_INVALID" => {
                    Status::Unavailable
                }
                _ => Status::RefreshRequired,
            },
        );
    }
}

pub(super) fn invalidate(c: &mut TelegramClient) {
    if !matches!(
        c.self_extended_profile.quick_replies.status,
        Status::Unloaded | Status::Saving | Status::Sending
    ) {
        publish(c, Status::RefreshRequired);
    }
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    if pending(c) {
        publish(c, Status::RefreshRequired);
    } else {
        invalidate(c);
    }
}
