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

impl TelegramClient {
    pub(super) fn queue_export(
        &mut self,
        file_name: String,
        content: ExportContent,
        message: Option<(ChatId, i64)>,
    ) {
        let attachment = message.map(|(chat, message_id)| Attachment {
            chat,
            message_id,
            object: self
                .message_media_ids
                .get(&(chat.stable_key(), message_id))
                .copied(),
        });
        self.pending_export = Some(MediaExport {
            file_name,
            content,
            origin: ExportOrigin {
                account: self.session.user_id,
                attachment,
            },
        });
    }

    /// Rechecks the account and source at the platform handoff, even after the
    /// repository has consumed the pending export event.
    #[must_use]
    pub fn can_export(&self, export: &MediaExport) -> bool {
        if !self.app_lock.admits_content()
            || self.session.user_id.is_none()
            || self.session.user_id != export.origin.account
        {
            return false;
        }
        if let ExportContent::Gallery(photo, _) = &export.content {
            return self.can_export_photo(photo);
        }
        let Some(source) = &export.origin.attachment else {
            // The account archive has no individual message.
            return matches!(export.content, ExportContent::Bytes(_));
        };
        let Some(current) = downloads::exportable(self, source.chat, source.message_id) else {
            return false;
        };
        let key = (source.chat.stable_key(), source.message_id);
        if self.message_media_ids.get(&key) != source.object.as_ref() {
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
}
