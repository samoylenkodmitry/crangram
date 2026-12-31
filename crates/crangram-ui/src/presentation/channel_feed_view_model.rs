//! Store-scoped ViewModel for Telegram's personalized channel feed (`L836`).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChannelFeedDensity, ChannelFeedState, ChannelFeedTab, ChatId, ClientCommand,
    FeedChannelVisibility, FeedPostFeedback,
};

use crate::data::TelegramRepository;

pub(crate) struct ChannelFeedViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl ChannelFeedViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        Self {
            telegram,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<ChannelFeedState>> {
        self.telegram.channel_feed()
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseChannelFeed);
    }

    pub(crate) fn on_select_tab(&self, tab: ChannelFeedTab) {
        self.telegram
            .dispatch(ClientCommand::SelectChannelFeedTab(tab));
    }

    pub(crate) fn on_set_density(&self, density: ChannelFeedDensity) {
        self.telegram
            .dispatch(ClientCommand::SetChannelFeedDensity(density));
    }

    pub(crate) fn on_post_feedback(&self, chat: ChatId, msg_id: i32, feedback: FeedPostFeedback) {
        self.telegram.dispatch(ClientCommand::SetFeedPostFeedback {
            chat,
            msg_id,
            feedback,
        });
    }

    pub(crate) fn on_toggle_category(&self, category_id: i32) {
        self.telegram
            .dispatch(ClientCommand::ToggleFeedInterestCategory(category_id));
    }

    pub(crate) fn on_set_channel_visibility(
        &self,
        chat: ChatId,
        visibility: FeedChannelVisibility,
    ) {
        self.telegram
            .dispatch(ClientCommand::SetFeedChannelVisibility { chat, visibility });
    }

    pub(crate) fn on_open_post(&self, chat: ChatId, msg_id: i32) {
        self.telegram.dispatch(ClientCommand::CloseChannelFeed);
        self.telegram.dispatch(ClientCommand::OpenChat(Some(chat)));
        self.telegram.dispatch(ClientCommand::JumpToMessage {
            chat,
            message_id: i64::from(msg_id),
        });
    }
}
