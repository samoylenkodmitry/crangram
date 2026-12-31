// Onboarding and authentication views for API credentials, phone, code, 2FA, and QR login.

use std::{rc::Rc, time::Duration};

use crangram_client::{
    model::{AuthStage, ConnectionStatus},
    qr::QrMatrix,
};
use crangram_mtproto::Environment;
use cranpose::{
    prelude::{
        Alignment, BackHandler, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec,
        HorizontalAlignment, ImeAction, Key, KeyEventType, KeyboardOptions, KeyboardType,
        LaunchedEffect, LinearArrangement, Modifier, Point, Rect, RoundedCornerShape, Row, RowSpec,
        ScrollState, Size, Text, TextFieldState, TextObfuscationMode, UnhandledKeyEvents,
        VerticalAlignment, composable, key, local_uri_handler, remember, rememberMutableStateOf,
        window_insets,
    },
    text::FontWeight,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, viewModel};
use cranpose_services::{
    PasskeyAvailability, PasskeyError, authenticate_passkey, base64url_encode,
    rememberPasskeyAvailability,
};

use crate::{
    data::AppServices,
    icons::{BrandMark, IconButtonSpec, IconKind, PaperPlane, VectorIcon, VectorIconButton},
    live_glass::is_clear,
    presentation::AuthViewModel,
    theme::{CrangramPalette, centered_text_style, link_style, text_style},
    widgets::{
        Callback, ConnectionDot, FocusRef, InputFieldSpec, PillButton, PillButtonEnabled,
        SecureFieldSpec, StyledSecureField, StyledTextField, connection_label,
    },
};

#[composable]
pub(crate) fn AuthView(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        AuthViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let accounts = vm.get().accounts().collectAsStateWithLifecycle().get();
    let return_account_name = accounts.return_account().map(|a| a.display_name.clone());
    let conn_label = connection_label(&state.connection);
    let can_go_back = state.can_go_back() || accounts.is_adding_account();
    BackHandler(can_go_back, move || vm.get().on_back());
    UnhandledKeyEvents(move |event| {
        if can_go_back && event.type_() == KeyEventType::KeyDown && event.key() == Key::Escape {
            vm.get().on_back();
            return true;
        }
        false
    });
    let phone_input = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = key(
        (std::mem::discriminant(&state.auth), state.editing_api),
        || remember(|| ScrollState::new(0.0)).with(|s| *s),
    );
    let insets = window_insets();
    let bottom_inset = insets.safe_area.bottom.max(insets.ime.bottom);

    Box(
        Modifier::empty().fill_max_size().padding_each(
            insets.safe_area.left + 16.0,
            insets.safe_area.top + 16.0,
            insets.safe_area.right + 16.0,
            bottom_inset + 16.0,
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let s = state.clone();
            let return_name = return_account_name.clone();
            Column(
                sign_in_sheet(
                    Modifier::empty().width_in(280.0, 420.0).fill_max_width(),
                    palette,
                )
                .vertical_scroll(scroll, false)
                .padding(24.0),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(14.0))
                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                move || {
                    if !matches!(s.auth, AuthStage::Register { .. }) && insets.ime.bottom == 0.0 {
                        AuthHeader(s.connection.clone(), conn_label, palette);
                    }
                    if let Some(prev_name) = return_name.clone() {
                        PillButton(
                            format!("Cancel — Back to {prev_name}"),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("auth-cancel-add-account"),
                            move || vm.get().on_cancel_add_account(),
                        );
                    }
                    if let Some(banner) = &s.status_banner {
                        StatusStrip(banner.clone(), palette, vm);
                    }
                    if !s.editing_api
                        && let Some(err) = &s.auth_error
                    {
                        ErrorStrip(err.clone(), palette);
                    }
                    match s.auth.clone() {
                        AuthStage::NeedsApiCredentials { env } => {
                            ApiCredentialsForm(
                                env,
                                s.saved_api_id,
                                s.auth_busy,
                                false,
                                palette,
                                vm,
                            );
                        }
                        AuthStage::EnterPhone { env } => {
                            if s.editing_api {
                                ApiCredentialsForm(
                                    env,
                                    s.saved_api_id,
                                    s.auth_busy,
                                    true,
                                    palette,
                                    vm,
                                );
                            } else {
                                PhoneForm(env, phone_input, s.auth_busy, s.waiting(), palette, vm);
                            }
                        }
                        AuthStage::EnterCode { revision, .. } => {
                            key(revision, || {
                                crate::verification_form::CodeForm(s.clone(), palette, vm);
                            });
                        }
                        AuthStage::Register { terms } => {
                            key(terms.as_ref().map(|t| (&t.id, t.min_age, &t.text)), || {
                                crate::registration_form::RegistrationForm(
                                    terms.clone(),
                                    s.auth_busy,
                                    s.connection == ConnectionStatus::Connected,
                                    palette,
                                    vm,
                                );
                            });
                        }
                        AuthStage::EnterPassword { hint, has_recovery } => {
                            PasswordForm(
                                hint,
                                has_recovery,
                                s.auth_busy,
                                s.connection == ConnectionStatus::Connected,
                                palette,
                                vm,
                            );
                        }
                        AuthStage::RecoverPassword { email_pattern, .. } => {
                            RecoverPasswordForm(
                                email_pattern,
                                s.auth_busy,
                                s.connection == ConnectionStatus::Connected,
                                palette,
                                vm,
                            );
                        }
                        AuthStage::QrLogin {
                            token_url,
                            expires_at,
                        } => {
                            QrLoginForm(
                                token_url,
                                expires_at,
                                s.auth_busy,
                                s.connection == ConnectionStatus::Connected,
                                palette,
                                vm,
                            );
                        }
                        AuthStage::Authorized => {}
                    }
                },
            );
        },
    );
}

