//! Confirm against the exact queued message the user selected.

use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    ClientCommand, OutboxStatus, ScheduledAction, ScheduledMessage, client::DraftTarget,
};

use crate::data::TelegramRepository;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    SendNow(ScheduledMessage),
    Delete(ScheduledMessage),
    Reschedule(ScheduledMessage),
}

impl Selection {
    pub(crate) fn message(&self) -> &ScheduledMessage {
        match self {
            Self::SendNow(row) | Self::Delete(row) | Self::Reschedule(row) => row,
        }
    }
}

pub(crate) struct OutboxViewModel {
    _scope: MainScope,
    target: DraftTarget,
    telegram: TelegramRepository,
    selection: MutableStateFlow<Option<Selection>>,
}

impl OutboxViewModel {
    pub(crate) fn new(scope: MainScope, target: DraftTarget, telegram: TelegramRepository) -> Self {
        Self {
            _scope: scope,
            target,
            telegram,
            selection: MutableStateFlow::new(None),
        }
    }

    pub(crate) fn selection(&self) -> StateFlow<Option<Selection>> {
        self.selection.as_state_flow()
    }

    pub(crate) fn on_select(&self, selection: Option<Selection>) {
        self.selection.set(selection);
    }

    pub(crate) fn on_close(&self) {
        self.dispatch(ScheduledAction::Close);
    }

    pub(crate) fn on_refresh(&self) {
        self.selection.set(None);
        self.dispatch(ScheduledAction::Refresh);
    }

    pub(crate) fn on_confirm(&self, time: Option<i32>) {
        let Some(choice) = self.selection.value() else {
            return;
        };
        self.selection.set(None);
        if !self.telegram.outbox().value().is_some_and(|view| {
            view.chat == self.target.chat
                && view.topic_id == self.target.topic_id
                && view.status == OutboxStatus::Ready
                && view.messages.contains(choice.message())
        }) {
            return;
        }
        let id = choice.message().id;
        match (choice, time) {
            (Selection::SendNow(_), None) => self.dispatch(ScheduledAction::SendNow(id)),
            (Selection::Delete(_), None) => self.dispatch(ScheduledAction::Delete(id)),
            (Selection::Reschedule(_), Some(at)) => {
                self.dispatch(ScheduledAction::Reschedule(id, at));
            }
            _ => {}
        }
    }

    fn dispatch(&self, action: ScheduledAction) {
        if self.telegram.outbox().value().is_some_and(|view| {
            view.chat == self.target.chat && view.topic_id == self.target.topic_id
        }) {
            self.telegram
                .dispatch(ClientCommand::Scheduled(self.target.chat, action));
        }
    }
}
