//! The same account shortcuts serve Settings and the private-chat attachment menu.
use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChatId, ClientCommand, QuickReplyAction as Action, SelfExtendedProfileState,
};

use crate::data::TelegramRepository;

pub(crate) struct QuickRepliesViewModel {
    _scope: MainScope,
    telegram: TelegramRepository,
    destination: Option<ChatId>,
}

impl QuickRepliesViewModel {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        destination: Option<ChatId>,
    ) -> Self {
        Self {
            _scope: scope,
            telegram,
            destination,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<SelfExtendedProfileState> {
        self.telegram.self_extended_profile()
    }

    pub(crate) fn destination(&self) -> Option<ChatId> {
        self.destination
    }

    pub(crate) fn on_action(&self, action: Action) {
        if let Action::Send { chat, .. } = &action
            && Some(*chat) != self.destination
        {
            return;
        }
        self.telegram.dispatch(ClientCommand::QuickReply(action));
    }
}
