// The gate replaces the private subtree, including its dialogs and keyboard handlers.

use std::cell::OnceCell;

use crangram_client::{IdleLock, LockAction, LockFailure, LockState};
use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{DeviceAuthAvailability, rememberDeviceAuthAvailability};

use crate::{
    presentation::{LockPrompt, LockViewModel},
    tab_lens::{Segment, SegmentedChoice},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, PillButton, PillButtonEnabled, SecureFieldSpec, StyledSecureField,
        glass_modal_modifier,
    },
};

pub(crate) fn local_lock() -> CompositionLocal<Option<Handle<LockViewModel>>> {
    thread_local! {
        static SLOT: OnceCell<CompositionLocal<Option<Handle<LockViewModel>>>> = const { OnceCell::new() };
    }
    SLOT.with(|slot| slot.get_or_init(|| compositionLocalOf(|| None)).clone())
}

#[composable]
pub(crate) fn LockScreen(vm: Handle<LockViewModel>, state: LockState, palette: CrangramPalette) {
    let has_pin = vm.get().pin_configured().collectAsState().get();
    let available = rememberDeviceAuthAvailability();
    let pin_field = remember(|| TextFieldState::new("")).with(Clone::clone);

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
                        if has_pin {
                            PinUnlockForm(vm, pin_field, palette);
                        }
                        if !has_pin || available.can_authenticate() {
                            LockButton(vm, LockAction::Unlock, palette);
                        }
                    }
                },
            );
        },
    );
}

#[composable]
fn PinUnlockForm(vm: Handle<LockViewModel>, pin_field: TextFieldState, palette: CrangramPalette) {
    let prompt = vm.get().prompt().collectAsState().get();
    let submit = Callback::new(move || {
        let candidate = pin_field.text();
        if vm.get().on_unlock_with_pin(&candidate) {
            pin_field.set_text("");
        }
    });
    if let LockPrompt::Error(
        err @ (LockFailure::WrongPin | LockFailure::InvalidPin | LockFailure::Storage),
    ) = prompt
    {
        Text(
            lock_failure_message(err),
            Modifier::empty().test_tag("unlock-pin-error"),
            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
        );
    }
    StyledSecureField(
        pin_field,
        SecureFieldSpec::new("Enter app passcode", TextObfuscationMode::Hidden)
            .with_submit(submit.clone()),
        Modifier::empty()
            .fill_max_width()
            .test_tag("unlock-pin-input"),
        palette,
    );
    PillButton(
        "Unlock with passcode".into(),
        palette.accent,
        palette.text_on_accent,
        Modifier::empty()
            .fill_max_width()
            .test_tag("unlock-pin-submit"),
        move || submit.call(),
    );
}

#[composable]
pub(crate) fn LockSettings(palette: CrangramPalette) {
    let Some(vm) = local_lock().current() else {
        return;
    };
    let state = vm.get().state().collectAsState().get();
    let has_pin = vm.get().pin_configured().collectAsState().get();
    let available = rememberDeviceAuthAvailability();

    Column(
        crate::row_group::group_part().test_tag("settings-app-lock-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "App lock",
                Modifier::empty(),
                text_style(16.0, FontWeight::BOLD, palette.text_primary),
            );
            LockNote(
                "Protect CranGram with your device screen lock or a local app passcode. Notifications hide names and message text while enabled.",
                palette,
            );
            if state == LockState::Open {
                IdleLockSelector(vm, palette, available.can_authenticate());
                PillButton(
                    "Lock now".into(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty().fill_max_width().test_tag("lock-now"),
                    move || vm.get().on_lock_now(),
                );
                if available.can_authenticate() {
                    LockButton(vm, LockAction::Disable, palette);
                }
            } else if state == LockState::Disabled && available.can_authenticate() {
                LockButton(vm, LockAction::Enable, palette);
            }
            if state != LockState::Locked && state != LockState::ReadError {
                LocalPasscodeEditor(vm, has_pin, palette);
            }
        },
    );
}

#[composable]
fn IdleLockSelector(vm: Handle<LockViewModel>, palette: CrangramPalette, has_device_button: bool) {
    let current = vm.get().idle_lock().collectAsState().get();
    let prompt = vm.get().prompt().collectAsState().get();
    let choices = [
        ("Off", "off", IdleLock::Off),
        ("1 min", "1m", IdleLock::Minute),
        ("5 min", "5m", IdleLock::FiveMinutes),
        ("1 hr", "1h", IdleLock::Hour),
        ("5 hr", "5h", IdleLock::FiveHours),
    ];
    Text(
        "Lock after inactivity",
        Modifier::empty(),
        text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
    );
    SegmentedChoice(
        choices
            .iter()
            .map(|(label, tag, _)| Segment::tagged(*label, format!("idle-lock-{tag}")))
            .collect(),
        choices
            .iter()
            .position(|(_, _, value)| Ok(*value) == current),
        palette,
        move |at| vm.get().on_idle_lock(choices[at].2),
    );
    if current.is_err() {
        LockNote(
            "CranGram could not read the timeout. It will lock after one minute. Choose a timeout to save it again.",
            palette,
        );
    } else {
        LockNote("CranGram always locks when you leave the app.", palette);
    }
    if let LockPrompt::Error(LockFailure::Storage) = prompt
        && !has_device_button
    {
        LockNote(lock_failure_message(LockFailure::Storage), palette);
    }
}

