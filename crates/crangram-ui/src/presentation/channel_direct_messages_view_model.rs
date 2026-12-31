// Store-scoped ViewModel for channel direct messages (monoforum inbox),
// free suggested posts, posting identities, and free inbox permissions (`G09`).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChannelDirectMessageKind, ChannelDirectMessagesState, ChannelInboxPermission, ChatId,
    ClientCommand, SendAsState, SuggestedPostDecision,
};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct ChannelDirectMessagesViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl ChannelDirectMessagesViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<ChannelDirectMessagesState>> {
        self.telegram.channel_direct_messages()
    }

    pub(crate) fn send_as(&self) -> StateFlow<Option<SendAsState>> {
        self.telegram.send_as()
    }

    pub(crate) fn on_close(&self) {
        self.telegram
            .dispatch(ClientCommand::CloseChannelDirectInbox);
    }

    pub(crate) fn on_set_permission(&self, channel: ChatId, permission: ChannelInboxPermission) {
        self.telegram
            .dispatch(ClientCommand::SetChannelInboxPermission {
                channel,
                permission,
            });
    }

    pub(crate) fn on_select_send_as(&self, chat: ChatId, peer: ChatId) {
        self.telegram
            .dispatch(ClientCommand::SelectSendAs { chat, peer });
    }

    pub(crate) fn on_open_thread(&self, peer: ChatId) {
        self.telegram
            .dispatch(ClientCommand::OpenChannelDirectThread { peer });
    }

    pub(crate) fn on_refresh_price(&self) {
        self.telegram
            .dispatch(ClientCommand::RefreshChannelMessagePrice);
    }

    pub(crate) fn on_confirm_message(
        &self,
        quote: crangram_client::ChannelMessageQuote,
        text: String,
    ) {
        self.telegram
            .dispatch(ClientCommand::ConfirmChannelMessage { quote, text });
    }

    pub(crate) fn on_send_message(
        &self,
        peer: ChatId,
        text: String,
        kind: ChannelDirectMessageKind,
    ) {
        self.telegram
            .dispatch(ClientCommand::SendChannelDirectMessage { peer, text, kind });
    }

    pub(crate) fn on_review_suggested_post(&self, msg_id: i32, decision: SuggestedPostDecision) {
        self.telegram
            .dispatch(ClientCommand::ReviewSuggestedPost { msg_id, decision });
    }
}
