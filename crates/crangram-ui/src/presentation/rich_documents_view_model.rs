// Store-scoped ViewModel for inline rich documents, Markdown document editing,
// and editable message inline buttons (`B07`).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{ChatId, ClientCommand, RichDocumentDraft, RichDocumentsState};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct RichDocumentsViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl RichDocumentsViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<RichDocumentsState>> {
        self.telegram.rich_documents()
    }

    pub(crate) fn on_close_reader(&self) {
        self.telegram.dispatch(ClientCommand::CloseRichDocument);
    }

    pub(crate) fn on_open_composer(&self, chat: ChatId, edit_message_id: Option<i64>) {
        self.telegram.dispatch(ClientCommand::OpenRichComposer {
            chat,
            edit_message_id,
        });
    }

    pub(crate) fn on_close_composer(&self) {
        self.telegram.dispatch(ClientCommand::CloseRichComposer);
    }

    pub(crate) fn on_send_rich_document(&self, draft: RichDocumentDraft) {
        self.telegram
            .dispatch(ClientCommand::SendRichDocument(draft));
    }

    pub(crate) fn on_edit_rich_document(
        &self,
        chat: ChatId,
        message_id: i64,
        draft: RichDocumentDraft,
    ) {
        self.telegram.dispatch(ClientCommand::EditRichDocument {
            chat,
            message_id,
            draft,
        });
    }
}
