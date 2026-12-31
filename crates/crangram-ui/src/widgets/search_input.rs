// Each field owns its recognition session. Manual edits take precedence over speech.
use cranpose::{
    DisposableEffect, LaunchedEffect, MutableState,
    prelude::{CollectEvents, Color, Modifier, TextFieldState, composable, mutableStateOf},
};
use cranpose_coroflow::{CollectFlow, snapshotFlow};
use cranpose_services::{
    MicrophonePermission, SpeechEvent, SpeechRequest, cancel_speech_recognition,
    microphone_permission, open_microphone_settings, rememberMicrophonePermission,
    rememberSpeechEvents, request_microphone_permission, speech_supported,
    start_speech_recognition, stop_speech_recognition,
};

use super::Callback;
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
}

impl SearchInput {
    pub(crate) fn new(query: impl Into<String>) -> Self {
        Self {
            field: TextFieldState::new(query),
            recognition: mutableStateOf(None),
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

    pub(super) fn dismiss(self, clear: Option<&Callback>) -> bool {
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

    fn on_event(self, event: SpeechEvent) {
        let Some(active) = self.current() else { return };
        if active.phase == Phase::RequestingAccess {
            return;
        }
        match event {
            SpeechEvent::Started => {}
            SpeechEvent::PartialTranscript(text) => {
                self.field.set_text(text);
                self.record(active.phase);
            }
            SpeechEvent::FinalTranscript(text) => {
                self.recognition.set(None);
                self.field.set_text(text);
            }
            SpeechEvent::Ended | SpeechEvent::Error(_) => self.recognition.set(None),
        }
    }

    fn start(self, prompt: &str) {
        let request = SpeechRequest::new().with_prompt(prompt);
        self.record(Phase::Listening);
        if start_speech_recognition(&request).is_err() {
            self.recognition.set(None);
        }
    }

    fn permission_changed(self, access: MicrophonePermission, prompt: &str) {
        if !matches!(self.current(), Some(active) if active.phase == Phase::RequestingAccess) {
            return;
        }
        match access {
            MicrophonePermission::Granted => self.start(prompt),
            MicrophonePermission::Denied | MicrophonePermission::Blocked => {
                self.recognition.set(None);
            }
            MicrophonePermission::NotAsked => {}
        }
    }

    fn activate(self, prompt: &str, clear: Option<&Callback>) {
        match self.recognition.get_non_reactive().map(|r| r.phase) {
            None => match microphone_permission() {
                MicrophonePermission::Granted => self.start(prompt),
                MicrophonePermission::Blocked => open_microphone_settings(),
                MicrophonePermission::Denied | MicrophonePermission::NotAsked => {
                    self.record(Phase::RequestingAccess);
                    request_microphone_permission();
                }
            },
            Some(Phase::Listening) => {
                self.record(Phase::Finalizing);
                if stop_speech_recognition().is_err() {
                    self.cancel();
                }
            }
            Some(Phase::RequestingAccess | Phase::Finalizing) => {
                self.dismiss(clear);
            }
        }
    }
}

#[composable]
pub(super) fn SearchSpeech(input: SearchInput) {
    if speech_supported() {
        CollectEvents(rememberSpeechEvents(), input.field.id(), move |event| {
            input.on_event(event);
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
            move || clear.call(),
        );
    } else if speech_supported() {
        let access = rememberMicrophonePermission().get();
        let prompt_on_grant = prompt.clone();
        LaunchedEffect(access, async move |_| {
            input.permission_changed(access, &prompt_on_grant);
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
                .content_description(label)
                .test_tag("search-dictation-btn"),
            move || input.activate(&prompt, clear.as_ref()),
        );
    }
}
