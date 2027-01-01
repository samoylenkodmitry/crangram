use super::{MediaObjectId, TelegramClient, downloads};
use crate::model::{ChatId, ExportContent, MediaExport, MessageAttachment};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExportOrigin {
    account: Option<crate::AccountKey>,
    attachment: Option<Attachment>,
    archive: Option<super::ArchiveSave>,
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
    stage(client, file_name, content, attachment, None);
}

pub(super) fn queue_archive(
    client: &mut TelegramClient,
    file_name: String,
    bytes: crate::SharedBytes,
    save: super::ArchiveSave,
) {
    stage(
        client,
        file_name,
        ExportContent::Bytes(bytes),
        None,
        Some(save),
    );
}

fn stage(
    client: &mut TelegramClient,
    file_name: String,
    content: ExportContent,
    attachment: Option<Attachment>,
    archive: Option<super::ArchiveSave>,
) {
    client.pending_export = Some(MediaExport {
        file_name,
        content,
        origin: ExportOrigin {
            account: client.session.account_key(),
            attachment,
            archive,
        },
    });
}

impl MediaExport {
    /// The handoff for this archive, if the export came from the account data screen.
    pub fn archive_save(&self) -> Option<super::ArchiveSave> {
        self.origin.archive.clone()
    }
}

pub(super) fn allowed(client: &TelegramClient, export: &MediaExport) -> bool {
    if !client.app_lock.admits_content()
        || export.origin.account.is_none()
        || client.session.account_key() != export.origin.account
    {
        return false;
    }
    if let ExportContent::Gallery(photo, _) = &export.content {
        return client.can_export_photo(photo);
    }
    if let Some(archive) = &export.origin.archive {
        return matches!(export.content, ExportContent::Bytes(_)) && archive.allowed(client);
    }
    let Some(source) = &export.origin.attachment else {
        return false;
    };
    let Some(current) = downloads::exportable(client, source.chat, source.message_id) else {
        return false;
    };
    let key = (source.chat.stable_key(), source.message_id);
    if client.message_media_ids.get(&key) != source.object.as_ref() {
        return false;
    }
    match current {
        MessageAttachment::Photo { .. } | MessageAttachment::LivePhoto { .. } => {
            matches!(&export.content, ExportContent::Bytes(original) if current.original_photo() == Some(original))
        }
        _ => true,
    }
}
