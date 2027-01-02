//! Confirm against the exact queued message the user selected.

use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    ClientCommand, OutboxStatus, ScheduleRepeat, ScheduledAction, ScheduledMessage,
    ScheduledUpload, client::DraftTarget,
};

use crate::data::TelegramRepository;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    Edit(ScheduledMessage),
    Discard(ScheduledMessage),
    SendNow(ScheduledMessage),
    Delete(ScheduledMessage),
    Reschedule(ScheduledMessage),
    Repeat(ScheduledMessage),
    ConfirmRepeat(ScheduledMessage, Option<ScheduleRepeat>),
}

impl Selection {
    pub(crate) fn message(&self) -> &ScheduledMessage {
        match self {
            Self::Edit(row)
            | Self::Discard(row)
            | Self::SendNow(row)
            | Self::Delete(row)
            | Self::Repeat(row)
            | Self::ConfirmRepeat(row, _)
            | Self::Reschedule(row) => row,
        }
    }
}

pub(crate) struct OutboxViewModel {
    _scope: MainScope,
    target: DraftTarget,
    telegram: TelegramRepository,
    selection: MutableStateFlow<Option<Selection>>,
    retiming: MutableStateFlow<Option<ScheduledUpload>>,
}

impl OutboxViewModel {
    pub(crate) fn new(scope: MainScope, target: DraftTarget, telegram: TelegramRepository) -> Self {
        Self {
            _scope: scope,
            target,
            telegram,
            selection: MutableStateFlow::new(None),
            retiming: MutableStateFlow::new(None),
        }
    }

    pub(crate) fn account(&self) -> StateFlow<Option<crangram_client::AccountProfile>> {
        self.telegram.profile()
    }

    pub(crate) fn selection(&self) -> StateFlow<Option<Selection>> {
        self.selection.as_state_flow()
    }

    pub(crate) fn on_queue_changed(&self, queue: Option<&crangram_client::ScheduledOutbox>) {
        let current = queue
            .filter(|view| view.chat == self.target.chat && view.topic_id == self.target.topic_id);
        if let Some(selection) = self.selection.value()
            && current.is_none_or(|view| !view.messages.contains(selection.message()))
        {
            self.selection.set(None);
        }
        if let Some(upload) = self.retiming.value()
            && current.is_none_or(|view| !view.uploads.contains(&upload))
        {
            self.retiming.set(None);
        }
    }

    pub(crate) fn on_select(&self, selection: Option<Selection>) {
        self.selection.set(selection);
    }

    pub(crate) fn retiming(&self) -> StateFlow<Option<ScheduledUpload>> {
        self.retiming.as_state_flow()
    }

    pub(crate) fn on_retime_upload(&self, original: Option<ScheduledUpload>) {
        self.selection.set(None);
        self.retiming.set(original);
    }

    pub(crate) fn on_pick_upload_time(&self, at: i32) {
        if let Some(original) = self.retiming.value() {
            self.retiming.set(None);
            self.dispatch(ScheduledAction::ResumeUpload {
                original,
                at: Some(at),
            });
        }
    }

    pub(crate) fn on_resume_upload(&self, original: ScheduledUpload) {
        self.dispatch(ScheduledAction::ResumeUpload { original, at: None });
    }

    pub(crate) fn on_discard_upload(&self, original: ScheduledUpload) {
        self.dispatch(ScheduledAction::DiscardUpload(original));
    }

    pub(crate) fn on_close(&self) {
        self.dispatch(ScheduledAction::Close);
    }

    pub(crate) fn on_refresh(&self) {
        if !matches!(self.selection.value(), Some(Selection::Edit(_))) {
            self.selection.set(None);
        }
        self.dispatch(ScheduledAction::Refresh);
    }

    fn ready(&self, row: &ScheduledMessage) -> bool {
        self.telegram.outbox().value().is_some_and(|view| {
            view.chat == self.target.chat
                && view.topic_id == self.target.topic_id
                && view.status == OutboxStatus::Ready
                && view.messages.contains(row)
        })
    }

    pub(crate) fn on_edit(&self, text: String) {
        if let Some(Selection::Edit(original)) = self.selection.value()
            && original
                .body
                .as_ref()
                .is_some_and(|body| body.accepts(&text))
            && self.ready(&original)
        {
            // Keep the field until Telegram replaces the original. A failed save can be retried.
            self.dispatch(ScheduledAction::Edit { original, text });
        }
    }

    fn accepts_repeat(&self, row: &ScheduledMessage, every: Option<ScheduleRepeat>) -> bool {
        row.can_edit_repeat()
            && row.repeat() != every
            && (every.is_none() || self.account().value().is_some_and(|p| p.premium))
    }

    pub(crate) fn on_repeat(&self, every: Option<ScheduleRepeat>) {
        if let Some(Selection::Repeat(row)) = self.selection.value() {
            let next = (self.ready(&row) && self.accepts_repeat(&row, every))
                .then_some(Selection::ConfirmRepeat(row, every));
            self.selection.set(next);
        }
    }

    pub(crate) fn on_confirm(&self, time: Option<i32>) {
        let Some(choice) = self.selection.value() else {
            return;
        };
        self.selection.set(None);
        if !self.ready(choice.message()) {
            return;
        }
        match (choice, time) {
            (Selection::ConfirmRepeat(original, every), None)
                if self.accepts_repeat(&original, every) =>
            {
                self.dispatch(ScheduledAction::SetRepeat { original, every });
            }
            (Selection::SendNow(row), None) => self.dispatch(ScheduledAction::SendNow(row)),
            (Selection::Discard(row), None) => self.dispatch(ScheduledAction::DiscardEdit(row)),
            (Selection::Delete(row), None) => self.dispatch(ScheduledAction::Delete(row)),
            (Selection::Reschedule(row), Some(at)) => {
                self.dispatch(ScheduledAction::Reschedule(row, at));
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

pub(crate) fn repeat_label(seconds: i32) -> &'static str {
    ScheduleRepeat::from_seconds(seconds).map_or("Repeats", period_label)
}

pub(crate) fn period_label(period: ScheduleRepeat) -> &'static str {
    match period {
        ScheduleRepeat::Daily => "Daily",
        ScheduleRepeat::Weekly => "Weekly",
        ScheduleRepeat::Fortnightly => "Every two weeks",
        ScheduleRepeat::Monthly => "Monthly",
        ScheduleRepeat::Quarterly => "Every three months",
        ScheduleRepeat::HalfYearly => "Twice a year",
        ScheduleRepeat::Yearly => "Yearly",
    }
}
