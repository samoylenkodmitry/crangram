// Commands carry the target so a late callback cannot act on a different thread.

use coroflow::MainScope;
use crangram_client::{ClientCommand, DiscussionAction, DiscussionTarget};

use crate::data::TelegramRepository;

pub(crate) struct DiscussionViewModel {
    _scope: MainScope,
    target: DiscussionTarget,
    telegram: TelegramRepository,
}

impl DiscussionViewModel {
    pub(crate) fn new(
        scope: MainScope,
        target: DiscussionTarget,
        telegram: TelegramRepository,
    ) -> Self {
        Self {
            _scope: scope,
            target,
            telegram,
        }
    }

    pub(crate) fn on_action(&self, action: DiscussionAction) {
        self.telegram
            .dispatch(ClientCommand::Discussion(self.target, action));
    }

    pub(crate) fn on_send(&self, text: String) {
        if !text.trim().is_empty() {
            self.on_action(DiscussionAction::Send(text));
        }
    }
}
