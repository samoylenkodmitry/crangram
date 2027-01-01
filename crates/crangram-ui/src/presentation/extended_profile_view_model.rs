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

    pub(crate) fn on_bot_chat(
        &self,
        chat: crangram_client::ChatId,
        revision: u64,
        action: crangram_client::BotChatAction,
    ) {
        self.telegram.dispatch(ClientCommand::ChangeBotChat {
            chat,
            revision,
            action,
        });
    }

    pub(crate) fn on_refresh_chat(&self, chat: crangram_client::ChatId) {
        self.telegram.dispatch(ClientCommand::OpenChatInfo(chat));
    }

    pub(crate) fn on_gift(&self, action: crangram_client::GiftAction) {
        self.telegram.dispatch(ClientCommand::Gift(action));
    }

    pub(crate) fn on_gifts(
        &self,
        chat: crangram_client::ChatId,
        collection: Option<i32>,
        page: crangram_client::StarsPage,
    ) {
        self.telegram.dispatch(ClientCommand::LoadProfileGifts {
            chat,
            collection,
            page,
        });
    }

    pub(crate) fn on_retry_collections(&self, chat: crangram_client::ChatId) {
        self.telegram
            .dispatch(ClientCommand::RetryGiftCollections(chat));
    }

    pub(crate) fn on_business_zone(&self, chat: crangram_client::ChatId) {
        self.telegram
            .dispatch(ClientCommand::LoadBusinessZone(chat));
    }

    pub(crate) fn on_status_visible(&self, chat: crangram_client::ChatId, document: i64) {
        self.telegram.dispatch(ClientCommand::LoadInlineEmoji {
            chat,
            documents: vec![document],
        });
    }

    pub(crate) fn on_open_statuses(&self, list: crangram_client::EmojiStatusList) {
        self.telegram
            .dispatch(ClientCommand::LoadEmojiStatuses(list));
    }

    pub(crate) fn emoji_assets(
        &self,
    ) -> StateFlow<std::sync::Arc<crangram_client::EffectsDiceEmojiState>> {
        self.telegram.effects_dice_emoji()
    }

    pub(crate) fn on_wear_gift(&self, id: i64, revision: u64, until: Option<i32>) {
        self.telegram.dispatch(ClientCommand::SetCollectibleStatus {
            id,
            revision,
            until,
        });
    }

    pub(crate) fn on_save_emoji_status(&self, document_id: Option<i64>, until: Option<i32>) {
        self.telegram
            .dispatch(ClientCommand::UpdateAccountEmojiStatus { document_id, until });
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
