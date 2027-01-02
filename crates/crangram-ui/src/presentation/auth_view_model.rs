// ViewModel for onboarding and authentication forms.

use std::{sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow, combine4};
use crangram_client::model::{
    AuthStage, ClientCommand, CodeDelivery, ConnectionStatus, JoinNotification, RegistrationTerms,
};
use crangram_mtproto::Environment;

use crate::data::{AuthSlice, Country, TelegramRepository};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AuthViewState {
    pub(crate) auth: AuthStage,
    pub(crate) connection: ConnectionStatus,
    pub(crate) saved_api_id: Option<i32>,
    pub(crate) auth_busy: bool,
    pub(crate) editing_api: bool,
    pub(crate) auth_error: Option<String>,
    pub(crate) status_banner: Option<String>,
}

impl AuthViewState {
    pub(crate) fn waiting(&self) -> bool {
        self.auth_busy && self.connection != ConnectionStatus::Connected
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.editing_api
            || matches!(self.auth, AuthStage::QrLogin { .. })
            || (matches!(self.auth, AuthStage::EnterPhone { .. }) && self.waiting())
            || (matches!(self.auth, AuthStage::Register { .. }) && !self.auth_busy)
            || (matches!(self.auth, AuthStage::EnterCode { .. })
                && (!self.auth_busy || self.waiting()))
    }
}

fn build_auth_state(
    auth: &AuthSlice,
    connection: &ConnectionStatus,
    banner: &Option<String>,
    editing_api: &bool,
) -> AuthViewState {
    AuthViewState {
        auth: auth.auth.clone(),
        connection: connection.clone(),
        saved_api_id: auth.saved_api_id,
        auth_busy: auth.auth_busy,
        editing_api: *editing_api
            && matches!(auth.auth, AuthStage::EnterPhone { .. })
            && !auth.auth_busy,
        auth_error: auth.auth_error.clone(),
        status_banner: banner
            .as_ref()
            .filter(|message| Some(*message) != auth.auth_error.as_ref())
            .cloned(),
    }
}

pub(crate) struct AuthViewModel {
    telegram: TelegramRepository,
    editing_api: MutableStateFlow<bool>,
    country: MutableStateFlow<Option<&'static Country>>,
    ui_state: StateFlow<AuthViewState>,
    _scope: MainScope,
}

