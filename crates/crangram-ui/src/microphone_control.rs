//! Shared microphone labels and actions for recording and room controls.

use cranpose::prelude::{CollectEvents, composable, rememberEventStream};
use cranpose_services::{
    AudioFocus, MicrophoneAction, MicrophonePermission, observe_audio_focus,
    rememberMicrophoneAction, rememberMicrophonePermission,
};

use crate::icons::IconKind;

#[derive(Clone, Copy)]
pub(crate) struct MicrophoneControl {
    action: MicrophoneAction,
    pending: bool,
    blocked: bool,
}

#[composable]
pub(crate) fn rememberMicrophoneControl(
    target: impl PartialEq + 'static,
    on_granted: impl Fn() + 'static,
) -> MicrophoneControl {
    let action = rememberMicrophoneAction(target, on_granted);
    MicrophoneControl {
        action,
        pending: action.pending(),
        blocked: rememberMicrophonePermission().get() == MicrophonePermission::Blocked,
    }
}

impl MicrophoneControl {
    pub(crate) fn icon(self) -> IconKind {
        if self.pending {
            IconKind::Close
        } else if self.blocked {
            IconKind::Lock
        } else {
            IconKind::Mic
        }
    }

    pub(crate) fn label(self, allowed: &'static str) -> &'static str {
        if self.pending {
            "Cancel microphone request"
        } else if self.blocked {
            "Open microphone settings"
        } else {
            allowed
        }
    }

    pub(crate) fn press(self) {
        if self.pending {
            self.action.cancel();
        } else {
            self.action.launch();
        }
    }
}

// Loss and gain can arrive in the same frame. The recorder must still see the loss.
#[composable]
pub(crate) fn OnAudioFocusChange(on_change: impl Fn(AudioFocus) + 'static) {
    let events = rememberEventStream((), |sender| {
        observe_audio_focus(move |focus| sender.send(focus))
    });
    CollectEvents(events, (), on_change);
}

/// Interrupts only a live microphone when its permission disappears.
#[composable]
pub(crate) fn OnMicrophoneRevoked(on_revoke: impl Fn() + 'static) {
    let permission = rememberMicrophonePermission().get();
    cranpose::LaunchedEffect(permission, async move |_| {
        if permission != MicrophonePermission::Granted
            && cranpose_services::microphone_permission() != MicrophonePermission::Granted
        {
            on_revoke();
        }
    });
}
