// Store-scoped ViewModel for group welcome messages, temporary ephemeral group posts,
// and interactive ephemeral buttons (`G12`).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{ChatId, ClientCommand, EphemeralPostDraft, GroupEphemeralState};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct GroupEphemeralViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl GroupEphemeralViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<GroupEphemeralState>> {
        self.telegram.group_ephemeral()
    }

    pub(crate) fn on_close(&self) {
        self.telegram
            .dispatch(ClientCommand::CloseGroupEphemeralPanel);
    }

    pub(crate) fn on_send_post(&self, draft: EphemeralPostDraft) {
        self.telegram
            .dispatch(ClientCommand::SendEphemeralPost(draft));
    }

    pub(crate) fn on_edit_post(&self, msg_id: i32, draft: EphemeralPostDraft) {
        self.telegram
            .dispatch(ClientCommand::EditEphemeralPost { msg_id, draft });
    }

    pub(crate) fn on_delete_welcome(&self, chat: ChatId, msg_id: i32) {
        self.telegram
            .dispatch(ClientCommand::DeleteWelcomeMessage { chat, msg_id });
    }

    pub(crate) fn on_delete_all_welcome(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::DeleteAllWelcomeMessages { chat });
    }

    pub(crate) fn on_delete_temporary(
        &self,
        chat: ChatId,
        msg_id: i32,
        receiver_user_id: Option<i64>,
    ) {
        self.telegram
            .dispatch(ClientCommand::DeleteTemporaryEphemeralPost {
                chat,
                msg_id,
                receiver_user_id,
            });
    }

    pub(crate) fn on_invoke_callback(&self, chat: ChatId, msg_id: i32, data: Vec<u8>) {
        self.telegram
            .dispatch(ClientCommand::InvokeEphemeralCallback { chat, msg_id, data });
    }
}