// The ground of the form. Clear glass leaves it out, so the form stands on the wallpaper itself.
fn sign_in_sheet(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    if is_clear() {
        modifier
    } else {
        crate::glass::panel(modifier, 30.0, palette.sidebar_bg)
    }
}

#[composable]
fn AuthHeader(connection: ConnectionStatus, conn_label: &'static str, palette: CrangramPalette) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            let conn = connection.clone();
            let name_size = if is_clear() {
                PaperPlane(112.0);
                36.0
            } else {
                BrandMark(68.0);
                22.0
            };
            Text(
                "CranGram",
                Modifier::empty(),
                text_style(name_size, FontWeight::BOLD, palette.text_primary),
            );
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    ConnectionDot(conn.clone(), palette);
                    Text(
                        conn_label,
                        Modifier::empty(),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                },
            );
        },
    );
}

#[composable]
fn StatusStrip(message: String, palette: CrangramPalette, vm: Handle<AuthViewModel>) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.accent_soft)
            .rounded_corners(10.0)
            .padding_symmetric(12.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                message.clone(),
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::NORMAL, palette.text_primary),
            );
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::compact(
                    Color::from_rgba_u8(0, 0, 0, 0),
                    palette.text_secondary,
                    28.0,
                ),
                move || vm.get().on_dismiss_banner(),
            );
        },
    );
}

#[composable]
fn ErrorStrip(message: String, palette: CrangramPalette) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.danger_soft)
            .rounded_corners(10.0)
            .border(
                1.0,
                Brush::solid(palette.danger_red),
                RoundedCornerShape::uniform(10.0),
            )
            .padding_symmetric(12.0, 9.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(IconKind::Alert, palette.danger_red, 16.0);
            Text(
                message.clone(),
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
            );
        },
    );
}

