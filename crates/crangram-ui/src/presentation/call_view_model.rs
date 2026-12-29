// ViewModel for the VoIP call overlay and minimized banner state.

use coroflow::{FlowExt, MainScope, MutableStateFlow, StateFlow};
use crangram_client::model::{ChatId, ClientCommand, VoipCallView};
use crangram_voip::protocol::{CallId, CallState};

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
        let identity = |call: VoipCallView| {
            (
                call.peer_user_id,
                call.call_id,
                call.state == CallState::IncomingRinging,
            )
        };
        let mut previous = call_flow.value().map(identity);
        scope.launch(async move {
            call_flow
                .map(move |call| call.map(identity))
                .distinct_until_changed()
                .collect(move |current| {
                    // StateFlow can skip the empty snapshot between two calls.
                    // The first server ID for a pending outgoing call belongs to that same call.
                    let reset = match (previous, current) {
                        (Some(_), None) => true,
                        (Some((peer, id, _)), Some((next_peer, next_id, ringing))) => {
                            peer != next_peer || (id != next_id && (id.is_some() || ringing))
                        }
                        _ => false,
                    };
                    if reset {
                        minimized_reset.set(false);
                    }
                    previous = current;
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

    pub(crate) fn on_notification(&self, id: CallId) -> bool {
        if self.call().value().is_some_and(|call| {
            call.call_id == Some(id) && !matches!(call.state, CallState::Ended(_))
        }) {
            self.on_set_minimized(false);
            return true;
        }
        false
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