impl AuthViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let editing_api = MutableStateFlow::new(false);
        let initial = build_auth_state(
            &telegram.auth().value(),
            &telegram.connection().value(),
            &telegram.banner().value(),
            &editing_api.value(),
        );
        let ui_state = combine4(
            telegram.auth(),
            telegram.connection(),
            telegram.banner(),
            editing_api.as_state_flow(),
            build_auth_state,
        )
        .state_in(
            &scope,
            SharingStarted::while_subscribed(STOP_TIMEOUT),
            initial,
        );
        Self {
            telegram,
            editing_api,
            country: MutableStateFlow::new(None),
            ui_state,
            _scope: scope,
        }
    }

    pub(crate) fn ui_state(&self) -> StateFlow<AuthViewState> {
        self.ui_state.clone()
    }

    pub(crate) fn passkeys(&self) -> StateFlow<crangram_client::PasskeysState> {
        self.telegram.passkeys()
    }

    pub(crate) fn accounts(&self) -> StateFlow<crangram_client::AccountsState> {
        self.telegram.accounts()
    }

    pub(crate) fn on_cancel_add_account(&self) {
        self.telegram.dispatch(ClientCommand::CancelAddAccount);
    }

    pub(crate) fn on_init_passkey_login(&self) {
        self.telegram.dispatch(ClientCommand::InitPasskeyLogin);
    }

    pub(crate) fn on_finish_passkey_login(
        &self,
        assertion: crangram_client::PasskeyLoginAssertion,
    ) {
        self.telegram
            .dispatch(ClientCommand::FinishPasskeyLogin(assertion));
    }

    pub(crate) fn on_cancel_passkey_login(&self) {
        self.telegram.dispatch(ClientCommand::CancelPasskeyLogin);
    }

    pub(crate) fn on_save_credentials(&self, api_id: i32, api_hash: String, env: Environment) {
        self.telegram.dispatch(ClientCommand::SetApiCredentials {
            api_id,
            api_hash,
            env,
        });
        self.editing_api.set(false);
    }

    /// The country a person chose for the phone number.
    pub(crate) fn country(&self) -> StateFlow<Option<&'static Country>> {
        self.country.as_state_flow()
    }

    pub(crate) fn on_choose_country(&self, country: &'static Country) {
        self.country.set(Some(country));
    }

    pub(crate) fn on_submit_phone(&self, phone: String) {
        self.telegram.dispatch(ClientCommand::SubmitPhone { phone });
    }

    pub(crate) fn verification_input(
        delivery: &CodeDelivery,
        text: &str,
    ) -> Result<String, String> {
        let value = text.trim();
        if matches!(
            delivery,
            CodeDelivery::Word(_) | CodeDelivery::Phrase(_) | CodeDelivery::SetUpEmail
        ) {
            return Ok(value.to_owned());
        }
        let digits: String = value
            .strip_prefix('+')
            .unwrap_or(value)
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '(' | ')'))
            .collect();
        if digits.is_empty() || !digits.bytes().all(|d| d.is_ascii_digit()) {
            return Err("Enter digits only.".into());
        }
        if let Some(expected) = delivery.digit_count()
            && digits.len() != expected
        {
            return Err(format!("Enter all {expected} digits of the code."));
        }
        Ok(digits)
    }

    pub(crate) fn on_submit_code(&self, code: String) {
        let state = self.telegram.auth().value();
        if state.auth_busy {
            return;
        }
        let AuthStage::EnterCode { delivery, .. } = &state.auth else {
            return;
        };
        match delivery {
            CodeDelivery::Firebase => {}
            CodeDelivery::SetUpEmail => self
                .telegram
                .dispatch(ClientCommand::SubmitLoginEmail { email: code }),
            _ => self.telegram.dispatch(ClientCommand::SubmitCode { code }),
        }
    }

    pub(crate) fn on_resend_code(&self) {
        self.telegram.dispatch(ClientCommand::ResendCode);
    }

    pub(crate) fn localization(&self) -> StateFlow<crangram_client::LocalizationState> {
        self.telegram.localization()
    }

    pub(crate) fn on_confirm_email_reset(
        &self,
        revision: u64,
        reset: crangram_client::LoginEmailReset,
    ) {
        let current = self.telegram.auth().value();
        if let AuthStage::EnterCode {
            revision: active,
            delivery: CodeDelivery::EmailWithReset { reset: offer, .. },
            ..
        } = current.auth
            && active == revision
            && offer == reset
            && !current.auth_busy
            && self.telegram.connection().value() == ConnectionStatus::Connected
        {
            self.telegram
                .dispatch(ClientCommand::ResetLoginEmail { revision, reset });
        }
    }

    pub(crate) fn on_change_email(&self) {
        self.telegram.dispatch(ClientCommand::ChangeLoginEmail);
    }

    pub(crate) fn on_register(
        &self,
        first_name: String,
        last_name: String,
        notify_contacts: JoinNotification,
        accepted_terms: Option<Arc<RegistrationTerms>>,
    ) {
        let state = self.telegram.auth().value();
        if let AuthStage::Register { terms } = state.auth
            && terms == accepted_terms
            && !state.auth_busy
            && !first_name.trim().is_empty()
            && self.telegram.connection().value() == ConnectionStatus::Connected
        {
            self.telegram.dispatch(ClientCommand::RegisterAccount {
                first_name,
                last_name,
                notify_contacts,
                accepted_terms,
            });
        }
    }

    pub(crate) fn on_submit_password(&self, password: String) {
        if self.telegram.connection().value() == ConnectionStatus::Connected {
            self.telegram.dispatch(ClientCommand::SubmitPassword {
                password: password.into(),
            });
        }
    }

    pub(crate) fn on_request_password_recovery(&self) {
        if self.telegram.connection().value() == ConnectionStatus::Connected {
            self.telegram
                .dispatch(ClientCommand::RequestPasswordRecovery);
        }
    }

    pub(crate) fn on_submit_recovery_code(&self, code: String) {
        if self.telegram.connection().value() == ConnectionStatus::Connected {
            self.telegram
                .dispatch(ClientCommand::SubmitPasswordRecoveryCode { code: code.into() });
        }
    }

    pub(crate) fn on_cancel_password_recovery(&self) {
        self.telegram
            .dispatch(ClientCommand::CancelPasswordRecovery);
    }

    pub(crate) fn on_start_qr(&self) {
        self.telegram.dispatch(ClientCommand::StartQrLogin);
    }

    pub(crate) fn on_qr_expired(&self, deadline: i32) {
        let auth = self.telegram.auth().value();
        if matches!(auth.auth, AuthStage::QrLogin { expires_at, .. } if expires_at == deadline)
            && self.telegram.connection().value() == ConnectionStatus::Connected
            && !auth.auth_busy
            && auth.auth_error.is_none()
        {
            self.on_start_qr();
        }
    }

    pub(crate) fn on_back(&self) {
        let state = self.ui_state.value();
        if state.editing_api {
            self.editing_api.set(false);
        } else if matches!(state.auth, AuthStage::QrLogin { .. }) {
            self.telegram.dispatch(ClientCommand::CancelQrLogin);
        } else if state.can_go_back() {
            self.telegram.dispatch(ClientCommand::CancelSignIn);
        } else if self.telegram.accounts().value().is_adding_account() {
            self.telegram.dispatch(ClientCommand::CancelAddAccount);
        }
    }

    pub(crate) fn on_reconfigure_api(&self) {
        let auth = self.telegram.auth().value();
        if matches!(auth.auth, AuthStage::EnterPhone { .. }) && !auth.auth_busy {
            self.editing_api.set(true);
        }
    }

    pub(crate) fn on_log_out(&self) {
        self.telegram.dispatch(ClientCommand::LogOut);
    }

    pub(crate) fn on_dismiss_banner(&self) {
        self.telegram.dispatch(ClientCommand::DismissBanner);
    }
}
