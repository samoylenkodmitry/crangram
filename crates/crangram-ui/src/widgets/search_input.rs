// Each field owns its recognition session. Manual edits take precedence over speech.
use cranpose::{
    DisposableEffect, LaunchedEffect, MutableState,
    prelude::{CollectEvents, Color, Modifier, TextFieldState, composable, mutableStateOf},
};
use cranpose_coroflow::{CollectFlow, snapshotFlow};
use cranpose_services::{
    MicrophonePermission, SpeechEvent, SpeechRequest, cancel_speech_recognition,
    microphone_permission, open_microphone_settings, rememberMicrophonePermission,
    rememberMicrophonePermissionEvents, rememberSpeechEvents, request_microphone_permission,
    speech_supported, start_speech_recognition, stop_speech_recognition,
};

use super::{Callback, FocusRef};
use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    theme::CrangramPalette,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    RequestingAccess,
    Listening,
    Finalizing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Recognition {
    phase: Phase,
    revision: u64,
}

/// The query and any speech input that still owns its current text.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct SearchInput {
    pub(crate) field: TextFieldState,
    recognition: MutableState<Option<Recognition>>,
    action_focused: MutableState<bool>,
}

impl SearchInput {
    pub(crate) fn new(query: impl Into<String>) -> Self {
        Self {
            field: TextFieldState::new(query),
            recognition: mutableStateOf(None),
            action_focused: mutableStateOf(false),
        }
    }

    fn record(self, phase: Phase) {
        self.recognition.set(Some(Recognition {
            phase,
            revision: self.field.text_revision(),
        }));
    }

    pub(crate) fn cancel(self) {
        if let Some(active) = self.recognition.get_non_reactive() {
            self.recognition.set(None);
            if active.phase != Phase::RequestingAccess {
                cancel_speech_recognition();
            }
        }
    }

    pub(super) fn dismiss(self, clear: Option<&Callback>, focus: &FocusRef) -> bool {
        let Some(active) = self.recognition.get_non_reactive() else {
            return false;
        };
        self.cancel();
        if active.revision == self.field.text_revision()
            && !self.field.with_text(str::is_empty)
            && let Some(clear) = clear
        {
            clear.call();
        }
        focus.request_focus();
        true
    }

    fn current(self) -> Option<Recognition> {
        let active = self.recognition.get_non_reactive()?;
        if active.revision != self.field.text_revision() {
            self.cancel();
            return None;
        }
        Some(active)
    }

    fn on_event(self, event: SpeechEvent, focus: &FocusRef) {
        let Some(active) = self.current() else { return };
        if active.phase == Phase::RequestingAccess {
            return;
        }
        match event {
            SpeechEvent::Started => return,
            SpeechEvent::PartialTranscript(text) => {
                self.field.set_text(text);
                self.record(active.phase);
                return;
            }
            SpeechEvent::FinalTranscript(text) => {
                self.recognition.set(None);
                self.field.set_text(text);
            }
            SpeechEvent::Ended | SpeechEvent::Error(_) => self.recognition.set(None),
        }
        self.restore_focus(focus);
    }

    fn restore_focus(self, focus: &FocusRef) {
        // A late result must respect a move to another control.
        if self.action_focused.get_non_reactive() {
            focus.request_focus();
        }
    }

    fn abort(self, focus: &FocusRef) {
        self.cancel();
        self.restore_focus(focus);
    }

    fn start(self, prompt: &str, focus: &FocusRef) {
        let request = SpeechRequest::new().with_prompt(prompt);
        self.record(Phase::Listening);
        if start_speech_recognition(&request).is_err() {
            self.recognition.set(None);
            self.restore_focus(focus);
        }
    }

    fn permission_answer(self, answer: MicrophonePermission, prompt: &str, focus: &FocusRef) {
        let Some(active) = self.current() else { return };
        if answer != MicrophonePermission::Granted
            || microphone_permission() != MicrophonePermission::Granted
        {
            self.abort(focus);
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
            self.abort(focus);
        }
    }

    fn activate(self, prompt: &str, clear: Option<&Callback>, focus: &FocusRef) {
        match self.recognition.get_non_reactive().map(|r| r.phase) {
            None => match microphone_permission() {
                MicrophonePermission::Granted => self.start(prompt, focus),
                MicrophonePermission::Blocked => open_microphone_settings(),
                MicrophonePermission::Denied | MicrophonePermission::NotAsked => {
                    self.record(Phase::RequestingAccess);
                    request_microphone_permission();
                }
            },
            Some(Phase::Listening) => {
                self.record(Phase::Finalizing);
                if stop_speech_recognition().is_err() {
                    self.abort(focus);
                }
            }
            Some(Phase::RequestingAccess | Phase::Finalizing) => {
                self.dismiss(clear, focus);
            }
        }
    }
}

#[composable]
pub(super) fn SearchSpeech(input: SearchInput, focus: FocusRef) {
    if speech_supported() {
        CollectEvents(rememberSpeechEvents(), input.field.id(), move |event| {
            input.on_event(event, &focus);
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
        let prompt_on_grant = prompt.clone();
        let answer_focus = focus.clone();
        CollectEvents(
            rememberMicrophonePermissionEvents(),
            input.field.id(),
            move |answer| {
                input.permission_answer(answer, &prompt_on_grant, &answer_focus);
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
            Some(Phase::RequestingAccess | Phase::Finalizing) => {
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
            move || input.activate(&prompt, clear.as_ref(), &focus),
        );
    }
}