#[composable]
fn ApiCredentialsForm(
    initial_env: Environment,
    saved_api_id: Option<i32>,
    busy: bool,
    can_cancel: bool,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let api_id_state = remember(|| {
        let initial = saved_api_id.map_or_else(String::new, |id| id.to_string());
        TextFieldState::new(initial)
    })
    .with(|s| *s);
    let api_hash_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let reveal_hash = rememberMutableStateOf(|| false);
    let env_state = rememberMutableStateOf(|| initial_env);
    let error_msg = rememberMutableStateOf(|| None::<String>);
    let hash_focus = remember(FocusRef::new).with(Clone::clone);
    let uri_handler = local_uri_handler().current();

    let submit = Callback::new(move || {
        if busy {
            return;
        }
        let raw_id = api_id_state.text();
        let raw_hash = api_hash_state.text();
        let hash = raw_hash.trim().to_string();
        let Ok(api_id) = raw_id.trim().parse::<i32>() else {
            error_msg.set(Some("Enter a valid numeric API ID.".to_string()));
            return;
        };
        if api_id <= 0 {
            error_msg.set(Some("API ID must be a positive number.".to_string()));
            return;
        }
        if hash.len() < 16 {
            error_msg.set(Some(
                "Enter your full API Hash from my.telegram.org.".to_string(),
            ));
            return;
        }
        error_msg.set(None);
        vm.get().on_save_credentials(api_id, hash, env_state.get());
    });

    let hash_focus_next = hash_focus.clone();
    let focus_hash_cb = Callback::new(move || {
        hash_focus_next.request_focus();
    });

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                "Enter your Telegram developer API credentials to connect.",
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            StyledTextField(
                api_id_state,
                InputFieldSpec::single_line("API ID (e.g. 1234567)")
                    .with_keyboard(KeyboardOptions {
                        keyboard_type: KeyboardType::Number,
                        ime_action: ImeAction::Next,
                        auto_correct: false,
                        ..KeyboardOptions::default()
                    })
                    .with_submit(focus_hash_cb.clone()),
                Modifier::empty().fill_max_width(),
                palette,
            );
            StyledSecureField(
                api_hash_state,
                SecureFieldSpec::new(
                    "API Hash",
                    if reveal_hash.get() {
                        TextObfuscationMode::Visible
                    } else {
                        TextObfuscationMode::Hidden
                    },
                )
                .with_focus(hash_focus.clone())
                .with_submit(submit.clone())
                .with_reveal_toggle(reveal_hash),
                Modifier::empty().fill_max_width(),
                palette,
            );
            EnvToggleRow(env_state.get(), palette, move |next| env_state.set(next));
            if env_state.get() == Environment::Test {
                Text(
                    "Telegram test servers use separate accounts and sign-in codes.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.warning_amber),
                );
            }
            if let Some(err) = error_msg.get() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let submit_btn = submit.clone();
            PillButtonEnabled(
                if busy {
                    "Connecting…".to_string()
                } else {
                    "Save & Connect".to_string()
                },
                palette.accent,
                palette.text_on_accent,
                !busy,
                Modifier::empty().fill_max_width(),
                move || submit_btn.call(),
            );
            if can_cancel {
                PillButton(
                    "Cancel".to_string(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().fill_max_width(),
                    move || vm.get().on_back(),
                );
            }
            let uri = Rc::clone(&uri_handler);
            Text(
                "Get credentials at my.telegram.org",
                Modifier::empty()
                    .clickable(move |_: Point| {
                        if let Err(err) = uri.open_uri("https://my.telegram.org") {
                            log::warn!("failed to open my.telegram.org: {err}");
                        }
                    })
                    .padding_vertical(4.0),
                link_style(12.5, palette.accent_text),
            );
        },
    );
}

#[composable]
fn EnvToggleRow(
    selected: Environment,
    palette: CrangramPalette,
    on_select: impl Fn(Environment) + 'static,
) {
    let pick = Rc::new(on_select);
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let p1 = Rc::clone(&pick);
            let prod = selected == Environment::Production;
            PillButton(
                "Production".to_string(),
                if prod {
                    palette.accent
                } else {
                    palette.surface
                },
                if prod {
                    palette.text_on_accent
                } else {
                    palette.text_secondary
                },
                Modifier::empty().weight(1.0),
                move || p1(Environment::Production),
            );
            let p2 = Rc::clone(&pick);
            let test = selected == Environment::Test;
            PillButton(
                "Test server".to_string(),
                if test {
                    palette.warning_amber
                } else {
                    palette.surface
                },
                if test {
                    palette.text_on_accent
                } else {
                    palette.text_secondary
                },
                Modifier::empty().weight(1.0),
                move || p2(Environment::Test),
            );
        },
    );
}

