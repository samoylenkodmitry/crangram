//! New file references for streams that play longer than their old reference is valid.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient};
use crate::{media::DownloadTarget, updates::extract_chat_message};

/// Asks the home data center for the message of each stream whose file reference expired.
pub(super) fn ask_for_expired(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    while let Some((job_id, target)) = c.media.next_expired_stream() {
        let message = match target {
            DownloadTarget::CloudDocument {
                chat,
                message_id,
                doc_id,
                ..
            } => Some((*chat, *message_id, *doc_id)),
            _ => None,
        };
        let request = message.and_then(|(chat, message_id, doc_id)| {
            let paid_item = super::paid_album::video_key(c, chat, message_id, doc_id);
            let request = functions::messages::GetHistory {
                peer: c.input_peer_for(chat)?,
                offset_id: i32::try_from(message_id).ok()?.checked_add(1)?,
                offset_date: 0,
                add_offset: 0,
                limit: 1,
                max_id: 0,
                min_id: 0,
                hash: 0,
            };
            Some((message_id, paid_item, request))
        });
        if let Some((message_id, paid_item, request)) = request {
            c.send_rpc_tracked(
                &request,
                PendingRpc::RenewFileReference {
                    job_id,
                    message_id,
                    paid_item,
                },
            );
        } else {
            c.media.fail_download(job_id);
        }
    }
}

/// Takes the message `message_id` and gives its file to the stream `job_id`.
pub(super) fn on_message(
    c: &mut TelegramClient,
    job_id: u64,
    message_id: i64,
    paid_item: Option<crate::PaidItem>,
    body: &[u8],
) {
    use enums::messages::Messages;
    let messages = match Messages::from_bytes(body) {
        Ok(Messages::Messages(found)) => found.messages,
        Ok(Messages::Slice(found)) => found.messages,
        Ok(Messages::ChannelMessages(found)) => found.messages,
        Ok(Messages::NotModified(_)) | Err(_) => Vec::new(),
    };
    let now_secs = unix_time_secs() as i32;
    let found = messages.iter().find_map(|message| {
        extract_chat_message(message, &c.users, &c.chats, now_secs)
            .filter(|found| found.message.id == message_id)
    });
    if let Some(key) = paid_item {
        let refreshed = found
            .as_ref()
            .and_then(|post| super::paid_album::renewed(c, key, &post.message));
        if let Some(target) = refreshed {
            c.media.renew_stream(job_id, target);
        } else {
            c.media.fail_download(job_id);
        }
        return;
    }
    let Some((chat, target)) = found.and_then(|found| Some((found.chat, found.deferred_download?)))
    else {
        c.media.fail_download(job_id);
        return;
    };
    c.pending_doc_downloads
        .insert((chat.stable_key(), message_id), target.clone());
    c.media.renew_stream(job_id, target);
}
