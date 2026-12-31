// The panel that finishes a sign-in with a passkey: the prompt of the platform, or the fields of an
// assertion from elsewhere.

use crangram_client::PasskeyChallengeView;
use cranpose::{
    prelude::{
        Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier, MutableState, Row, RowSpec,
        Text, TextFieldState, composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;
use cranpose_services::{
    PasskeyAvailability, PasskeyError, authenticate_passkey, base64url_encode,
    rememberPasskeyAvailability,
};

use crate::{
    presentation::AuthViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField},
};

#[composable]
pub(crate) fn PasskeyPanel(
    challenge: PasskeyChallengeView,
    busy: bool,
    error_msg: MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let passkey_cred_id = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_user_handle = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_client_data = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_auth_data = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_signature = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_avail = rememberPasskeyAvailability();
    let platform_trigger = rememberMutableStateOf(|| 0u64);
    let platform_running = rememberMutableStateOf(|| false);
    let options_for_effect = challenge.options_json.clone();
    let seq = platform_trigger.get();
    LaunchedEffect(seq, move |_| async move {
        if seq == 0 {
            return;
        }
        platform_running.set(true);
        let outcome = authenticate_passkey(&options_for_effect).await;
        platform_running.set(false);
        match outcome {
            Ok(resp) => {
                let raw_id = if resp.raw_id.is_empty() {
                    resp.id.clone()
                } else {
                    base64url_encode(&resp.raw_id)
                };
                let user_handle = String::from_utf8(resp.user_handle.clone())
                    .unwrap_or_else(|_| base64url_encode(&resp.user_handle));
                error_msg.set(None);
                vm.get().on_finish_passkey_login(
                    crangram_client::PasskeyLoginAssertion {
                        id: resp.id,
                        raw_id,
                        client_data_json: resp.client_data_json,
                        authenticator_data: resp.authenticator_data,
                        signature: resp.signature,
                        user_handle,
                        migration_origin: None,
                    },
                );
            }
            Err(PasskeyError::Cancelled) => {
                error_msg.set(Some("Platform passkey sign-in cancelled.".to_owned()));
            }
            Err(PasskeyError::Unsupported) => {
                error_msg.set(Some(
                    "Platform passkeys are unavailable on this device; enter assertion fields below."
                        .to_owned(),
                ));
            }
            Err(err) => {
                error_msg.set(Some(err.to_string()));
            }
        }
    });
    let rp_label = challenge.rp_id.as_deref().map_or_else(
        || "Passkey sign-in · telegram.org".to_owned(),
        |rp| format!("Passkey sign-in · {rp}"),
    );
    let can_prompt_platform = passkey_avail == PasskeyAvailability::Available;
    let prompt_busy = busy || platform_running.get();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0)
            .test_tag("auth-passkey-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                rp_label.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            if can_prompt_platform {
                PillButtonEnabled(
                    if platform_running.get() {
                        "Waiting for Platform Passkey…".to_string()
                    } else {
                        "Use Platform Passkey".to_string()
                    },
                    palette.accent,
                    palette.text_on_accent,
                    !prompt_busy,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("auth-passkey-platform-btn"),
                    move || {
                        error_msg.set(None);
                        platform_trigger
                            .set(platform_trigger.get_non_reactive().wrapping_add(1));
                    },
                );
            }
            StyledTextField(
                passkey_cred_id,
                InputFieldSpec::single_line("Credential ID"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("auth-passkey-id"),
                palette,
            );
            StyledTextField(
                passkey_user_handle,
                InputFieldSpec::single_line("User handle"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("auth-passkey-user-handle"),
                palette,
            );
            StyledTextField(
                passkey_client_data,
                InputFieldSpec::single_line("clientDataJSON"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("auth-passkey-client-data"),
                palette,
            );
            StyledTextField(
                passkey_auth_data,
                InputFieldSpec::single_line("Authenticator data"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("auth-passkey-auth-data"),
                palette,
            );
            StyledTextField(
                passkey_signature,
                InputFieldSpec::single_line("Assertion signature"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("auth-passkey-signature"),
                palette,
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButtonEnabled(
                        "Complete Passkey Sign-In".to_string(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("auth-passkey-submit"),
                        move || {
                            let id = passkey_cred_id.text().trim().to_owned();
                            let user_handle =
                                passkey_user_handle.text().trim().to_owned();
                            let client_data_json =
                                passkey_client_data.text().trim().to_owned();
                            let auth_data = passkey_auth_data.text().trim().to_owned();
                            let sig = passkey_signature.text().trim().to_owned();
                            if id.is_empty()
                                || user_handle.is_empty()
                                || client_data_json.is_empty()
                                || auth_data.is_empty()
                                || sig.is_empty()
                            {
                                error_msg.set(Some(
                                    "Complete all passkey assertion fields first."
                                        .to_owned(),
                                ));
                                return;
                            }
                            error_msg.set(None);
                            vm.get().on_finish_passkey_login(
                                crangram_client::PasskeyLoginAssertion {
                                    raw_id: id.clone(),
                                    id,
                                    client_data_json,
                                    authenticator_data: auth_data.into_bytes(),
                                    signature: sig.into_bytes(),
                                    user_handle,
                                    migration_origin: None,
                                },
                            );
                        },
                    );
                    PillButton(
                        "Cancel".to_string(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty().test_tag("auth-passkey-cancel"),
                        move || {
                            error_msg.set(None);
                            vm.get().on_cancel_passkey_login();
                        },
                    );
                },
            );
        },
    );
}
