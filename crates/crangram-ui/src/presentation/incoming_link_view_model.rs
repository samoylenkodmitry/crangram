//! Confirmation for a link delivered by the platform to the signed-in account.

use std::sync::Arc;

use coroflow::{MutableStateFlow, StateFlow};
use crangram_client::{ClientCommand, ConnectionStatus, NotificationLink, NotificationQuickAction};

use super::{AppMessages, SearchLink};
use crate::data::TelegramRepository;

#[derive(PartialEq, Eq)]
pub(crate) struct IncomingLink {
    url: String,
    pub(crate) target: SearchLink,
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

    pub(crate) fn on_notification_action(
        &self,
        link: NotificationLink,
        action: NotificationQuickAction,
    ) {
        self.telegram
            .dispatch(ClientCommand::HandleNotificationAction { link, action });
    }

    pub(crate) fn on_link(&self, url: String) {
        // The operating system can also deliver unrelated URLs or plain text.
        if url.contains("://")
            && let Some(target) = SearchLink::parse(&url)
            && target.can_open
        {
            self.pending
                .set(Some(Arc::new(IncomingLink { url, target })));
        }
    }

    pub(crate) fn on_cancel(&self) {
        self.pending.set(None);
    }

    pub(crate) fn on_confirm(
        &self,
        shown: &Arc<IncomingLink>,
        messages: &AppMessages,
        on_navigate: impl FnOnce(),
    ) {
        // A newer intent may arrive between drawing the button and dispatching the tap.
        if !self
            .pending
            .value()
            .is_some_and(|current| Arc::ptr_eq(&current, shown))
            || (shown.target.requires_connection && !self.connection().value().can_submit_message())
        {
            return;
        }
        self.on_cancel();
        if !self.telegram.profile().value().is_some_and(|profile| {
            profile.user_id == self.user_id && profile.environment == self.environment
        }) {
            return;
        }
        on_navigate();
        messages.open_link(&self.telegram, shown.url.clone());
    }
}
