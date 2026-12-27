// ViewModel for the VoIP call overlay and minimized banner state.

use coroflow::{FlowExt, MainScope, MutableStateFlow, StateFlow};
use crangram_client::model::{ChatId, ClientCommand, VoipCallView};

use crate::data::TelegramRepository;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CallPresentation {
    #[default]
    FullScreen,
    Minimized,
}

pub(crate) struct CallViewModel {
    telegram: TelegramRepository,
    minimized: MutableStateFlow<bool>,
    _scope: MainScope,
}

impl CallViewModel {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        initial: CallPresentation,
    ) -> Self {
        let minimized = MutableStateFlow::new(initial == CallPresentation::Minimized);
        let call_flow = telegram.call();
        let minimized_reset = minimized.clone();
        scope.launch(async move {
            let mut had_call = call_flow.value().is_some();
            call_flow
                .collect(move |current| {
                    let has_call = current.is_some();
                    if had_call && !has_call {
                        minimized_reset.set(false);
                    }
                    had_call = has_call;
                })
                .await;
        });

        Self {
            telegram,
            minimized,
            _scope: scope,
        }
    }

    pub(crate) fn call(&self) -> StateFlow<Option<VoipCallView>> {
        self.telegram.call()
    }

    pub(crate) fn minimized(&self) -> StateFlow<bool> {
        self.minimized.as_state_flow()
    }

    pub(crate) fn on_toggle_minimized(&self) {
        self.minimized.update(|current| !*current);
    }

    pub(crate) fn on_set_minimized(&self, minimized: bool) {
        self.minimized.set(minimized);
    }

    pub(crate) fn on_accept(&self) {
        self.telegram.dispatch(ClientCommand::AcceptCall);
    }

    pub(crate) fn on_hangup(&self) {
        self.telegram.dispatch(ClientCommand::HangupCall);
    }

    pub(crate) fn on_toggle_mute(&self) {
        self.telegram.dispatch(ClientCommand::ToggleCallMute);
    }

    pub(crate) fn on_toggle_speaker(&self) {
        self.telegram.dispatch(ClientCommand::ToggleCallSpeaker);
    }

    pub(crate) fn on_toggle_video(&self) {
        self.telegram.dispatch(ClientCommand::ToggleCallVideo);
    }

    pub(crate) fn on_open_peer_info(&self, user_id: i64) {
        self.minimized.set(true);
        self.telegram
            .dispatch(ClientCommand::OpenChatInfo(ChatId::User(user_id)));
    }
}
