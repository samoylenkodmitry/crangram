// ViewModel for the Settings dialog: profile, connection metadata, theme, and API credentials.

use std::time::Duration;

use coroflow::{FlowExt, MainScope, SharingStarted, StateFlow, combine3};
use crangram_client::model::{AccountProfile, ClientCommand, ConnectionStatus};
use crangram_mtproto::Environment;

use crate::data::{AuthSlice, TelegramRepository};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SettingsViewData {
    pub(crate) profile: Option<AccountProfile>,
    pub(crate) connection: ConnectionStatus,
    pub(crate) active_dc_id: i16,
    pub(crate) active_layer: i32,
    pub(crate) saved_api_id: Option<i32>,
    pub(crate) dark_theme_override: Option<bool>,
}

fn build_settings_state(
    profile: &Option<AccountProfile>,
    connection: &ConnectionStatus,
    auth: &AuthSlice,
) -> SettingsViewData {
    SettingsViewData {
        profile: profile.clone(),
        connection: connection.clone(),
        active_dc_id: auth.active_dc_id,
        active_layer: auth.active_layer,
        saved_api_id: auth.saved_api_id,
        dark_theme_override: auth.dark_theme_override,
    }
}

pub(crate) struct SettingsViewModel {
    telegram: TelegramRepository,
    ui_state: StateFlow<SettingsViewData>,
    _scope: MainScope,
}

impl SettingsViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let initial = build_settings_state(
            &telegram.profile().value(),
            &telegram.connection().value(),
            &telegram.auth().value(),
        );
        let ui_state = combine3(
            telegram.profile(),
            telegram.connection(),
            telegram.auth(),
            build_settings_state,
        )
        .state_in(
            &scope,
            SharingStarted::while_subscribed(STOP_TIMEOUT),
            initial,
        );

        Self {
            telegram,
            ui_state,
            _scope: scope,
        }
    }

    pub(crate) fn ui_state(&self) -> StateFlow<SettingsViewData> {
        self.ui_state.clone()
    }

    pub(crate) fn on_set_theme(&self, override_dark: Option<bool>) {
        self.telegram
            .dispatch(ClientCommand::SetThemeOverride(override_dark));
    }

    pub(crate) fn on_update_profile(&self, first_name: String, last_name: String, about: String) {
        self.telegram.dispatch(ClientCommand::UpdateProfile {
            first_name,
            last_name,
            about,
        });
    }

    pub(crate) fn on_save_api_credentials(&self, api_id: i32, api_hash: String, env: Environment) {
        self.telegram.dispatch(ClientCommand::SetApiCredentials {
            api_id,
            api_hash,
            env,
        });
    }

    pub(crate) fn on_clear_cache(&self) {
        self.telegram.dispatch(ClientCommand::ClearCache);
    }

    pub(crate) fn on_log_out(&self) {
        self.telegram.dispatch(ClientCommand::LogOut);
    }
}
