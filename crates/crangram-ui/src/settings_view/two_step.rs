//! Liquid Glass Settings modal for Two-Step Verification password & recovery email (`A03`).

use crangram_client::{TwoStepPasswordDraft, TwoStepState};
use cranpose::{
    TextFieldBuffer,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, TextFieldState, TextObfuscationMode, VerticalAlignment,
        composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::TwoStepViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, ConfirmActionRow, CrangramVerticalScrollbar, InputFieldSpec, PillButton,
        PillButtonEnabled, SecureFieldSpec, StyledSecureField, StyledTextField,
        glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn TwoStepDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let vm = viewModel((), move |scope| {
        TwoStepViewModel::new(scope, services.get().as_ref())
    });
    LaunchedEffect((), move |_| async move {
        vm.get().on_refresh();
    });

    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let current_pw = remember(|| TextFieldState::new("")).with(|s| *s);
    let new_pw = remember(|| TextFieldState::new("")).with(|s| *s);
    let confirm_pw = remember(|| TextFieldState::new("")).with(|s| *s);
    let hint_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let email_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let email_code_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let local_error = rememberMutableStateOf(|| None::<String>);
    let confirm_disable = rememberMutableStateOf(|| false);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let cleared_seq = rememberMutableStateOf(|| state.completed_seq);
    let completed_seq = state.completed_seq;
    LaunchedEffect(completed_seq, async move |_| {
        if completed_seq > cleared_seq.get_non_reactive() {
            cleared_seq.set(completed_seq);
            current_pw.edit(TextFieldBuffer::clear);
            new_pw.edit(TextFieldBuffer::clear);
            confirm_pw.edit(TextFieldBuffer::clear);
            hint_field.edit(TextFieldBuffer::clear);
            email_code_field.edit(TextFieldBuffer::clear);
        }
    });

    let dismiss_bg = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let st = state.clone();
            let close = on_close.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("two-step-dialog")
                        .width_in(300.0, 460.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st_col = st.clone();
                    let close_col = close.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            let st = st_col.clone();
                            let close_hdr = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Two-Step Verification",
                                        Modifier::empty(),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let c = close_hdr.clone();
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || c.call(),
                                    );
                                },
                            );

                            if let Some(err) = local_error.get().or_else(|| st.error.clone()) {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("two-step-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = st.status_message.clone() {
                                Text(
                                    msg,
                                    Modifier::empty().test_tag("two-step-status"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            if !st.loaded {
                                UnloadedCard(st.loading, palette, vm);
                                return;
                            }

                            StatusSummaryCard(st.clone(), palette);

                            if let Some(pattern) = st.email_unconfirmed_pattern.clone() {
                                PendingEmailCard(pattern, email_code_field, st.busy, palette, vm);
                            }

                            PasswordFormCard(
                                PasswordFormFields {
                                    has_password: st.has_password,
                                    busy: st.busy,
                                    current_pw,
                                    new_pw,
                                    confirm_pw,
                                    hint_field,
                                    email_field,
                                },
                                local_error,
                                confirm_disable,
                                palette,
                                vm,
                            );

                            RecoveryEmailCard(
                                st.has_password,
                                st.busy,
                                current_pw,
                                email_field,
                                local_error,
                                palette,
                                vm,
                            );
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn UnloadedCard(loading: bool, palette: CrangramPalette, vm: Handle<TwoStepViewModel>) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(14.0)
            .test_tag("two-step-unloaded"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if loading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(18.0, 18.0),
                            palette.accent,
                            2.0,
                        );
                    }
                    Text(
                        if loading {
                            "Loading two-step verification status…"
                        } else {
                            "Two-step verification status is not loaded yet."
                        },
                        Modifier::empty(),
                        text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            PillButtonEnabled(
                "Retry Load".to_owned(),
                palette.accent,
                palette.text_on_accent,
                !loading,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-retry-load"),
                move || vm.get().on_refresh(),
            );
        },
    );
}

#[composable]
fn StatusSummaryCard(state: TwoStepState, palette: CrangramPalette) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("two-step-summary"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                if state.has_password {
                    "Cloud password is ON"
                } else {
                    "Cloud password is OFF"
                },
                Modifier::empty(),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
            );
            if !state.hint.is_empty() {
                Text(
                    format!("Hint: {}", state.hint),
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }
            Text(
                if state.has_recovery {
                    "Recovery email is verified."
                } else {
                    "No verified recovery email linked."
                },
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}

#[composable]
fn PendingEmailCard(
    pattern: String,
    code_field: TextFieldState,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<TwoStepViewModel>,
) {
    let code_text = code_field.text();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("two-step-pending-email"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                format!("Confirm recovery email ({pattern})"),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            StyledTextField(
                code_field,
                InputFieldSpec::single_line("Email verification code"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-email-code-input"),
                palette,
            );
            let submit_code = code_text.clone();
            PillButtonEnabled(
                "Confirm Email".to_owned(),
                palette.accent,
                palette.text_on_accent,
                !busy && !submit_code.trim().is_empty(),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-email-confirm"),
                move || vm.get().on_confirm_email(submit_code.clone()),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PillButtonEnabled(
                        "Resend Code".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !busy,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("two-step-email-resend"),
                        move || vm.get().on_resend_email(),
                    );
                    PillButtonEnabled(
                        "Cancel Email".to_owned(),
                        palette.surface_elevated,
                        palette.danger_red,
                        !busy,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("two-step-email-cancel"),
                        move || vm.get().on_cancel_email(),
                    );
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct PasswordFormFields {
    has_password: bool,
    busy: bool,
    current_pw: TextFieldState,
    new_pw: TextFieldState,
    confirm_pw: TextFieldState,
    hint_field: TextFieldState,
    email_field: TextFieldState,
}

#[composable]
fn PasswordFormCard(
    fields: PasswordFormFields,
    local_error: cranpose::prelude::MutableState<Option<String>>,
    confirm_disable: cranpose::prelude::MutableState<bool>,
    palette: CrangramPalette,
    vm: Handle<TwoStepViewModel>,
) {
    let reveal_current = rememberMutableStateOf(|| false);
    let reveal_new = rememberMutableStateOf(|| false);
    let PasswordFormFields {
        has_password,
        busy,
        current_pw,
        new_pw,
        confirm_pw,
        hint_field,
        email_field,
    } = fields;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                if has_password {
                    "Change Cloud Password"
                } else {
                    "Set Cloud Password"
                },
                Modifier::empty(),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
            );
            if has_password {
                StyledSecureField(
                    current_pw,
                    SecureFieldSpec::new(
                        "Current password",
                        if reveal_current.get() {
                            TextObfuscationMode::Visible
                        } else {
                            TextObfuscationMode::Hidden
                        },
                    )
                    .with_reveal_toggle(reveal_current),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("two-step-current-password"),
                    palette,
                );
            }
            StyledSecureField(
                new_pw,
                SecureFieldSpec::new(
                    "New password",
                    if reveal_new.get() {
                        TextObfuscationMode::Visible
                    } else {
                        TextObfuscationMode::Hidden
                    },
                )
                .with_reveal_toggle(reveal_new),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-new-password"),
                palette,
            );
            StyledSecureField(
                confirm_pw,
                SecureFieldSpec::new("Confirm new password", TextObfuscationMode::Hidden),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-confirm-password"),
                palette,
            );
            StyledTextField(
                hint_field,
                InputFieldSpec::single_line("Password hint (optional)"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-hint-input"),
                palette,
            );
            PillButtonEnabled(
                if busy {
                    "Saving…"
                } else if has_password {
                    "Change Password"
                } else {
                    "Set Password"
                }
                .to_owned(),
                palette.accent,
                palette.text_on_accent,
                !busy,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-save-password"),
                move || {
                    let cur = current_pw.text();
                    let next = new_pw.text();
                    let conf = confirm_pw.text();
                    if has_password && cur.is_empty() {
                        local_error.set(Some("Enter your current password.".into()));
                        return;
                    }
                    if next.is_empty() {
                        local_error.set(Some("Enter a new password.".into()));
                        return;
                    }
                    if next != conf {
                        local_error.set(Some("New passwords do not match.".into()));
                        return;
                    }
                    local_error.set(None);
                    let email_raw = email_field.text().trim().to_owned();
                    vm.get().on_save_password(TwoStepPasswordDraft {
                        current_password: has_password.then(|| cur.into()),
                        new_password: next.into(),
                        hint: hint_field.text(),
                        recovery_email: (!email_raw.is_empty()).then_some(email_raw),
                    });
                },
            );

            if has_password {
                if confirm_disable.get() {
                    ConfirmActionRow(
                        "Turn off two-step verification?",
                        "Confirm Turn Off",
                        palette,
                        move || {
                            let cur = current_pw.text();
                            if cur.is_empty() {
                                local_error.set(Some("Enter your current password first.".into()));
                                confirm_disable.set(false);
                                return;
                            }
                            local_error.set(None);
                            vm.get().on_disable_password(cur);
                            confirm_disable.set(false);
                        },
                        move || confirm_disable.set(false),
                    );
                } else {
                    PillButton(
                        "Turn Off Two-Step Verification".to_owned(),
                        palette.surface_elevated,
                        palette.danger_red,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("two-step-disable-btn"),
                        move || confirm_disable.set(true),
                    );
                }
            }
        },
    );
}

#[composable]
fn RecoveryEmailCard(
    has_password: bool,
    busy: bool,
    current_pw: TextFieldState,
    email_field: TextFieldState,
    local_error: cranpose::prelude::MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<TwoStepViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Recovery Email",
                Modifier::empty(),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
            );
            StyledTextField(
                email_field,
                InputFieldSpec::single_line("Recovery email address"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-email-input"),
                palette,
            );
            PillButtonEnabled(
                "Save Recovery Email".to_owned(),
                palette.surface_elevated,
                palette.accent_text,
                !busy,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("two-step-save-email"),
                move || {
                    let email = email_field.text().trim().to_owned();
                    if email.is_empty() {
                        local_error.set(Some("Enter a recovery email address.".into()));
                        return;
                    }
                    let cur = current_pw.text();
                    if has_password && cur.is_empty() {
                        local_error.set(Some(
                            "Enter your current password above to update recovery email.".into(),
                        ));
                        return;
                    }
                    local_error.set(None);
                    vm.get()
                        .on_update_recovery_email(has_password.then_some(cur), email);
                },
            );
        },
    );
}