#[composable]
fn LocalPasscodeEditor(vm: Handle<LockViewModel>, has_pin: bool, palette: CrangramPalette) {
    let current_field = remember(|| TextFieldState::new("")).with(Clone::clone);
    let new_field = remember(|| TextFieldState::new("")).with(Clone::clone);
    let confirm_field = remember(|| TextFieldState::new("")).with(Clone::clone);
    let feedback = rememberMutableStateOf::<Option<(bool, &'static str)>>(|| None);
    let prompt = vm.get().prompt().collectAsState().get();

    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_each(0.0, 4.0, 0.0, 0.0)
            .test_tag("settings-pin-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                if has_pin {
                    "Local passcode: Enabled"
                } else {
                    "Local app passcode (PIN)"
                },
                Modifier::empty().test_tag("settings-pin-status"),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if let Some((is_err, msg)) = feedback.get() {
                Text(
                    msg,
                    Modifier::empty().test_tag("settings-pin-feedback"),
                    text_style(
                        12.0,
                        FontWeight::MEDIUM,
                        if is_err {
                            palette.danger_red
                        } else {
                            palette.accent_text
                        },
                    ),
                );
            } else if let LockPrompt::Error(
                err @ (LockFailure::WrongPin | LockFailure::InvalidPin),
            ) = prompt
            {
                Text(
                    lock_failure_message(err),
                    Modifier::empty().test_tag("settings-pin-feedback"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            if has_pin {
                StyledSecureField(
                    current_field,
                    SecureFieldSpec::new("Current passcode", TextObfuscationMode::Hidden),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("settings-pin-current"),
                    palette,
                );
            }
            StyledSecureField(
                new_field,
                SecureFieldSpec::new(
                    if has_pin {
                        "New passcode (4–32 chars)"
                    } else {
                        "Set passcode (4–32 chars)"
                    },
                    TextObfuscationMode::Hidden,
                ),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-pin-new"),
                palette,
            );
            StyledSecureField(
                confirm_field,
                SecureFieldSpec::new("Confirm passcode", TextObfuscationMode::Hidden),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-pin-confirm"),
                palette,
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButton(
                        if has_pin {
                            "Change passcode"
                        } else {
                            "Enable passcode"
                        }
                        .into(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0).test_tag("settings-pin-save"),
                        move || {
                            let new_pin = new_field.text();
                            let confirm_pin = confirm_field.text();
                            if new_pin != confirm_pin {
                                feedback.set(Some((true, "Passcodes do not match.")));
                                return;
                            }
                            let cur = current_field.text();
                            let cur_opt = has_pin.then_some(cur.as_str());
                            if vm.get().on_set_pin(cur_opt, &new_pin) {
                                current_field.set_text("");
                                new_field.set_text("");
                                confirm_field.set_text("");
                                feedback.set(Some((false, "Local passcode saved.")));
                            } else {
                                feedback.set(None);
                            }
                        },
                    );
                    if has_pin {
                        PillButton(
                            "Remove".into(),
                            palette.surface,
                            palette.danger_red,
                            Modifier::empty().test_tag("settings-pin-remove"),
                            move || {
                                let cur = current_field.text();
                                if vm.get().on_remove_pin(&cur) {
                                    current_field.set_text("");
                                    new_field.set_text("");
                                    confirm_field.set_text("");
                                    feedback.set(Some((false, "Local passcode removed.")));
                                } else {
                                    feedback.set(None);
                                }
                            },
                        );
                    }
                },
            );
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
        LockNote(lock_failure_message(error), palette);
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

const fn lock_failure_message(error: LockFailure) -> &'static str {
    match error {
        LockFailure::Storage => "CranGram could not save the app lock setting.",
        LockFailure::Unavailable => "Device authentication is unavailable.",
        LockFailure::InvalidPin => "Passcode must be 4–32 characters.",
        LockFailure::WrongPin => "Incorrect passcode. Try again.",
        LockFailure::Failed | LockFailure::Cancelled => "Authentication failed. Try again.",
    }
}

#[composable]
fn LockNote(text: &'static str, palette: CrangramPalette) {
    Text(
        text,
        Modifier::empty(),
        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
    );
}
