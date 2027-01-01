// ViewModel for the VoIP call overlay and minimized banner state.

use coroflow::{FlowExt, MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    CallAudioRoute, CallDebugConsent, CallHistoryFilter, CallHistoryPage, CallHistoryState,
    model::{ChatId, ClientCommand, VoipCallView},
};
use crangram_voip::protocol::{CallId, CallMedia, CallState};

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

    pub(crate) fn on_mute(&self, visit: u64, state: crangram_client::model::CallMuteState) {
        self.telegram
            .dispatch(ClientCommand::SetCallMuted { visit, state });
    }

    pub(crate) fn on_toggle_speaker(&self) {
        self.telegram.dispatch(ClientCommand::ToggleCallSpeaker);
    }

    pub(crate) fn on_output_changed(&self) {
        self.telegram.dispatch(ClientCommand::CallOutputChanged);
    }

    pub(crate) fn on_set_audio_route(&self, route: CallAudioRoute) {
        self.telegram
            .dispatch(ClientCommand::SetCallAudioRoute(route));
    }

    pub(crate) fn on_trigger_network_handoff(&self) {
        self.telegram
            .dispatch(ClientCommand::TriggerCallNetworkHandoff);
    }

    pub(crate) fn on_toggle_video(&self) {
        self.telegram.dispatch(ClientCommand::ToggleCallVideo);
    }

    pub(crate) fn on_screen_share(&self, visit: u64, action: crangram_client::ScreenShareAction) {
        self.telegram
            .dispatch(ClientCommand::SetCallScreenShare { visit, action });
    }

    pub(crate) fn on_open_peer_info(&self, user_id: i64) {
        self.minimized.set(true);
        self.telegram
            .dispatch(ClientCommand::OpenChatInfo(ChatId::User(user_id)));
    }

    pub(crate) fn call_history(&self) -> StateFlow<CallHistoryState> {
        self.telegram.call_history()
    }

    pub(crate) fn on_load_history(&self, filter: CallHistoryFilter, page: CallHistoryPage) {
        self.telegram
            .dispatch(ClientCommand::LoadCallHistory { filter, page });
    }

    pub(crate) fn on_submit_feedback(
        &self,
        rating: u8,
        comment: String,
        include_debug: CallDebugConsent,
    ) {
        self.telegram.dispatch(ClientCommand::SubmitCallFeedback {
            rating,
            comment,
            include_debug,
        });
    }

    pub(crate) fn on_dismiss_feedback(&self) {
        self.telegram.dispatch(ClientCommand::DismissCallFeedback);
    }

    pub(crate) fn on_create_conference(&self) {
        self.telegram.dispatch(ClientCommand::CreateConferenceCall);
    }

    pub(crate) fn on_open_conference_link(&self, link: String) {
        self.telegram
            .dispatch(ClientCommand::OpenConferenceCallLink(link));
    }

    pub(crate) fn on_open_chat(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::OpenChat(Some(chat)));
    }

    pub(crate) fn on_redial(&self, user_id: i64, peer_name: String, media: CallMedia) {
        let access_hash = self
            .telegram
            .dialogs()
            .value()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(user_id))
            .map_or(0, |d| d.access_hash);
        self.telegram.dispatch(ClientCommand::StartCall {
            user_id,
            access_hash,
            peer_name,
            media,
        });
    }
}
