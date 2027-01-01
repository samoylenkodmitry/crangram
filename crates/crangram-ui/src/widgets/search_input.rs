// Each field owns its recognition session. Manual edits take precedence over speech.
use cranpose::{
    DisposableEffect, LaunchedEffect, MutableState,
    prelude::{
        CollectEvents, Color, Modifier, TextFieldState, composable, mutableStateOf,
        rememberEventStream,
    },
};
use cranpose_coroflow::{CollectFlow, snapshotFlow};
use cranpose_services::{
    LifecycleState, MicrophonePermission, SpeechError, SpeechEvent, SpeechRequest, SpeechSession,
    cancel_speech_recognition, current_lifecycle_state, microphone_permission, observe_lifecycle,
    observe_speech_events, open_microphone_settings, rememberMicrophonePermission,
    rememberMicrophonePermissionEvents, request_microphone_permission, speech_supported,
    start_speech_recognition, stop_speech_recognition,
};

use super::{Callback, FocusRef};
use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    theme::CrangramPalette,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    RequestingAccess,
    WaitingForResume,
    Listening,
    Finalizing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Recognition {
    phase: Phase,
    session: Option<SpeechSession>,
    revision: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Notice {
    PromptDismissed,
    Failure(&'static str),
}

impl Notice {
    fn label(self) -> &'static str {
        match self {
            Self::PromptDismissed => "Voice search cancelled",
            Self::Failure(message) => message,
        }
    }
}

enum InputEvent {
    Speech(Option<SpeechSession>, SpeechEvent),
    Lifecycle(LifecycleState),
}

fn failure_message(error: SpeechError) -> &'static str {
    match error {
        SpeechError::Unsupported => "Voice search unavailable",
        SpeechError::PermissionDenied
            if microphone_permission() == MicrophonePermission::Granted =>
        {
            "Allow speech recognition in system settings"
        }
        SpeechError::PermissionDenied => "Microphone access denied",
        SpeechError::Busy => "Voice search busy",
        SpeechError::NoSpeech => "No speech detected",
        SpeechError::Network => "Check your connection",
        SpeechError::Audio => "Microphone unavailable",
        SpeechError::Failed(_) => "Voice search failed",
    }
}

/// The query and any speech input that still owns its current text.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct SearchInput {
    pub(crate) field: TextFieldState,
    recognition: MutableState<Option<Recognition>>,
    action_focused: MutableState<bool>,
    notice: MutableState<Option<(u64, Notice)>>,
}

impl SearchInput {
    pub(crate) fn new(query: impl Into<String>) -> Self {
        Self {
            field: TextFieldState::new(query),
            recognition: mutableStateOf(None),
            action_focused: mutableStateOf(false),
            notice: mutableStateOf(None),
        }
    }

    fn record(self, phase: Phase, session: Option<SpeechSession>) {
        self.recognition.set(Some(Recognition {
            phase,
            session,
            revision: self.field.text_revision(),
        }));
    }

    // Remote queries must not observe interim hypotheses. A keyboard edit ends
    // recognition through the revision flow, even if the recognizer stays silent.
    pub(crate) fn query(self) -> String {
        if self.recognition.get().is_some() {
            String::new()
        } else {
            self.field.text()
        }
    }

    fn current_notice(self) -> Option<Notice> {
        self.notice
            .get()
            .filter(|(revision, _)| *revision == self.field.text_revision())
            .map(|(_, notice)| notice)
    }

