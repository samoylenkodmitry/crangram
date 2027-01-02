//! A settings page owns this edit until the server accepts it or the owner goes back.
use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    AwaySchedule, BusinessAudience, BusinessReply, BusinessReplyChange, ClientCommand, ReplyTiming,
    ShortcutId,
};

use crate::data::TelegramRepository;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ReplyKind {
    Greeting,
    Away,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Timing {
    Greeting(i32),
    Always,
    OutsideHours,
    Custom,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ReplyForm {
    pub(crate) shortcut: Option<ShortcutId>,
    pub(crate) timing: Timing,
    pub(crate) custom_start: Option<i32>,
    pub(crate) custom_end: Option<i32>,
    pub(crate) offline_only: bool,
    pub(crate) audience: BusinessAudience,
}

impl ReplyForm {
    fn initial(kind: ReplyKind, previous: Option<&BusinessReply>) -> Self {
        let default = if kind == ReplyKind::Greeting {
            ReplyTiming::Greeting {
                inactive_days: ReplyTiming::GREETING_DAYS[0],
            }
        } else {
            ReplyTiming::Away {
                schedule: AwaySchedule::Always,
                offline_only: true,
            }
        };
        let mut custom_start = None;
        let mut custom_end = None;
        let (timing, offline_only) = match previous.map_or(default, |r| r.timing) {
            ReplyTiming::Greeting { inactive_days } => (Timing::Greeting(inactive_days), false),
            ReplyTiming::Away {
                schedule,
                offline_only,
            } => (
                match schedule {
                    AwaySchedule::Always => Timing::Always,
                    AwaySchedule::OutsideWorkHours => Timing::OutsideHours,
                    AwaySchedule::Custom { start, end } => {
                        custom_start = Some(start);
                        custom_end = Some(end);
                        Timing::Custom
                    }
                },
                offline_only,
            ),
        };
        Self {
            shortcut: previous.map(|r| r.shortcut),
            custom_start,
            custom_end,
            timing,
            offline_only,
            audience: previous.map_or_default(|r| r.audience.clone()),
        }
    }

    pub(crate) fn rule(&self) -> Option<BusinessReply> {
        if self.audience.is_empty() {
            return None;
        }
        let timing = match self.timing {
            Timing::Greeting(inactive_days) => ReplyTiming::Greeting { inactive_days },
            when => ReplyTiming::Away {
                offline_only: self.offline_only,
                schedule: match when {
                    Timing::Always => AwaySchedule::Always,
                    Timing::OutsideHours => AwaySchedule::OutsideWorkHours,
                    Timing::Custom => {
                        let (start, end) = (self.custom_start?, self.custom_end?);
                        if end <= start {
                            return None;
                        }
                        AwaySchedule::Custom { start, end }
                    }
                    Timing::Greeting(_) => return None,
                },
            },
        };
        Some(BusinessReply {
            shortcut: self.shortcut?,
            timing,
            audience: self.audience.clone(),
        })
    }
}

pub(crate) struct BusinessReplyEditor {
    _scope: MainScope,
    telegram: TelegramRepository,
    owner: Option<crangram_client::AccountKey>,
    previous: Option<BusinessReply>,
    form: MutableStateFlow<ReplyForm>,
}

impl BusinessReplyEditor {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        kind: ReplyKind,
        previous: Option<BusinessReply>,
    ) -> Self {
        let form = MutableStateFlow::new(ReplyForm::initial(kind, previous.as_ref()));
        Self {
            _scope: scope,
            owner: telegram.accounts().value().active_account,
            telegram,
            previous,
            form,
        }
    }

    pub(crate) fn form(&self) -> StateFlow<ReplyForm> {
        self.form.as_state_flow()
    }

    pub(crate) fn edit(&self, change: impl FnOnce(&mut ReplyForm)) {
        let mut form = self.form.value();
        change(&mut form);
        self.form.set(form);
    }

    pub(crate) fn on_save(&self) {
        if self.telegram.accounts().value().active_account == self.owner
            && let Some(rule) = self.form.value().rule()
            && Some(&rule) != self.previous.as_ref()
        {
            self.telegram.dispatch(ClientCommand::UpdateBusinessReply(
                BusinessReplyChange::Save {
                    previous: self.previous.clone(),
                    rule,
                },
            ));
        }
    }

    pub(crate) fn on_disable(&self) {
        if self.telegram.accounts().value().active_account == self.owner
            && let Some(rule) = &self.previous
        {
            self.telegram.dispatch(ClientCommand::UpdateBusinessReply(
                BusinessReplyChange::Disable(rule.clone()),
            ));
        }
    }
}
