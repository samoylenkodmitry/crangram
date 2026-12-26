// ViewModel for the Secret Chat E2E verification sheet with auto-resetting copy feedback.

use std::time::Duration;

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow};
use crangram_client::model::{ClientCommand, SecretChatInfo};

use crate::data::TelegramRepository;

const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const COPIED_RESET_DELAY: Duration = Duration::from_secs(2);

pub(crate) struct SecretSheetViewModel {
    telegram: TelegramRepository,
    info: StateFlow<Option<SecretChatInfo>>,
    copied: MutableStateFlow<bool>,
    confirm_discard: MutableStateFlow<bool>,
    _scope: MainScope,
}

impl SecretSheetViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let initial_info = telegram.messages().value().active_secret_info;
        let info = telegram
            .messages()
            .map(|slice| slice.active_secret_info)
            .state_in(
                &scope,
                SharingStarted::while_subscribed(STOP_TIMEOUT),
                initial_info,
            );

        let copied = MutableStateFlow::new(false);
        let copied_flow = copied.as_state_flow();
        let copied_target = copied.clone();
        scope.launch(async move {
            copied_flow
                .collect_latest(async move |is_copied| {
                    if is_copied {
                        coroflow::delay(COPIED_RESET_DELAY).await;
                        copied_target.set(false);
                    }
                })
                .await;
        });

        Self {
            telegram,
            info,
            copied,
            confirm_discard: MutableStateFlow::new(false),
            _scope: scope,
        }
    }

    pub(crate) fn info(&self) -> StateFlow<Option<SecretChatInfo>> {
        self.info.clone()
    }

    pub(crate) fn copied(&self) -> StateFlow<bool> {
        self.copied.as_state_flow()
    }

    pub(crate) fn confirm_discard(&self) -> StateFlow<bool> {
        self.confirm_discard.as_state_flow()
    }

    pub(crate) fn on_mark_copied(&self) {
        if self.copied.value() {
            self.copied.set(false);
        }
        self.copied.set(true);
    }

    pub(crate) fn on_set_ttl(&self, chat_id: i32, ttl_seconds: i32) {
        self.telegram.dispatch(ClientCommand::SetSecretTtl {
            chat_id,
            ttl_seconds,
        });
    }

    pub(crate) fn on_rotate_key(&self, chat_id: i32) {
        self.telegram
            .dispatch(ClientCommand::RekeySecretChat { chat_id });
    }

    pub(crate) fn on_request_discard(&self) {
        self.confirm_discard.set(true);
    }

    pub(crate) fn on_cancel_discard(&self) {
        self.confirm_discard.set(false);
    }

    pub(crate) fn on_confirm_discard(&self, chat_id: i32) {
        self.confirm_discard.set(false);
        self.telegram
            .dispatch(ClientCommand::DiscardSecretChat { chat_id });
    }
}
