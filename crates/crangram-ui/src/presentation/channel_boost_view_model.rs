//! One channel profile owns the review and its account-scoped slot list.
use coroflow::{MainScope, StateFlow};
use crangram_client::{BoostAction, ChannelBoost, ClientCommand};

use crate::data::TelegramRepository;

pub(crate) struct ChannelBoostViewModel {
    telegram: TelegramRepository,
}

impl ChannelBoostViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<Option<ChannelBoost>> {
        self.telegram.channel_boost()
    }

    pub(crate) fn on_action(&self, action: BoostAction) {
        self.telegram.dispatch(ClientCommand::ChannelBoost(action));
    }
}
