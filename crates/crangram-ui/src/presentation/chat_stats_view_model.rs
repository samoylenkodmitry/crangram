// Store-scoped ViewModel for channel/supergroup statistics and public post forwards (G10).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{ChatId, ChatStatsState, ClientCommand, PublicForwardEntry, StatsGraphSlot};

use crate::data::TelegramRepository;

pub(crate) struct ChatStatsViewModel {
    telegram: TelegramRepository,
}

impl ChatStatsViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<ChatStatsState>> {
        self.telegram.chat_stats()
    }

    pub(crate) fn on_open(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::OpenChatStats { chat });
    }

    pub(crate) fn on_revenue(&self, chat: ChatId, unit: crangram_client::RevenueUnit) {
        self.telegram
            .dispatch(ClientCommand::LoadChannelRevenue(chat, unit));
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseChatStats);
    }

    pub(crate) fn on_load_async_graph(&self, slot: StatsGraphSlot, token: String) {
        self.telegram
            .dispatch(ClientCommand::LoadStatsAsyncGraph { slot, token });
    }

    pub(crate) fn on_open_message_stats(&self, chat: ChatId, message_id: i32) {
        self.telegram
            .dispatch(ClientCommand::OpenMessageStats { chat, message_id });
    }

    pub(crate) fn on_load_more_forwards(&self, chat: ChatId, message_id: i32) {
        self.telegram
            .dispatch(ClientCommand::LoadMorePublicForwards { chat, message_id });
    }

    pub(crate) fn on_close_message_stats(&self) {
        self.telegram.dispatch(ClientCommand::CloseMessageStats);
    }

    pub(crate) fn on_open_forward(&self, entry: &PublicForwardEntry) {
        self.telegram.dispatch(ClientCommand::CloseChatStats);
        self.telegram.dispatch(ClientCommand::CloseChatInfo);
        if let Some(username) = entry.channel_username.as_deref().filter(|u| !u.is_empty()) {
            self.telegram
                .dispatch(ClientCommand::OpenTelegramLink(format!(
                    "https://t.me/{username}/{}",
                    entry.message_id
                )));
        } else {
            self.telegram
                .dispatch(ClientCommand::OpenChat(Some(entry.chat_id)));
        }
    }
}
