//! Confirmation for external links and native buttons owned by a different account.

use std::sync::Arc;

use coroflow::{MutableStateFlow, StateFlow};
use crangram_client::{
    AccountKey, AccountsState, ClientCommand, ConnectionStatus, NotificationLink,
    NotificationQuickAction,
};

use super::{AppMessages, SearchLink};
use crate::data::TelegramRepository;

#[derive(PartialEq, Eq)]
enum Request {
    Url(String),
    Switch {
        from: AccountKey,
        link: NotificationLink,
        action: NotificationQuickAction,
    },
}

#[derive(PartialEq, Eq)]
pub(crate) struct IncomingLink {
    request: Request,
    pub(crate) title: &'static str,
    pub(crate) detail: String,
    pub(crate) confirm: &'static str,
    pub(crate) requires_connection: bool,
}

impl IncomingLink {
    pub(crate) fn switch_owner(&self) -> Option<AccountKey> {
        match &self.request {
            Request::Url(_) => None,
            Request::Switch { link, .. } => Some(link.account_key()),
        }
    }
}

pub(crate) struct IncomingLinkViewModel {
    telegram: TelegramRepository,
    user_id: i64,
    environment: String,
    pending: MutableStateFlow<Option<Arc<IncomingLink>>>,
}

impl IncomingLinkViewModel {
    pub(crate) fn new(telegram: TelegramRepository, user_id: i64, environment: &str) -> Self {
        Self {
            telegram,
            user_id,
            environment: environment.to_owned(),
            pending: MutableStateFlow::new(None),
        }
    }

    pub(crate) fn pending(&self) -> StateFlow<Option<Arc<IncomingLink>>> {
        self.pending.as_state_flow()
    }

    pub(crate) fn connection(&self) -> StateFlow<ConnectionStatus> {
        self.telegram.connection()
    }

    fn owns(&self, key: AccountKey) -> bool {
        key.user_id == self.user_id && key.environment_label() == self.environment
    }

    fn can_switch(&self, accounts: &AccountsState, from: AccountKey, to: AccountKey) -> bool {
        self.owns(from)
            && accounts.active_account == Some(from)
            && !accounts.is_adding_account()
            && accounts.has_account(to)
            && !self
                .telegram
                .app_lock()
                .is_some_and(|gate| gate.state().value().hides_alerts())
    }

    pub(crate) fn on_notification_action(
        &self,
        link: NotificationLink,
        action: NotificationQuickAction,
    ) {
        let owner = link.account_key();
        if self.owns(owner) {
            self.telegram
                .dispatch(ClientCommand::HandleNotificationAction { link, action });
            return;
        }
        let accounts = self.telegram.accounts().value();
        let Some(from) = accounts.active_account else {
            return;
        };
        if !self.can_switch(&accounts, from, owner) {
            return;
        }
        // Keep any submitted text out of the confirmation and the URL path.
        let (detail, confirm) = match &action {
            NotificationQuickAction::InlineReply(_) => (
                "Send your notification reply from this account?",
                "Switch and send",
            ),
            NotificationQuickAction::MarkRead => (
                "Mark the message as read on this account?",
                "Switch and mark read",
            ),
            NotificationQuickAction::Mute(_) => (
                "Mute these notifications for one hour on this account?",
                "Switch and mute",
            ),
        };
        self.pending.set(Some(Arc::new(IncomingLink {
            request: Request::Switch { from, link, action },
            title: "Switch accounts?",
            detail: detail.to_owned(),
            confirm,
            // The owner's connection starts only after the switch.
            requires_connection: false,
        })));
    }

    pub(crate) fn on_link(&self, url: String) {
        if url.contains("://")
            && let Some(target) = SearchLink::parse(&url)
            && target.can_open
        {
            self.pending.set(Some(Arc::new(IncomingLink {
                request: Request::Url(url),
                title: target.title,
                detail: target.detail,
                confirm: "Continue",
                requires_connection: target.requires_connection,
            })));
        }
    }

    pub(crate) fn on_cancel(&self) {
        self.pending.set(None);
    }

    pub(crate) fn on_cancel_shown(&self, shown: &Arc<IncomingLink>) {
        if self
            .pending
            .value()
            .is_some_and(|current| Arc::ptr_eq(&current, shown))
        {
            self.on_cancel();
        }
    }

    pub(crate) fn on_confirm(
        &self,
        shown: &Arc<IncomingLink>,
        messages: &AppMessages,
        on_navigate: impl FnOnce(),
    ) {
        if !self
            .pending
            .value()
            .is_some_and(|current| Arc::ptr_eq(&current, shown))
            || (shown.requires_connection && !self.connection().value().can_submit_message())
        {
            return;
        }
        self.on_cancel();
        if !self.telegram.profile().value().is_some_and(|profile| {
            profile.user_id == self.user_id && profile.environment == self.environment
        }) {
            return;
        }
        match &shown.request {
            Request::Url(url) => {
                on_navigate();
                messages.open_link(&self.telegram, url.clone());
            }
            Request::Switch { from, link, action } => {
                if self.can_switch(&self.telegram.accounts().value(), *from, link.account_key()) {
                    self.telegram
                        .dispatch(ClientCommand::SwitchForNotificationAction {
                            from: *from,
                            link: *link,
                            action: action.clone(),
                        });
                }
            }
        }
    }
}
