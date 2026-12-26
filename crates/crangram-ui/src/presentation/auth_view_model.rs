// ViewModel for onboarding and authentication forms.

use std::time::Duration;

use coroflow::{FlowExt, MainScope, SharingStarted, StateFlow, combine3};
use crangram_client::model::{AuthStage, ClientCommand, ConnectionStatus};
use crangram_mtproto::Environment;

use crate::data::{AuthSlice, TelegramRepository};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AuthViewState {
    pub(crate) auth: AuthStage,
    pub(crate) connection: ConnectionStatus,
    pub(crate) saved_api_id: Option<i32>,
    pub(crate) auth_busy: bool,
    pub(crate) auth_error: Option<String>,
    pub(crate) status_banner: Option<String>,
}

fn build_auth_state(
    auth: &AuthSlice,
    connection: &ConnectionStatus,
    banner: &Option<String>,
) -> AuthViewState {
    AuthViewState {
        auth: auth.auth.clone(),
        connection: connection.clone(),
        saved_api_id: auth.saved_api_id,
        auth_busy: auth.auth_busy,
        auth_error: auth.auth_error.clone(),
        status_banner: banner.clone(),
    }
}

pub(crate) struct AuthViewModel {
    telegram: TelegramRepository,
    ui_state: StateFlow<AuthViewState>,
    _scope: MainScope,
}

impl AuthViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let initial = build_auth_state(
            &telegram.auth().value(),
            &telegram.connection().value(),
            &telegram.banner().value(),
        );
        let ui_state = combine3(
            telegram.auth(),
            telegram.connection(),
            telegram.banner(),
            build_auth_state,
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

    pub(crate) fn ui_state(&self) -> StateFlow<AuthViewState> {
        self.ui_state.clone()
    }

    pub(crate) fn on_save_credentials(&self, api_id: i32, api_hash: String, env: Environment) {
        self.telegram.dispatch(ClientCommand::SetApiCredentials {
            api_id,
            api_hash,
            env,
        });
    }

    pub(crate) fn on_submit_phone(&self, phone: String) {
        self.telegram.dispatch(ClientCommand::SubmitPhone { phone });
    }

    pub(crate) fn on_submit_code(&self, code: String) {
        self.telegram.dispatch(ClientCommand::SubmitCode { code });
    }

    pub(crate) fn on_submit_password(&self, password: String) {
        self.telegram
            .dispatch(ClientCommand::SubmitPassword { password });
    }

    pub(crate) fn on_start_qr(&self) {
        self.telegram.dispatch(ClientCommand::StartQrLogin);
    }

    pub(crate) fn on_cancel_qr(&self) {
        self.telegram.dispatch(ClientCommand::CancelQrLogin);
    }

    pub(crate) fn on_reconfigure_api(&self) {
        self.telegram.dispatch(ClientCommand::LogOut);
    }

    pub(crate) fn on_dismiss_banner(&self) {
        self.telegram.dispatch(ClientCommand::DismissBanner);
    }
}
