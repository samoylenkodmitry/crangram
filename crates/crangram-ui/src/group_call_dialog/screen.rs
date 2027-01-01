use crangram_client::{
    GroupAudioState, GroupCallScreenShareAction as Action, GroupScreenShare as State,
};
use cranpose::{
    prelude::{Modifier, Text, composable, rememberMutableStateOf},
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::GroupCallViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButtonEnabled,
};

#[composable]
pub(super) fn Controls(
    audio: GroupAudioState,
    state: State,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    if state != State::Off {
        let label = match state {
            State::Starting => "Cancel screen share",
            State::Sharing => "Stop sharing screen",
            State::Stopping => "Stopping screen share…",
            State::Off => return,
        };
        PillButtonEnabled(
            label.into(),
            palette.accent,
            palette.text_on_accent,
            state != State::Stopping,
            Modifier::empty().test_tag("group-call-screen-stop"),
            move || vm.get().on_toggle_screen_share(audio.visit, Action::Stop),
        );
        return;
    }
    let confirm = rememberMutableStateOf(|| false);
    let enabled = audio.ready && !busy;
    if !confirm.get() {
        PillButtonEnabled(
            "Share screen…".into(),
            palette.surface_elevated,
            palette.text_primary,
            enabled,
            Modifier::empty().test_tag("group-call-screen-share"),
            move || confirm.set(true),
        );
        return;
    }
    Text(
        "Everyone in this call can see your screen, including notifications. Screen audio stays off.",
        Modifier::empty(),
        text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
    );
    PillButtonEnabled(
        "Start sharing".into(),
        palette.accent,
        palette.text_on_accent,
        enabled,
        Modifier::empty().test_tag("group-call-screen-confirm"),
        move || {
            confirm.set(false);
            vm.get().on_toggle_screen_share(audio.visit, Action::Start);
        },
    );
    PillButtonEnabled(
        "Cancel".into(),
        palette.surface_elevated,
        palette.text_primary,
        true,
        Modifier::empty().test_tag("group-call-screen-cancel"),
        move || confirm.set(false),
    );
}
