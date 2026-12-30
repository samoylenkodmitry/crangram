use super::{MediaObjectId, TelegramClient, downloads};
use crate::model::{ChatId, ExportContent, MediaExport, MessageAttachment};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExportOrigin {
    account: Option<i64>,
    attachment: Option<Attachment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Attachment {
    chat: ChatId,
    message_id: i64,
    object: Option<MediaObjectId>,
}

pub(super) fn queue(
    client: &mut TelegramClient,
    file_name: String,
    content: ExportContent,
    message: Option<(ChatId, i64)>,
) {
    let attachment = message.map(|(chat, message_id)| Attachment {
        chat,
        message_id,
        object: client
            .message_media_ids
            .get(&(chat.stable_key(), message_id))
            .copied(),
    });
    client.pending_export = Some(MediaExport {
        file_name,
        content,
        origin: ExportOrigin {
            account: client.session.user_id,
            attachment,
        },
    });
}

pub(super) fn allowed(client: &TelegramClient, export: &MediaExport) -> bool {
    if !client.app_lock.admits_content()
        || client.session.user_id.is_none()
        || client.session.user_id != export.origin.account
    {
        return false;
    }
    if let ExportContent::Gallery(photo, _) = &export.content {
        return client.can_export_photo(photo);
    }
    let Some(source) = &export.origin.attachment else {
        // The account archive has no individual message.
        return matches!(export.content, ExportContent::Bytes(_));
    };
    let Some(current) = downloads::exportable(client, source.chat, source.message_id) else {
        return false;
    };
    let key = (source.chat.stable_key(), source.message_id);
    if client.message_media_ids.get(&key) != source.object.as_ref() {
        return false;
    }
    match current {
        MessageAttachment::Photo {
            bytes, downloading, ..
        } => {
            !downloading
                && matches!(&export.content, ExportContent::Bytes(original) if bytes.as_ref() == Some(original))
        }
        _ => true,
    }
}
