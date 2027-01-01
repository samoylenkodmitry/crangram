//! The actions of the menu beside the chat list.

use std::rc::Rc;

use coroflow::{MainScope, StateFlow};
use crangram_client::model::{AccountProfile, ClientCommand};

use super::{AppEvent, AppMessages, NewChatStart};
use crate::data::TelegramRepository;

const ARCHIVE: i32 = 1;

pub(crate) struct MainMenuViewModel {
    telegram: TelegramRepository,
    messages: Rc<AppMessages>,
    _scope: MainScope,
}

impl MainMenuViewModel {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        messages: Rc<AppMessages>,
    ) -> Self {
        Self {
            telegram,
            messages,
            _scope: scope,
        }
    }

    pub(crate) fn profile(&self) -> StateFlow<Option<AccountProfile>> {
        self.telegram.profile()
    }

    pub(crate) fn on_open_saved_messages(&self) {
        self.messages
            .open_settings(&self.telegram, crangram_client::SettingsLink::SavedMessages);
    }

    pub(crate) fn on_open_contacts(&self) {
        self.messages
            .send(AppEvent::OpenNewChat(NewChatStart::Contacts));
    }

    pub(crate) fn on_open_secret_chat(&self) {
        self.messages
            .send(AppEvent::OpenNewChat(NewChatStart::Secret));
    }

    pub(crate) fn on_open_archive(&self) {
        self.telegram.dispatch(ClientCommand::SelectFolder(ARCHIVE));
    }

    pub(crate) fn on_open_audio_queue(&self) {
        self.messages.send(AppEvent::OpenAudioQueue);
    }

    pub(crate) fn on_open_settings(&self) {
        self.messages
            .send(AppEvent::OpenSettings(Default::default()));
    }
}
