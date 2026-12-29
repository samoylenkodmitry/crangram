// The gate replaces the private subtree, including its dialogs and keyboard handlers.

use std::cell::OnceCell;

use crangram_client::{LockAction, LockFailure, LockState};
use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{DeviceAuthAvailability, rememberDeviceAuthAvailability};

use crate::{
    presentation::{LockPrompt, LockViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled, glass_modal_modifier},
};

pub(crate) fn local_lock() -> CompositionLocal<Option<Handle<LockViewModel>>> {
    thread_local! {
        static SLOT: OnceCell<CompositionLocal<Option<Handle<LockViewModel>>>> = const { OnceCell::new() };
    }
    SLOT.with(|slot| slot.get_or_init(|| compositionLocalOf(|| None)).clone())
}

#[composable]
pub(crate) fn LockScreen(vm: Handle<LockViewModel>, state: LockState, palette: CrangramPalette) {
    Box(
        Modifier::empty().fill_max_size().test_tag("app-locked"),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Column(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding(18.0)
                        .width_in(0.0, 360.0)
                        .fill_max_width(),
                    24.0,
                    palette,
                )
                .padding(20.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    Text(
                        "CranGram is locked",
                        Modifier::empty(),
                        text_style(20.0, FontWeight::BOLD, palette.text_primary),
                    );
                    if state == LockState::ReadError {
                        LockNote("CranGram could not read the app lock setting.", palette);
                        PillButton(
                            "Retry".into(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("retry-device-lock"),
                            move || vm.get().on_retry(),
                        );
                    } else {
                        LockButton(vm, LockAction::Unlock, palette);
                    }
                },
            );
        },
    );
}

#[composable]
pub(crate) fn LockSettings(palette: CrangramPalette) {
    let Some(vm) = local_lock().current() else {
        return;
    };
    let state = vm.get().state().collectAsState().get();
    if state == LockState::Disabled
        && rememberDeviceAuthAvailability() == DeviceAuthAvailability::Unsupported
    {
        return;
    }
    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 16.0, palette).padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "App lock",
                Modifier::empty(),
                text_style(16.0, FontWeight::BOLD, palette.text_primary),
            );
            LockNote(
                "Require your device screen lock when you open or return to CranGram. Notifications hide names and message text.",
                palette,
            );
            if state == LockState::Open {
                PillButton(
                    "Lock now".into(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty().fill_max_width().test_tag("lock-now"),
                    move || vm.get().on_lock_now(),
                );
                LockButton(vm, LockAction::Disable, palette);
            } else if state == LockState::Disabled {
                LockButton(vm, LockAction::Enable, palette);
            }
        },
    );
}

#[composable]
fn LockButton(vm: Handle<LockViewModel>, action: LockAction, palette: CrangramPalette) {
    let available = rememberDeviceAuthAvailability();
    let prompt = vm.get().prompt().collectAsState().get();
    let (label, tag) = match action {
        LockAction::Enable => ("Turn on app lock", "enable-device-lock"),
        LockAction::Disable => ("Turn off app lock", "disable-device-lock"),
        LockAction::Unlock => ("Unlock", "unlock-device"),
    };
    if !available.can_authenticate() {
        LockNote(
            if available == DeviceAuthAvailability::NoScreenLock {
                "Set up a screen lock in your device settings."
            } else {
                "Device authentication is unavailable."
            },
            palette,
        );
    } else if let LockPrompt::Error(error) = prompt {
        LockNote(
            match error {
                LockFailure::Storage => "CranGram could not save the app lock setting.",
                LockFailure::Unavailable => "Device authentication is unavailable.",
                LockFailure::Failed | LockFailure::Cancelled => "Authentication failed. Try again.",
            },
            palette,
        );
    }
    let waiting = prompt == LockPrompt::Waiting;
    PillButtonEnabled(
        if waiting {
            "Waiting for device…"
        } else {
            label
        }
        .into(),
        palette.accent_soft,
        palette.accent_text,
        !waiting && available.can_authenticate(),
        Modifier::empty().fill_max_width().test_tag(tag),
        move || vm.get().on_confirm(action),
    );
}

#[composable]
fn LockNote(text: &'static str, palette: CrangramPalette) {
    Text(
        text,
        Modifier::empty(),
        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
    );
}
