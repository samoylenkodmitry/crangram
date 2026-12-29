// Root one-shot event bus coordinating overlays, chat dismissal, and search focus across ViewModels.

use coroflow::{MutableSharedFlow, SharedFlow};
use crangram_client::{
    ChatId, ContactPhotoAction, DiscussionTarget, NotificationLink, ProfilePhotoVisibility,
};

use super::CallViewModel;
use crate::data::TelegramRepository;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachmentKind {
    Photo,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NewChatStart {
    Contacts,
    Secret,
    Invite(String),
}

const EVENT_BUFFER: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppEvent {
    PickAttachment(ChatId, AttachmentKind),
    PickDiscussionAttachment {
        target: DiscussionTarget,
        kind: AttachmentKind,
        reply_to_id: Option<i64>,
    },
    PickContactPhoto {
        user_id: i64,
        action: ContactPhotoAction,
    },
    PickProfilePhoto {
        visibility: ProfilePhotoVisibility,
    },
    PickProfileVideo {
        visibility: ProfilePhotoVisibility,
    },
    OpenSettings,
    OpenNewChat(NewChatStart),
    OpenSecretSheet,
    CloseActiveChat,
    FocusSearch,
    SearchInChat(ChatId),
    SearchQuery(String),
}

pub(crate) struct AppMessages {
    events: MutableSharedFlow<AppEvent>,
}

impl Default for AppMessages {
    fn default() -> Self {
        Self {
            events: MutableSharedFlow::new(0, EVENT_BUFFER),
        }
    }
}

impl AppMessages {
    pub(crate) fn events(&self) -> SharedFlow<AppEvent> {
        self.events.as_shared_flow()
    }

    pub(crate) fn open_link(&self, telegram: &TelegramRepository, input: String) {
        use crangram_client::{ClientCommand, TelegramDeepLink, parse_telegram_link};
        match parse_telegram_link(&input) {
            Some(TelegramDeepLink::Invite { .. }) => {
                self.send(AppEvent::OpenNewChat(NewChatStart::Invite(input)));
            }
            Some(_) => telegram.dispatch(ClientCommand::OpenTelegramLink(input)),
            None => {}
        }
    }

    pub(crate) fn open_notification(
        telegram: &TelegramRepository,
        calls: &CallViewModel,
        input: &str,
    ) -> bool {
        let Some(link) = telegram
            .profile()
            .value()
            .and_then(|profile| NotificationLink::for_profile(input, &profile))
        else {
            return false;
        };
        if let Some(id) = link.call_id() {
            return calls.on_notification(id);
        }
        if calls.call().value().is_some() {
            calls.on_set_minimized(true);
        }
        telegram.dispatch(crangram_client::ClientCommand::OpenNotification(link));
        true
    }

    pub(crate) fn send(&self, event: AppEvent) {
        let _ = self.events.try_emit(event);
    }
}