#[composable]
fn PhoneForm(
    env: Environment,
    phone_state: TextFieldState,
    busy: bool,
    waiting: bool,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let error_msg = rememberMutableStateOf(|| None::<String>);
    let passkeys = vm.get().passkeys().collectAsStateWithLifecycle().get();
    let passkey_cred_id = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_user_handle = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_client_data = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_auth_data = remember(|| TextFieldState::new("")).with(|s| *s);
    let passkey_signature = remember(|| TextFieldState::new("")).with(|s| *s);
    let submit = Callback::new(move || {
        if busy {
            return;
        }
        let raw = phone_state.text();
        let phone = raw.trim().to_string();
        let digits = phone.chars().filter(char::is_ascii_digit).count();
        if digits < 7 {
            error_msg.set(Some(
                "Enter your full phone number with the country code.".to_string(),
            ));
            return;
        }
        error_msg.set(None);
        vm.get().on_submit_phone(phone);
    });

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                "Sign in with your phone number",
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            StyledTextField(
                phone_state,
                InputFieldSpec::single_line("Phone number")
                    .with_keyboard(KeyboardOptions {
                        keyboard_type: KeyboardType::Phone,
                        ime_action: ImeAction::Send,
                        auto_correct: false,
                        ..KeyboardOptions::default()
                    })
                    .with_submit(submit.clone()),
                Modifier::empty().fill_max_width().test_tag("sign-in-phone"),
                palette,
            );
            Text(
                if env == Environment::Test {
                    "Telegram test servers use separate accounts. Include the country code."
                } else {
                    "Include the country code."
                },
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_muted),
            );
            if let Some(err) = error_msg.get() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            if busy {
                Text(
                    if waiting {
                        "Waiting for a connection…"
                    } else {
                        "Signing in…"
                    },
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
            let submit_btn = submit.clone();
            PillButtonEnabled(
                "Send Code".to_string(),
                palette.accent,
                palette.text_on_accent,
                !busy,
                Modifier::empty().fill_max_width(),
                move || submit_btn.call(),
            );
            PillButtonEnabled(
                "Sign in with QR".to_string(),
                palette.surface_elevated,
                palette.accent_text,
                !busy,
                Modifier::empty().fill_max_width(),
                move || vm.get().on_start_qr(),
            );
            if let Some(challenge) = passkeys.pending_login.clone() {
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
            } else {
                PillButtonEnabled(
                    "Sign in with Passkey".to_string(),
                    palette.surface_elevated,
                    palette.accent_text,
                    !busy,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("auth-passkey-login"),
                    move || {
                        error_msg.set(None);
                        vm.get().on_init_passkey_login();
                    },
                );
            }
            if waiting {
                PillButton(
                    "Cancel".to_string(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().fill_max_width(),
                    move || vm.get().on_back(),
                );
                return;
            }
            PillButtonEnabled(
                "Change API Credentials".to_string(),
                Color::from_rgba_u8(0, 0, 0, 0),
                palette.text_muted,
                !busy,
                Modifier::empty().fill_max_width(),
                move || vm.get().on_reconfigure_api(),
            );
        },
    );
}

