//! Store-scoped ViewModel for group/channel settings modal (`G03`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{ChatId, ChatSettingsState, ClientCommand};

use crate::data::TelegramRepository;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HistoryReview {
    pub(crate) account: crangram_client::AccountKey,
    pub(crate) chat: ChatId,
    pub(crate) options: crangram_client::HistoryCleanupCapabilities,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreHistorySetting {
    Visible,
    Hidden,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContentProtectionSetting {
    Allowed,
    Protected,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChannelSignatureSetting {
    pub(crate) signatures_enabled: bool,
    pub(crate) profiles_enabled: bool,
}

pub(crate) struct ChatSettingsViewModel {
    _scope: MainScope,
    telegram: TelegramRepository,
}

impl ChatSettingsViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        Self {
            _scope: scope,
            telegram,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<ChatSettingsState> {
        self.telegram.chat_settings()
    }

    fn current_history(&self, review: HistoryReview) -> bool {
        self.telegram.accounts().value().active_account == Some(review.account)
            && self
                .telegram
                .app_lock()
                .is_none_or(|gate| gate.content_access().is_some())
            && self.telegram.chat_info().value().is_some_and(|info| {
                info.chat == review.chat && info.history_cleanup == review.options
            })
    }

    pub(crate) fn on_clear_history(
        &self,
        review: HistoryReview,
        scope: crangram_client::HistoryDeleteScope,
        audience: crangram_client::HistoryDeleteAudience,
    ) {
        use crangram_client::{HistoryDeleteAudience, HistoryDeleteRequest, HistoryDeleteScope};
        if !self.current_history(review) {
            return;
        }
        let chat = review.chat;
        let command = match (scope, audience) {
            (HistoryDeleteScope::All, HistoryDeleteAudience::SelfOnly) => {
                ClientCommand::ClearChatHistory(chat)
            }
            _ => ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
                chat,
                scope,
                audience,
            }),
        };
        self.telegram.dispatch(command);
    }

    pub(crate) fn on_history_timer(&self, review: HistoryReview, period: i32) {
        if review.options.can_set_auto_delete && self.current_history(review) {
            self.telegram.dispatch(ClientCommand::SetChatHistoryTtl {
                chat: review.chat,
                period,
            });
        }
    }

    pub(crate) fn on_open(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::OpenChatSettings(chat));
    }

    pub(crate) fn on_discussion(
        &self,
        chat: ChatId,
        action: crangram_client::discussion_link::DiscussionSettingAction,
    ) {
        self.telegram
            .dispatch(ClientCommand::ManageDiscussion { chat, action });
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseChatSettings);
    }

    pub(crate) fn on_save_identity(&self, chat: ChatId, title: String, about: String) {
        self.telegram
            .dispatch(ClientCommand::UpdateChatIdentity { chat, title, about });
    }

    pub(crate) fn on_check_username(&self, chat: ChatId, username: String) {
        self.telegram
            .dispatch(ClientCommand::CheckChatUsername { chat, username });
    }

    pub(crate) fn on_update_username(&self, chat: ChatId, username: String) {
        self.telegram
            .dispatch(ClientCommand::UpdateChatUsername { chat, username });
    }

    pub(crate) fn on_set_pre_history(&self, chat: ChatId, setting: PreHistorySetting) {
        self.telegram.dispatch(ClientCommand::SetPreHistoryHidden {
            chat,
            hidden: setting == PreHistorySetting::Hidden,
        });
    }

    pub(crate) fn on_set_signatures(&self, chat: ChatId, setting: ChannelSignatureSetting) {
        self.telegram.dispatch(ClientCommand::SetChannelSignatures {
            chat,
            signatures_enabled: setting.signatures_enabled,
            profiles_enabled: setting.profiles_enabled,
        });
    }

    pub(crate) fn on_set_content_protection(
        &self,
        chat: ChatId,
        setting: ContentProtectionSetting,
    ) {
        self.telegram.dispatch(ClientCommand::SetContentProtection {
            chat,
            protected: setting == ContentProtectionSetting::Protected,
        });
    }

    pub(crate) fn on_migrate_to_supergroup(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::MigrateGroupToSupergroup { chat });
    }
}