    pub(super) fn status(self) -> Option<&'static str> {
        match self.recognition.get().map(|r| r.phase) {
            Some(Phase::RequestingAccess) => Some("Waiting for permission…"),
            Some(Phase::WaitingForResume) => Some("Ready to listen"),
            Some(Phase::Listening) => Some("Listening…"),
            Some(Phase::Finalizing) => Some("Finishing…"),
            None => self.current_notice().map(Notice::label),
        }
    }

    // An explicit submit accepts the visible text. Cancel and backgrounding discard it.
    pub(crate) fn accept(self) {
        if let Some(active) = self.recognition.get_non_reactive() {
            self.recognition.set(None);
            if matches!(active.phase, Phase::Listening | Phase::Finalizing)
                && active.session == SpeechSession::current()
            {
                cancel_speech_recognition();
            }
        }
    }

    fn discard_partial(self, active: Recognition) {
        if active.revision == self.field.text_revision() && !self.field.with_text(str::is_empty) {
            self.field.set_text("");
        }
    }

    pub(crate) fn cancel(self) {
        if let Some(active) = self.recognition.get_non_reactive() {
            self.discard_partial(active);
            self.accept();
        }
        self.notice.set(None);
    }

    pub(super) fn dismiss(self, focus: &FocusRef) -> bool {
        if self.recognition.get_non_reactive().is_none() {
            return false;
        }
        self.cancel();
        focus.request_focus();
        true
    }

    fn current(self) -> Option<Recognition> {
        let active = self.recognition.get_non_reactive()?;
        let replaced = active.session.is_some()
            && SpeechSession::current().is_some_and(|id| active.session != Some(id));
        if replaced || active.revision != self.field.text_revision() {
            self.cancel();
            return None;
        }
        Some(active)
    }

    fn on_event(self, session: Option<SpeechSession>, event: SpeechEvent, focus: &FocusRef) {
        let Some(active) = self.current() else { return };
        // A callback may have reached the UI queue before the user cancelled.
        // The host retires its session before announcing the end.
        if session != active.session && (session.is_some() || SpeechSession::current().is_some()) {
            return;
        }
        if matches!(
            active.phase,
            Phase::RequestingAccess | Phase::WaitingForResume
        ) {
            return;
        }
        if matches!(
            current_lifecycle_state(),
            LifecycleState::Paused | LifecycleState::Stopped | LifecycleState::Destroyed
        ) {
            self.cancel();
            return;
        }
        if microphone_permission() != MicrophonePermission::Granted {
            self.abort(SpeechError::PermissionDenied, focus);
            return;
        }
        match event {
            SpeechEvent::Started => return,
            SpeechEvent::PartialTranscript(text) => {
                self.field.set_text(text);
                self.record(active.phase, active.session);
                return;
            }
            SpeechEvent::FinalTranscript(text) if !text.trim().is_empty() => {
                self.field.set_text(text);
                self.recognition.set(None);
            }
            SpeechEvent::FinalTranscript(_) | SpeechEvent::Ended => {
                self.failed(SpeechError::NoSpeech, focus);
                return;
            }
            SpeechEvent::Error(error) => {
                self.failed(error, focus);
                return;
            }
        }
        self.restore_focus(focus);
    }

    fn restore_focus(self, focus: &FocusRef) {
        // A late result must respect a move to another control.
        if self.action_focused.get_non_reactive() {
            focus.request_focus();
        }
    }

    fn failed(self, error: SpeechError, focus: &FocusRef) {
        if let Some(active) = self.recognition.get_non_reactive() {
            self.discard_partial(active);
            self.recognition.set(None);
        }
        self.notice.set(Some((
            self.field.text_revision(),
            Notice::Failure(failure_message(error)),
        )));
        self.restore_focus(focus);
    }

    fn abort(self, error: SpeechError, focus: &FocusRef) {
        self.cancel();
        self.failed(error, focus);
    }

    fn start(self, prompt: &str, focus: &FocusRef) {
        if !self.field.with_text(str::is_empty) {
            self.cancel();
            return;
        }
        match current_lifecycle_state() {
            LifecycleState::Paused => {
                self.record(Phase::WaitingForResume, None);
                return;
            }
            LifecycleState::Stopped | LifecycleState::Destroyed => {
                self.cancel();
                return;
            }
            _ => {}
        }
        let request = SpeechRequest::new().with_prompt(prompt);
        match start_speech_recognition(&request) {
            Ok(()) => self.record(Phase::Listening, SpeechSession::current()),
            Err(error) => self.failed(error, focus),
        }
    }

    fn permission_answer(self, answer: MicrophonePermission, prompt: &str, focus: &FocusRef) {
        let Some(active) = self.current() else { return };
        let current = microphone_permission();
        if active.phase == Phase::RequestingAccess
            && answer == MicrophonePermission::NotAsked
            && current == MicrophonePermission::NotAsked
        {
            self.cancel();
            self.notice
                .set(Some((self.field.text_revision(), Notice::PromptDismissed)));
            self.restore_focus(focus);
        } else if answer != MicrophonePermission::Granted
            || current != MicrophonePermission::Granted
        {
            self.abort(SpeechError::PermissionDenied, focus);
        } else if active.phase == Phase::RequestingAccess {
            self.start(prompt, focus);
        }
    }

    fn check_revocation(self, focus: &FocusRef) {
        // Settings can revoke access without a prompt. Only an actual prompt
        // answer can finish a pending request.
        if matches!(self.current(), Some(active) if active.phase != Phase::RequestingAccess)
            && microphone_permission() != MicrophonePermission::Granted
        {
            self.abort(SpeechError::PermissionDenied, focus);
        }
    }

    fn lifecycle(self, state: LifecycleState, prompt: &str, focus: &FocusRef) {
        let Some(active) = self.current() else { return };
        match state {
            LifecycleState::Stopped | LifecycleState::Destroyed => self.cancel(),
            LifecycleState::Paused
                if matches!(active.phase, Phase::Listening | Phase::Finalizing) =>
            {
                self.cancel()
            }
            LifecycleState::Resumed if active.phase == Phase::WaitingForResume => {
                if microphone_permission() == MicrophonePermission::Granted {
                    self.start(prompt, focus);
                } else {
                    self.abort(SpeechError::PermissionDenied, focus);
                }
            }
            _ => {}
        }
    }

    fn activate(self, prompt: &str, focus: &FocusRef) {
        self.notice.set(None);
        let active = self.current();
        match active.map(|r| r.phase) {
            None => match microphone_permission() {
                MicrophonePermission::Granted => self.start(prompt, focus),
                MicrophonePermission::Blocked => open_microphone_settings(),
                MicrophonePermission::Denied | MicrophonePermission::NotAsked => {
                    self.record(Phase::RequestingAccess, None);
                    request_microphone_permission();
                }
            },
            Some(Phase::Listening) => {
                self.record(Phase::Finalizing, active.and_then(|r| r.session));
                if let Err(error) = stop_speech_recognition() {
                    self.abort(error, focus);
                }
            }
            Some(Phase::RequestingAccess | Phase::WaitingForResume | Phase::Finalizing) => {
                self.dismiss(focus);
            }
        }
    }
}

