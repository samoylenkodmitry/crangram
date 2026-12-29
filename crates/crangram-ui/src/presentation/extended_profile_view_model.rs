//! Store-scoped ViewModel for Settings -> Extended Profile (`D07`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ClientCommand, PeerColorTarget, ProfileBirthday, ProfileMusicAction, SelfExtendedProfileState,
};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct ExtendedProfileViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl ExtendedProfileViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<SelfExtendedProfileState> {
        self.telegram.self_extended_profile()
    }

    pub(crate) fn on_refresh(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadSelfExtendedProfile);
    }

    pub(crate) fn on_save_birthday(&self, birthday: Option<ProfileBirthday>) {
        self.telegram
            .dispatch(ClientCommand::UpdateBirthday(birthday));
    }

    pub(crate) fn on_save_personal_channel(&self, channel_id: Option<i64>) {
        self.telegram
            .dispatch(ClientCommand::UpdatePersonalChannel(channel_id));
    }

    pub(crate) fn on_save_color(
        &self,
        target: PeerColorTarget,
        color_id: Option<i32>,
        background_emoji_id: Option<i64>,
    ) {
        self.telegram.dispatch(ClientCommand::UpdateAccountColor {
            target,
            color_id,
            background_emoji_id,
        });
    }

    pub(crate) fn on_save_emoji_status(&self, document_id: Option<i64>) {
        self.telegram
            .dispatch(ClientCommand::UpdateAccountEmojiStatus {
                document_id,
                until: None,
            });
    }

    pub(crate) fn on_remove_music(&self, doc_id: i64, access_hash: i64, file_reference: Vec<u8>) {
        self.telegram.dispatch(ClientCommand::UpdateSavedMusic {
            doc_id,
            access_hash,
            file_reference,
            action: ProfileMusicAction::Unsave,
        });
    }
}