#[composable]
fn PasswordForm(
    hint: String,
    has_recovery: bool,
    busy: bool,
    connected: bool,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let pw_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let revealed = rememberMutableStateOf(|| false);
    let error_msg = rememberMutableStateOf(|| None::<String>);

    let submit = Callback::new(move || {
        if busy || !connected {
            return;
        }
        let password = pw_state.text();
        if password.is_empty() {
            error_msg.set(Some(
                "Enter your two-step verification password.".to_string(),
            ));
            return;
        }
        error_msg.set(None);
        vm.get().on_submit_password(password);
    });

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                "Two-step verification password required.",
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            if !hint.is_empty() {
                Text(
                    format!("Hint: {hint}"),
                    Modifier::empty(),
                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                );
            }
            StyledSecureField(
                pw_state,
                SecureFieldSpec::new(
                    "Cloud password",
                    if revealed.get() {
                        TextObfuscationMode::Visible
                    } else {
                        TextObfuscationMode::Hidden
                    },
                )
                .with_submit(submit.clone())
                .with_reveal_toggle(revealed),
                Modifier::empty().fill_max_width(),
                palette,
            );
            if let Some(err) = error_msg.get() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let submit_btn = submit.clone();
            PillButtonEnabled(
                if busy {
                    "Unlocking…".to_string()
                } else {
                    "Unlock".to_string()
                },
                palette.accent,
                palette.text_on_accent,
                !busy && connected,
                Modifier::empty().fill_max_width(),
                move || submit_btn.call(),
            );
            if has_recovery {
                PillButtonEnabled(
                    "Forgot password?".to_string(),
                    palette.surface,
                    palette.accent_text,
                    !busy && connected,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("auth-forgot-password"),
                    move || vm.get().on_request_password_recovery(),
                );
            }
            PillButtonEnabled(
                "Log Out".to_string(),
                palette.surface,
                palette.danger_red,
                !busy,
                Modifier::empty().fill_max_width(),
                move || vm.get().on_log_out(),
            );
        },
    );
}

#[composable]
fn RecoverPasswordForm(
    email_pattern: String,
    busy: bool,
    connected: bool,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let code_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let error_msg = rememberMutableStateOf(|| None::<String>);

    let submit = Callback::new(move || {
        if busy || !connected {
            return;
        }
        let code = code_state.text().trim().to_owned();
        if code.is_empty() {
            error_msg.set(Some(
                "Enter the recovery code sent to your email.".to_string(),
            ));
            return;
        }
        error_msg.set(None);
        vm.get().on_submit_recovery_code(code);
    });

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("auth-recover-password-form"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                format!("Enter the recovery code sent to {email_pattern}."),
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            StyledTextField(
                code_state,
                InputFieldSpec::single_line("Recovery code").with_submit(submit.clone()),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("auth-recovery-code-input"),
                palette,
            );
            if let Some(err) = error_msg.get() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let submit_btn = submit.clone();
            PillButtonEnabled(
                if busy {
                    "Recovering…".to_string()
                } else {
                    "Recover Account".to_string()
                },
                palette.accent,
                palette.text_on_accent,
                !busy && connected,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("auth-recovery-submit"),
                move || submit_btn.call(),
            );
            PillButtonEnabled(
                "Back to Password".to_string(),
                palette.surface,
                palette.text_primary,
                !busy,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("auth-recovery-back"),
                move || vm.get().on_cancel_password_recovery(),
            );
        },
    );
}

#[composable]
fn QrLoginForm(
    token_url: String,
    expires_at: i32,
    busy: bool,
    connected: bool,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let expired = key(expires_at, || {
        rememberMutableStateOf(|| remaining_time(qr_deadline(expires_at)).is_zero())
    });
    let matrix = if expired.get() {
        None
    } else {
        QrMatrix::encode(token_url.as_bytes())
    };
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            Text(
                "Scan with Telegram → Settings → Devices → Link Desktop Device.",
                Modifier::empty().fill_max_width(),
                centered_text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
            match matrix.clone() {
                Some(qr) => QrCodeCanvas(qr, 224.0),
                None => {
                    Box(
                        Modifier::empty()
                            .size_points(224.0, 224.0)
                            .background(palette.surface)
                            .rounded_corners(12.0),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            Text(
                                if expired.get() {
                                    "QR code expired"
                                } else {
                                    "QR code unavailable"
                                },
                                Modifier::empty(),
                                text_style(13.0, FontWeight::MEDIUM, palette.text_muted),
                            );
                        },
                    );
                }
            }
            QrCountdownText(expires_at, connected, palette, move || {
                expired.set(true);
                if connected {
                    vm.get().on_qr_expired(expires_at);
                }
            });
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButtonEnabled(
                        if busy {
                            "Fetching QR…".to_string()
                        } else {
                            "Refresh QR".to_string()
                        },
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty().weight(1.0),
                        move || vm.get().on_start_qr(),
                    );
                    PillButton(
                        "Use phone".to_string(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().weight(1.0),
                        move || vm.get().on_back(),
                    );
                },
            );
        },
    );
}