#[composable]
pub(super) fn SearchSpeech(input: SearchInput, focus: FocusRef, prompt: String) {
    if speech_supported() {
        let gate = crate::device_lock::local_lock().current();
        // Keep pause and final transcript in the same ordered stream. A quick
        // return to the app must not revive a session from before the pause.
        let events = rememberEventStream(input.field.id(), |sender| {
            let speech = sender.clone();
            let listener = observe_speech_events(move |event| {
                speech.send(InputEvent::Speech(SpeechSession::current(), event))
            });
            let lifecycle =
                observe_lifecycle(move |event| sender.send(InputEvent::Lifecycle(event.to)));
            (listener, lifecycle)
        });
        CollectEvents(events, input.field.id(), move |event| {
            if gate.is_some_and(|vm| !vm.get().state().value().admits_content()) {
                input.cancel();
                return;
            }
            match event {
                InputEvent::Speech(session, event) => input.on_event(session, event, &focus),
                InputEvent::Lifecycle(state) => input.lifecycle(state, &prompt, &focus),
            }
        });
        CollectFlow(
            input.field.id(),
            snapshotFlow(move || input.field.text_revision()),
            move |_| {
                input.current();
            },
        );
        DisposableEffect(input.field.id(), move |scope| {
            scope.on_dispose(move || input.cancel())
        });
    }
}

#[composable]
pub(super) fn SearchAction(
    input: SearchInput,
    palette: CrangramPalette,
    prompt: String,
    clear: Option<Callback>,
    focus: FocusRef,
) {
    let phase = input.recognition.get().map(|r| r.phase);
    if phase.is_none()
        && !input.field.with_text(str::is_empty)
        && let Some(clear) = clear
    {
        VectorIconButtonWithModifier(
            IconKind::ClearSearch,
            IconButtonSpec::round(Color::TRANSPARENT, palette.text_secondary, 26.0),
            Modifier::empty().test_tag("clear-search"),
            move || {
                clear.call();
                focus.request_focus();
            },
        );
    } else if speech_supported() {
        let access = rememberMicrophonePermission().get();
        let gate = crate::device_lock::local_lock().current();
        let prompt_on_grant = prompt.clone();
        let answer_focus = focus.clone();
        CollectEvents(
            rememberMicrophonePermissionEvents(),
            input.field.id(),
            move |answer| {
                if gate.is_some_and(|vm| !vm.get().state().value().admits_content()) {
                    input.cancel();
                } else {
                    input.permission_answer(answer, &prompt_on_grant, &answer_focus);
                }
            },
        );
        let settings_focus = focus.clone();
        LaunchedEffect((input.field.id(), access), async move |_| {
            if access != MicrophonePermission::Granted {
                input.check_revocation(&settings_focus);
            }
        });
        // One button keeps keyboard focus when its action changes.
        let (kind, label) = match phase {
            None if access == MicrophonePermission::Blocked => {
                (IconKind::Lock, "Open microphone settings")
            }
            None => (IconKind::Mic, "Voice search"),
            Some(Phase::Listening) => (IconKind::Mic, "Stop voice search"),
            Some(Phase::RequestingAccess | Phase::WaitingForResume | Phase::Finalizing) => {
                (IconKind::Close, "Cancel voice search")
            }
        };
        let spec = if phase.is_some() {
            IconButtonSpec::round(palette.danger_soft, palette.danger_red, 26.0)
        } else {
            IconButtonSpec::round(Color::TRANSPARENT, palette.text_secondary, 26.0)
        };
        VectorIconButtonWithModifier(
            kind,
            spec,
            Modifier::empty()
                .on_focus_changed(move |state| input.action_focused.set(state.has_focus()))
                .content_description(label)
                .test_tag("search-dictation-btn"),
            move || input.activate(&prompt, &focus),
        );
        // A device can also return an inconclusive result after an upgrade.
        // Keep retry first in keyboard order and offer Settings as a separate choice.
        if phase.is_none()
            && access == MicrophonePermission::NotAsked
            && input.current_notice() == Some(Notice::PromptDismissed)
        {
            VectorIconButtonWithModifier(
                IconKind::Gear,
                IconButtonSpec::round(Color::TRANSPARENT, palette.text_secondary, 26.0),
                Modifier::empty()
                    .content_description("Open microphone settings")
                    .test_tag("search-microphone-settings"),
                move || {
                    input.cancel();
                    open_microphone_settings();
                },
            );
        }
    }
}
