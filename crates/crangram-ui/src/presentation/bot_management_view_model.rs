// Pure-Rust ViewModel for delegated bot management, guest bots, and bot-to-bot permissions (L1128-L1130).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    BotManagementState, BotTokenAction, ClientCommand, CreateDelegatedBotRequest,
    UpdateBotPermissionsRequest, UpdateBotProfileRequest,
};

use crate::data::TelegramRepository;

pub(crate) struct BotManagementViewModel {
    telegram: TelegramRepository,
    state: StateFlow<Arc<BotManagementState>>,
    _scope: MainScope,
}

impl BotManagementViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let state = telegram.bot_management();
        Self {
            telegram,
            state,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<BotManagementState>> {
        self.state.clone()
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseBotManagement);
    }

    pub(crate) fn on_refresh(&self) {
        self.telegram.dispatch(ClientCommand::LoadManagedBots);
    }

    pub(crate) fn on_create(&self, request: CreateDelegatedBotRequest) {
        self.telegram
            .dispatch(ClientCommand::CreateDelegatedBot(request));
    }

    pub(crate) fn on_update_profile(&self, request: UpdateBotProfileRequest) {
        self.telegram
            .dispatch(ClientCommand::UpdateBotProfile(request));
    }

    pub(crate) fn on_update_permissions(&self, request: UpdateBotPermissionsRequest) {
        self.telegram
            .dispatch(ClientCommand::UpdateBotPermissions(request));
    }

    pub(crate) fn on_manage_token(&self, bot_id: i64, action: BotTokenAction) {
        self.telegram
            .dispatch(ClientCommand::ManageBotToken { bot_id, action });
    }

    pub(crate) fn on_hide_token(&self, bot_id: i64) {
        self.telegram
            .dispatch(ClientCommand::HideBotToken { bot_id });
    }
}