fn qr_deadline(expires_at: i32) -> u64 {
    u64::try_from(expires_at).unwrap_or_default() * 1000
}

fn remaining_time(deadline_ms: u64) -> Duration {
    Duration::from_millis(deadline_ms.saturating_sub(cranpose_services::unix_time_ms()))
}

// Schedule each change at the server deadline's second boundary. Recompute the
// remaining interval on resume so a suspended app skips elapsed seconds.
#[composable]
pub(crate) fn rememberCountdown(deadline_ms: u64, on_expire: impl Fn() + 'static) -> u64 {
    let seconds = key(deadline_ms, || {
        rememberMutableStateOf(|| {
            deadline_ms
                .saturating_sub(cranpose_services::unix_time_ms())
                .div_ceil(1000)
        })
    });
    CollectFlow(
        deadline_ms,
        coroflow::flow(async move |emitter| {
            loop {
                let left = remaining_time(deadline_ms);
                let display = left.as_secs() + u64::from(left.subsec_nanos() != 0);
                emitter.emit(display).await;
                if display == 0 {
                    break;
                }
                coroflow::delay(left.saturating_sub(Duration::from_secs(display - 1))).await;
            }
        }),
        move |remaining| {
            seconds.set(remaining);
            if remaining == 0 {
                on_expire();
            }
        },
    );
    seconds.get()
}

#[composable]
fn QrCountdownText(
    expires_at: i32,
    connected: bool,
    palette: CrangramPalette,
    on_expire: impl Fn() + 'static,
) {
    let remaining = key(connected, || {
        rememberCountdown(qr_deadline(expires_at), on_expire)
    });
    if remaining > 0 {
        Text(
            format!("Expires in {remaining}s"),
            Modifier::empty(),
            text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
}

#[composable]
fn QrCodeCanvas(matrix: QrMatrix, side_dp: f32) {
    let dark = Brush::solid(Color::from_rgb_u8(0x11, 0x18, 0x20));
    let white = Brush::solid(Color::from_rgb_u8(0xFF, 0xFF, 0xFF));
    Box(
        Modifier::empty()
            .size_points(side_dp, side_dp)
            .background(Color::from_rgb_u8(0xFF, 0xFF, 0xFF))
            .rounded_corners(12.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let qr = matrix.clone();
            let dark_brush = dark.clone();
            let white_brush = white.clone();
            Canvas(
                Modifier::empty().size_points(side_dp, side_dp),
                move |scope| {
                    let size = scope.size();
                    scope.draw_rect(white_brush.clone());
                    let quiet = 4usize;
                    let side = qr.size();
                    let total = side + quiet * 2;
                    let module = (size.width.min(size.height) / total as f32).max(1.0);
                    let ox = (size.width - module * total as f32) * 0.5;
                    let oy = (size.height - module * total as f32) * 0.5;
                    for y in 0..side {
                        let mut x = 0usize;
                        while x < side {
                            if !qr.is_dark(x, y) {
                                x += 1;
                                continue;
                            }
                            let start = x;
                            while x < side && qr.is_dark(x, y) {
                                x += 1;
                            }
                            let run_len = (x - start) as f32;
                            let rect = Rect::from_origin_size(
                                Point {
                                    x: ox + (start + quiet) as f32 * module,
                                    y: oy + (y + quiet) as f32 * module,
                                },
                                Size {
                                    width: run_len * module + 0.15,
                                    height: module + 0.15,
                                },
                            );
                            scope.draw_rect_at(rect, dark_brush.clone());
                        }
                    }
                },
            );
        },
    );
}
