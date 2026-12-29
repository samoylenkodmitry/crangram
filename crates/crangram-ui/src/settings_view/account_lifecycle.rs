// Liquid Glass Settings modals for phone number changes and explicit immediate account deletion (A10).

use crangram_client::{
    DELETE_CONFIRMATION_PHRASE, PhoneChangeStage, is_delete_confirmation_valid,
    validate_change_phone_number,
};
use cranpose::{
    TextFieldBuffer,
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, TextFieldState, TextObfuscationMode, VerticalAlignment,
        composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    presentation::AccountLifecycleViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButtonEnabled,
        SecureFieldSpec, StyledSecureField, StyledTextField, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn ChangePhoneDialog(
    services: Handle<AppServices>,
    current_phone: Option<String>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let vm = viewModel("account-change-phone", move |scope| {
        AccountLifecycleViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let phone_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let code_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let local_error = rememberMutableStateOf(|| None::<String>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let cleared_seq = rememberMutableStateOf(|| state.phone_completed_seq);
    let completed_seq = state.phone_completed_seq;
    LaunchedEffect(completed_seq, async move |_| {
        if completed_seq > cleared_seq.get_non_reactive() {
            cleared_seq.set(completed_seq);
            phone_field.edit(TextFieldBuffer::clear);
            code_field.edit(TextFieldBuffer::clear);
        }
    });

    let dismiss_bg = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let st = state.clone();
            let close = on_close.clone();
            let cur_phone = current_phone.clone();
            LiquidTheme(palette.liquid_theme(), move || {
                let st_col = st.clone();
                let close_col = close.clone();
                let cur_col = cur_phone.clone();
                Box(
                    glass_modal_modifier(
                        Modifier::empty()
                            .test_tag("change-phone-dialog")
                            .width_in(300.0, 460.0)
                            .height_in(0.0, 560.0),
                        20.0,
                        palette,
                    )
                    .clip_to_bounds(),
                    BoxSpec::new(),
                    move || {
                        let st_inner = st_col.clone();
                        let close_hdr = close_col.clone();
                        let cur_inner = cur_col.clone();
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .vertical_scroll(scroll, false)
                                .padding(18.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                            move || {
                                DialogHeader(
                                    IconKind::Phone,
                                    "Change Phone Number",
                                    palette.accent_text,
                                    close_hdr.clone(),
                                    palette,
                                );
                                GlassHairline(palette, 0.0, 0.0);

                                if let Some(cur) = cur_inner.as_deref().filter(|p| !p.is_empty()) {
                                    Text(
                                        format!("Current number: {cur}"),
                                        Modifier::empty(),
                                        text_style(
                                            12.5,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                    );
                                }
                                if let Some(err) =
                                    local_error.get().or_else(|| st_inner.phone_error.clone())
                                {
                                    Text(
                                        err,
                                        Modifier::empty().test_tag("change-phone-error"),
                                        text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                    );
                                }
                                if let Some(msg) = st_inner.phone_status.clone() {
                                    Text(
                                        msg,
                                        Modifier::empty().test_tag("change-phone-status"),
                                        text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                                    );
                                }

                                match st_inner.phone_stage.clone() {
                                    PhoneChangeStage::EnterPhone => {
                                        let phone_text = phone_field.text();
                                        Text(
                                            "Enter the new phone number in international format. Your chats, media, and contacts stay linked to this account.",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                        StyledTextField(
                                            phone_field,
                                            InputFieldSpec::single_line("+1 555 010 9999"),
                                            Modifier::empty()
                                                .fill_max_width()
                                                .test_tag("change-phone-input"),
                                            palette,
                                        );
                                        let busy = st_inner.phone_busy;
                                        let submit_phone = phone_text;
                                        PillButtonEnabled(
                                            if busy {
                                                "Sending code…".to_owned()
                                            } else {
                                                "Send Verification Code".to_owned()
                                            },
                                            palette.accent,
                                            palette.text_on_accent,
                                            !busy && !submit_phone.trim().is_empty(),
                                            Modifier::empty()
                                                .fill_max_width()
                                                .test_tag("change-phone-send-btn"),
                                            move || match validate_change_phone_number(
                                                &submit_phone,
                                            ) {
                                                Ok(valid) => {
                                                    local_error.set(None);
                                                    vm.get().on_send_change_phone_code(valid);
                                                }
                                                Err(err) => {
                                                    local_error.set(Some(err.to_owned()));
                                                }
                                            },
                                        );
                                    }
                                    PhoneChangeStage::VerifyCode {
                                        phone_number,
                                        delivery_label,
                                        ..
                                    } => {
                                        let code_text = code_field.text();
                                        Text(
                                            format!(
                                                "Enter the code sent via {delivery_label} to {phone_number}."
                                            ),
                                            Modifier::empty()
                                                .test_tag("change-phone-verify-prompt"),
                                            text_style(
                                                13.0,
                                                FontWeight::MEDIUM,
                                                palette.text_primary,
                                            ),
                                        );
                                        StyledTextField(
                                            code_field,
                                            InputFieldSpec::single_line("Verification code"),
                                            Modifier::empty()
                                                .fill_max_width()
                                                .test_tag("change-phone-code-input"),
                                            palette,
                                        );
                                        let busy = st_inner.phone_busy;
                                        let submit_code = code_text;
                                        PillButtonEnabled(
                                            if busy {
                                                "Updating number…".to_owned()
                                            } else {
                                                "Confirm New Number".to_owned()
                                            },
                                            palette.accent,
                                            palette.text_on_accent,
                                            !busy && !submit_code.trim().is_empty(),
                                            Modifier::empty()
                                                .fill_max_width()
                                                .test_tag("change-phone-confirm-btn"),
                                            move || {
                                                local_error.set(None);
                                                vm.get()
                                                    .on_confirm_change_phone(submit_code.clone());
                                            },
                                        );
                                        Row(
                                            Modifier::empty().fill_max_width(),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(8.0),
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                PillButtonEnabled(
                                                    "Resend Code".to_owned(),
                                                    palette.surface_elevated,
                                                    palette.accent_text,
                                                    !busy,
                                                    Modifier::empty()
                                                        .weight(1.0)
                                                        .test_tag("change-phone-resend-btn"),
                                                    move || vm.get().on_resend_change_phone_code(),
                                                );
                                                PillButtonEnabled(
                                                    "Cancel".to_owned(),
                                                    palette.surface_elevated,
                                                    palette.danger_red,
                                                    !busy,
                                                    Modifier::empty()
                                                        .weight(1.0)
                                                        .test_tag("change-phone-cancel-btn"),
                                                    move || {
                                                        code_field.edit(TextFieldBuffer::clear);
                                                        vm.get().on_cancel_change_phone_code();
                                                    },
                                                );
                                            },
                                        );
                                    }
                                }
                            },
                        );
                        CrangramVerticalScrollbar(
                            scroll,
                            palette,
                            Modifier::empty()
                                .align(Alignment::CENTER_END)
                                .fill_max_height(),
                        );
                    },
                );
            });
        },
    );
}

#[composable]
pub(crate) fn DeleteAccountDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let vm = viewModel("account-delete", move |scope| {
        AccountLifecycleViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let confirm_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let reason_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let password_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let dismiss_bg = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let st = state.clone();
            let close = on_close.clone();
            LiquidTheme(palette.liquid_theme(), move || {
                let st_col = st.clone();
                let close_col = close.clone();
                Box(
                    glass_modal_modifier(
                        Modifier::empty()
                            .test_tag("delete-account-dialog")
                            .width_in(300.0, 460.0)
                            .height_in(0.0, 620.0),
                        20.0,
                        palette,
                    )
                    .clip_to_bounds(),
                    BoxSpec::new(),
                    move || {
                        let st_inner = st_col.clone();
                        let close_hdr = close_col.clone();
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .vertical_scroll(scroll, false)
                                .padding(18.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                            move || {
                                DialogHeader(
                                    IconKind::Trash,
                                    "Delete Account Permanently",
                                    palette.danger_red,
                                    close_hdr.clone(),
                                    palette,
                                );
                                GlassHairline(palette, 0.0, 0.0);

                                Text(
                                    "This permanently deletes your Telegram account, cloud messages, contacts, and groups. This action cannot be undone and is completely separate from logging out.",
                                    Modifier::empty(),
                                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                );

                                if let Some(err) = st_inner.delete_error.clone() {
                                    Text(
                                        err,
                                        Modifier::empty().test_tag("delete-account-error"),
                                        text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                    );
                                }

                                let confirm_text = confirm_field.text();
                                let reason_text = reason_field.text();
                                let password_text = password_field.text();
                                let phrase_ok = is_delete_confirmation_valid(&confirm_text);

                                Text(
                                    format!(
                                        "Type {DELETE_CONFIRMATION_PHRASE} below to enable permanent deletion:"
                                    ),
                                    Modifier::empty(),
                                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                                );
                                StyledTextField(
                                    confirm_field,
                                    InputFieldSpec::single_line(DELETE_CONFIRMATION_PHRASE),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("delete-account-confirm-input"),
                                    palette,
                                );

                                StyledTextField(
                                    reason_field,
                                    InputFieldSpec::single_line("Reason for leaving (optional)"),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("delete-account-reason-input"),
                                    palette,
                                );

                                let pw_placeholder = match st_inner.delete_password_hint.as_deref()
                                {
                                    Some(hint) => format!("Two-step password (hint: {hint})"),
                                    None if st_inner.delete_requires_password => {
                                        "Two-step password (required)".to_owned()
                                    }
                                    None => "Two-step password (if enabled)".to_owned(),
                                };
                                StyledSecureField(
                                    password_field,
                                    SecureFieldSpec::new(
                                        pw_placeholder,
                                        TextObfuscationMode::Hidden,
                                    ),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("delete-account-password-input"),
                                    palette,
                                );

                                let busy = st_inner.delete_busy;
                                let pw_ready =
                                    !st_inner.delete_requires_password || !password_text.is_empty();
                                let submit_confirm = confirm_text;
                                let submit_reason = reason_text;
                                let submit_pw = password_text;

                                PillButtonEnabled(
                                    if busy {
                                        "Deleting account…".to_owned()
                                    } else {
                                        "Permanently Delete Account".to_owned()
                                    },
                                    palette.danger_red,
                                    palette.text_on_accent,
                                    !busy && phrase_ok && pw_ready,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("delete-account-submit"),
                                    move || {
                                        vm.get().on_delete_account(
                                            submit_confirm.clone(),
                                            submit_reason.clone(),
                                            submit_pw.clone(),
                                        );
                                    },
                                );
                            },
                        );
                        CrangramVerticalScrollbar(
                            scroll,
                            palette,
                            Modifier::empty()
                                .align(Alignment::CENTER_END)
                                .fill_max_height(),
                        );
                    },
                );
            });
        },
    );
}

#[composable]
fn DialogHeader(
    icon: IconKind,
    title: &str,
    icon_color: cranpose::prelude::Color,
    on_close: Callback,
    palette: CrangramPalette,
) {
    let title_owned = title.to_owned();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let t = title_owned.clone();
            let close_btn = on_close.clone();
            Row(
                Modifier::empty().weight(1.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(icon, icon_color, 18.0);
                    Text(
                        t.clone(),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                    );
                },
            );
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                move || close_btn.call(),
            );
        },
    );
}
