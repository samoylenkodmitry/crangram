// Pure-Rust ViewModel for Telegram Mini App launches, permission prompts, close confirmation,
// and attachment-menu bot management (B02).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    AttachMenuToggleAction, ClientCommand, MiniAppCloseGuard, MiniAppDeviceFeature,
    MiniAppLaunchRequest, MiniAppPermissionDecision, MiniAppsState, WriteAccessConsent,
};

use crate::data::TelegramRepository;

pub(crate) struct MiniAppsViewModel {
    telegram: TelegramRepository,
    state: StateFlow<MiniAppsState>,
    _scope: MainScope,
}

impl MiniAppsViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let state = telegram.mini_apps();
        Self {
            telegram,
            state,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<MiniAppsState> {
        self.state.clone()
    }

    pub(crate) fn on_accept_age(&self) {
        self.telegram.dispatch(ClientCommand::AcceptAgeCheck);
    }
    pub(crate) fn on_close_age(&self) {
        self.telegram.dispatch(ClientCommand::CancelAgeCheck);
    }
    pub(crate) fn on_check_age(&self) {
        self.telegram.dispatch(ClientCommand::CheckAgePolicy);
    }
    pub(crate) fn on_age_event(&self, bot: i64) {
        self.telegram.dispatch(ClientCommand::AgeCheckEvent(bot));
    }

    pub(crate) fn on_load_attach_menu(&self) {
        self.telegram.dispatch(ClientCommand::LoadAttachMenuBots);
    }

    pub(crate) fn on_toggle_attach_bot(&self, bot_id: i64, action: AttachMenuToggleAction) {
        self.telegram
            .dispatch(ClientCommand::ToggleAttachMenuBot { bot_id, action });
    }

    pub(crate) fn on_prompt_launch(&self, request: MiniAppLaunchRequest) {
        self.telegram
            .dispatch(ClientCommand::PromptMiniAppLaunch(request));
    }

    pub(crate) fn on_confirm_launch(&self, consent: WriteAccessConsent) {
        self.telegram
            .dispatch(ClientCommand::ConfirmMiniAppLaunch(consent));
    }

    pub(crate) fn on_cancel_prompt(&self) {
        self.telegram.dispatch(ClientCommand::CancelMiniAppPrompt);
    }

    pub(crate) fn on_request_close(&self) {
        self.telegram.dispatch(ClientCommand::RequestCloseMiniApp);
    }

    pub(crate) fn on_confirm_close(&self) {
        self.telegram.dispatch(ClientCommand::ConfirmCloseMiniApp);
    }

    pub(crate) fn on_cancel_close(&self) {
        self.telegram.dispatch(ClientCommand::CancelCloseMiniApp);
    }

    pub(crate) fn on_set_close_guard(&self, guard: MiniAppCloseGuard) {
        self.telegram
            .dispatch(ClientCommand::SetMiniAppCloseGuard(guard));
    }

    pub(crate) fn on_prolong(&self) {
        self.telegram.dispatch(ClientCommand::ProlongMiniAppSession);
    }

    pub(crate) fn on_minimize(&self) {
        self.telegram.dispatch(ClientCommand::MinimizeMiniApp);
    }

    pub(crate) fn on_restore_minimized(&self, index: usize) {
        self.telegram
            .dispatch(ClientCommand::RestoreMiniApp { index });
    }

    pub(crate) fn on_dismiss_minimized(&self, index: usize) {
        self.telegram
            .dispatch(ClientCommand::DismissMinimizedMiniApp { index });
    }

    pub(crate) fn on_open_tg_link(&self, path_full: &str) {
        self.telegram
            .dispatch(ClientCommand::OpenTelegramLink(format!(
                "https://t.me{path_full}"
            )));
    }

    pub(crate) fn on_set_device_permission(
        &self,
        bot_id: i64,
        feature: MiniAppDeviceFeature,
        decision: MiniAppPermissionDecision,
    ) {
        self.telegram
            .dispatch(ClientCommand::SetMiniAppDevicePermission {
                bot_id,
                feature,
                decision,
            });
    }
}
