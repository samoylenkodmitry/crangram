// Liquid Glass Settings modal for Telegram Passkey management (`A04`).

use crangram_client::{PasskeyChallengeView, PasskeyEntry, PasskeyRegistrationCredential};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, TextFieldState, VerticalAlignment, composable, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};
use cranpose_services::{
    PasskeyAvailability, PasskeyError, base64url_encode, register_passkey,
    rememberPasskeyAvailability,
};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::PasskeysViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, ConfirmActionRow, CrangramVerticalScrollbar, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn PasskeysDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let vm = viewModel((), move |scope| {
        PasskeysViewModel::new(scope, services.get().as_ref())
    });
    LaunchedEffect((), move |_| async move {
        vm.get().on_refresh();
    });

    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let confirm_delete_id = rememberMutableStateOf(|| None::<String>);
    let local_error = rememberMutableStateOf(|| None::<String>);
    let cred_id_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let client_data_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let attestation_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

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
                        .test_tag("passkeys-dialog")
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
                                        "Passkeys",
                                        Modifier::empty(),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let close_btn = close_hdr.clone();
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                6.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            PillButton(
                                                "Refresh".into(),
                                                palette.surface,
                                                palette.accent_text,
                                                Modifier::empty().test_tag("passkeys-refresh"),
                                                move || vm.get().on_refresh(),
                                            );
                                            let c = close_btn.clone();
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
                                },
                            );

                            Text(
                                "Sign in with WebAuthn passkeys stored in your device keychain or security key.",
                                Modifier::empty(),
                                text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                            );

                            if let Some(err) = local_error.get().or_else(|| st.error.clone()) {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("passkeys-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = &st.status_message {
                                Text(
                                    msg.clone(),
                                    Modifier::empty().test_tag("passkeys-status"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            if st.loading && !st.loaded {
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(18.0, 18.0),
                                            palette.accent,
                                            2.0,
                                        );
                                        Text(
                                            "Loading passkeys…",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                            } else if st.passkeys.is_empty() {
                                Text(
                                    "No passkeys registered on this account yet.",
                                    Modifier::empty().test_tag("passkeys-empty"),
                                    text_style(12.5, FontWeight::NORMAL, palette.text_muted),
                                );
                            } else {
                                let entries = st.passkeys.clone();
                                for entry in entries {
                                    PasskeyRow(
                                        entry,
                                        st.deleting_id.clone(),
                                        confirm_delete_id,
                                        palette,
                                        vm,
                                    );
                                }
                            }

                            if let Some(challenge) = st.pending_registration.clone() {
                                PasskeyRegistrationPanel(
                                    challenge,
                                    st.busy,
                                    PasskeyRegistrationFields {
                                        cred_id: cred_id_field,
                                        client_data: client_data_field,
                                        attestation: attestation_field,
                                        local_error,
                                    },
                                    palette,
                                    vm,
                                );
                            } else {
                                PillButtonEnabled(
                                    if st.busy {
                                        "Requesting challenge…".into()
                                    } else {
                                        "Add Passkey".into()
                                    },
                                    palette.accent,
                                    palette.text_on_accent,
                                    !st.busy,
                                    Modifier::empty().fill_max_width().test_tag("passkeys-add"),
                                    move || {
                                        local_error.set(None);
                                        vm.get().on_init_registration();
                                    },
                                );
                            }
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
fn PasskeyRow(
    entry: PasskeyEntry,
    deleting_id: Option<String>,
    confirm_delete_id: cranpose::prelude::MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<PasskeysViewModel>,
) {
    let entry_id = entry.id.clone();
    let is_deleting = deleting_id.as_deref() == Some(entry_id.as_str());
    let is_confirming = confirm_delete_id.get().as_deref() == Some(entry_id.as_str());
    let meta = match entry.last_used_at {
        Some(used) => format!("Added {} · Last used {}", entry.created_at, used),
        None => format!("Added {} · Never used", entry.created_at),
    };
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let title = if entry.name.trim().is_empty() {
                "Unnamed Passkey".to_owned()
            } else {
                entry.name.clone()
            };
            let title_row = title;
            let meta_row = meta.clone();
            let id_for_btn = entry_id.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let title_col = title_row.clone();
                    let meta_col = meta_row.clone();
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            Text(
                                title_col.clone(),
                                Modifier::empty(),
                                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                            Text(
                                meta_col.clone(),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                            );
                        },
                    );
                    if !is_confirming {
                        let id_arm = id_for_btn.clone();
                        PillButtonEnabled(
                            if is_deleting {
                                "Deleting…".into()
                            } else {
                                "Delete".into()
                            },
                            palette.danger_soft,
                            palette.danger_red,
                            !is_deleting,
                            Modifier::empty().test_tag(format!("passkey-delete-{id_arm}")),
                            move || confirm_delete_id.set(Some(id_arm.clone())),
                        );
                    }
                },
            );
            if is_confirming {
                let id_confirm = entry_id.clone();
                ConfirmActionRow(
                    "Remove this passkey from your account?",
                    "Confirm Delete",
                    palette,
                    move || {
                        confirm_delete_id.set(None);
                        vm.get().on_delete(id_confirm.clone());
                    },
                    move || confirm_delete_id.set(None),
                );
            }
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct PasskeyRegistrationFields {
    cred_id: TextFieldState,
    client_data: TextFieldState,
    attestation: TextFieldState,
    local_error: cranpose::prelude::MutableState<Option<String>>,
}

#[composable]
fn PasskeyRegistrationPanel(
    challenge: PasskeyChallengeView,
    busy: bool,
    fields: PasskeyRegistrationFields,
    palette: CrangramPalette,
    vm: Handle<PasskeysViewModel>,
) {
    let availability = rememberPasskeyAvailability();
    let platform_trigger = rememberMutableStateOf(|| 0u64);
    let platform_running = rememberMutableStateOf(|| false);
    let options_for_effect = challenge.options_json.clone();
    let seq = platform_trigger.get();
    LaunchedEffect(seq, move |_| async move {
        if seq == 0 {
            return;
        }
        platform_running.set(true);
        let outcome = register_passkey(&options_for_effect).await;
        platform_running.set(false);
        match outcome {
            Ok(resp) => {
                let raw_id = if resp.raw_id.is_empty() {
                    resp.id.clone()
                } else {
                    base64url_encode(&resp.raw_id)
                };
                fields.local_error.set(None);
                vm.get().on_register(PasskeyRegistrationCredential {
                    id: resp.id,
                    raw_id,
                    client_data_json: resp.client_data_json,
                    attestation_data: resp.attestation_object,
                });
            }
            Err(PasskeyError::Cancelled) => {
                fields
                    .local_error
                    .set(Some("Platform passkey prompt cancelled.".to_owned()));
            }
            Err(PasskeyError::Unsupported) => {
                fields.local_error.set(Some(
                    "Platform passkeys are unavailable on this device; enter credentials manually below."
                        .to_owned(),
                ));
            }
            Err(err) => {
                fields.local_error.set(Some(err.to_string()));
            }
        }
    });

    let rp_label = challenge.rp_id.as_deref().map_or_else(
        || "Relying party: telegram.org".to_owned(),
        |rp| format!("Relying party: {rp}"),
    );
    let challenge_status = if challenge.challenge_present {
        "WebAuthn challenge ready"
    } else {
        "Challenge JSON received"
    };
    let can_prompt_platform = availability == PasskeyAvailability::Available;
    let prompt_busy = busy || platform_running.get();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0)
            .test_tag("passkey-registration-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                format!("{rp_label} · {challenge_status}"),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            if can_prompt_platform {
                PillButtonEnabled(
                    if platform_running.get() {
                        "Waiting for Platform Passkey…".into()
                    } else {
                        "Use Platform Passkey".into()
                    },
                    palette.accent,
                    palette.text_on_accent,
                    !prompt_busy,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("passkey-reg-platform-btn"),
                    move || {
                        fields.local_error.set(None);
                        platform_trigger.set(platform_trigger.get_non_reactive().wrapping_add(1));
                    },
                );
            }
            StyledTextField(
                fields.cred_id,
                InputFieldSpec::single_line("Credential ID"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("passkey-reg-id"),
                palette,
            );
            StyledTextField(
                fields.client_data,
                InputFieldSpec::single_line("clientDataJSON"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("passkey-reg-client-data"),
                palette,
            );
            StyledTextField(
                fields.attestation,
                InputFieldSpec::single_line("Attestation payload"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("passkey-reg-attestation"),
                palette,
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButtonEnabled(
                        "Complete Registration".into(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty().weight(1.0).test_tag("passkey-reg-submit"),
                        move || {
                            let id = fields.cred_id.text().trim().to_owned();
                            let client_data_json = fields.client_data.text().trim().to_owned();
                            let att = fields.attestation.text().trim().to_owned();
                            if id.is_empty() || client_data_json.is_empty() || att.is_empty() {
                                fields.local_error.set(Some(
                                    "Complete all authenticator credential fields first."
                                        .to_owned(),
                                ));
                                return;
                            }
                            fields.local_error.set(None);
                            vm.get().on_register(PasskeyRegistrationCredential {
                                raw_id: id.clone(),
                                id,
                                client_data_json,
                                attestation_data: att.into_bytes(),
                            });
                        },
                    );
                    PillButton(
                        "Cancel".into(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty().test_tag("passkey-reg-cancel"),
                        move || {
                            fields.local_error.set(None);
                            vm.get().on_cancel_registration();
                        },
                    );
                },
            );
        },
    );
}
