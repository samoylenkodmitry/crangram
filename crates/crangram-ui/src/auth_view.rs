// Onboarding and authentication views for API credentials, phone, code, 2FA, and QR login.

use std::{rc::Rc, time::Duration};

use crangram_client::{
    model::{AuthStage, ClientCommand, ConnectionStatus},
    qr::QrMatrix,
};
use crangram_mtproto::Environment;
use cranpose::{
    LaunchedEffect, delay,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, HorizontalAlignment,
        ImeAction, KeyboardOptions, KeyboardType, LinearArrangement, Modifier, Point, Rect,
        RoundedCornerShape, Row, RowSpec, ScrollState, Size, Text, TextFieldState,
        TextObfuscationMode, VerticalAlignment, composable, local_uri_handler, mutableStateOf,
        remember, unix_time_secs, window_insets,
    },
    text::FontWeight,
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    theme::{CrangramPalette, link_style, text_style},
    widgets::{
        Callback, ConnectionDot, Dispatch, FocusRef, InputFieldSpec, PillButton, PillButtonEnabled,
        SecureFieldSpec, StyledSecureField, StyledTextField, connection_label,
    },
};

#[derive(Clone, PartialEq)]
pub(crate) struct AuthViewState {
    pub(crate) auth: AuthStage,
    pub(crate) connection: ConnectionStatus,
    pub(crate) saved_api_id: Option<i32>,
    pub(crate) auth_busy: bool,
    pub(crate) auth_error: Option<String>,
    pub(crate) status_banner: Option<String>,
}

#[composable]
pub(crate) fn AuthView(state: AuthViewState, palette: CrangramPalette, dispatch: Dispatch) {
    let conn_label = connection_label(&state.connection);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let insets = window_insets();
    let bottom_inset = insets.safe_area.bottom.max(insets.ime.bottom);

    Box(
        Modifier::empty()
            .fill_max_size()
            .background(palette.window_bg)
            .padding_each(
                insets.safe_area.left + 16.0,
                insets.safe_area.top + 16.0,
                insets.safe_area.right + 16.0,
                bottom_inset + 16.0,
            ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let s = state.clone();
            let d = dispatch.clone();
            Column(
                Modifier::empty()
                    .width_in(280.0, 420.0)
                    .fill_max_width()
                    .vertical_scroll(scroll, false)
                    .background(palette.sidebar_bg)
                    .rounded_corners(18.0)
                    .border(
                        1.0,
                        Brush::solid(palette.divider),
                        RoundedCornerShape::uniform(18.0),
                    )
                    .padding(24.0),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(14.0))
                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                move || {
                    AuthHeader(s.connection.clone(), conn_label, palette);
                    if let Some(banner) = &s.status_banner {
                        StatusStrip(banner.clone(), palette, d.clone());
                    }
                    if let Some(err) = &s.auth_error {
                        ErrorStrip(err.clone(), palette);
                    }
                    match s.auth.clone() {
                        AuthStage::NeedsApiCredentials { env } => {
                            ApiCredentialsForm(
                                env,
                                s.saved_api_id,
                                s.auth_busy,
                                palette,
                                d.clone(),
                            );
                        }
                        AuthStage::EnterPhone { env } => {
                            PhoneForm(env, s.auth_busy, palette, d.clone());
                        }
                        AuthStage::EnterCode { phone, .. } => {
                            CodeForm(phone, s.auth_busy, palette, d.clone());
                        }
                        AuthStage::EnterPassword { hint } => {
                            PasswordForm(hint, s.auth_busy, palette, d.clone());
                        }
                        AuthStage::QrLogin {
                            token_url,
                            expires_at,
                        } => {
                            QrLoginForm(token_url, expires_at, s.auth_busy, palette, d.clone());
                        }
                        AuthStage::Authorized => {}
                    }
                },
            );
        },
    );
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
            Box(
                Modifier::empty()
                    .size_points(60.0, 60.0)
                    .background(palette.accent)
                    .rounded_corners(30.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    VectorIcon(IconKind::Send, palette.text_on_accent, 28.0);
                },
            );
            Text(
                "CranGram",
                Modifier::empty(),
                text_style(22.0, FontWeight::BOLD, palette.text_primary),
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
fn StatusStrip(message: String, palette: CrangramPalette, dispatch: Dispatch) {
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
            let d = dispatch.clone();
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::compact(
                    Color::from_rgba_u8(0, 0, 0, 0),
                    palette.text_secondary,
                    28.0,
                ),
                move || d.send(ClientCommand::DismissBanner),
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
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let api_id_state = remember(|| {
        let initial = saved_api_id.map_or_else(String::new, |id| id.to_string());
        TextFieldState::new(initial)
    })
    .with(|s| *s);
    let api_hash_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let reveal_hash = remember(|| mutableStateOf(false)).with(|s| *s);
    let env_state = remember(|| mutableStateOf(initial_env)).with(|s| *s);
    let error_msg = remember(|| mutableStateOf(None::<String>)).with(|s| *s);
    let hash_focus = remember(FocusRef::new).with(Clone::clone);
    let uri_handler = local_uri_handler().current();

    let d_submit = dispatch;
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
        d_submit.send(ClientCommand::SetApiCredentials {
            api_id,
            api_hash: hash,
            env: env_state.get(),
        });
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
            let submit_hash = submit.clone();
            let hf = hash_focus.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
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
                        .with_focus(hf.clone())
                        .with_submit(submit_hash.clone()),
                        Modifier::empty().weight(1.0),
                        palette,
                    );
                    VectorIconButton(
                        if reveal_hash.get() {
                            IconKind::EyeOff
                        } else {
                            IconKind::Eye
                        },
                        IconButtonSpec::round(palette.surface, palette.text_secondary, 40.0),
                        move || reveal_hash.set(!reveal_hash.get()),
                    );
                },
            );
            EnvToggleRow(env_state.get(), palette, move |next| env_state.set(next));
            if env_state.get() == Environment::Test {
                Text(
                    "Test DCs use separate accounts and phone codes.",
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
                "Test DC".to_string(),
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
fn PhoneForm(env: Environment, busy: bool, palette: CrangramPalette, dispatch: Dispatch) {
    let phone_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let error_msg = remember(|| mutableStateOf(None::<String>)).with(|s| *s);
    let env_badge = match env {
        Environment::Production => "Production DCs",
        Environment::Test => "Test DCs",
    };

    let d_submit = dispatch.clone();
    let submit = Callback::new(move || {
        if busy {
            return;
        }
        let raw = phone_state.text();
        let phone = raw.trim().to_string();
        let digits = phone.chars().filter(char::is_ascii_digit).count();
        if digits < 7 {
            error_msg.set(Some(
                "Enter a valid phone number in E.164 format (e.g. +15551234567).".to_string(),
            ));
            return;
        }
        error_msg.set(None);
        d_submit.send(ClientCommand::SubmitPhone { phone });
    });

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                format!("Sign in with your phone number ({env_badge})."),
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            StyledTextField(
                phone_state,
                InputFieldSpec::single_line("+15551234567")
                    .with_keyboard(KeyboardOptions {
                        keyboard_type: KeyboardType::Phone,
                        ime_action: ImeAction::Send,
                        auto_correct: false,
                        ..KeyboardOptions::default()
                    })
                    .with_submit(submit.clone()),
                Modifier::empty().fill_max_width(),
                palette,
            );
            Text(
                if env == Environment::Test {
                    "Include country code (E.164). Test DCs use separate accounts."
                } else {
                    "Include your country code in E.164 format (e.g. +15551234567)."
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
            let submit_btn = submit.clone();
            PillButtonEnabled(
                if busy {
                    "Sending…".to_string()
                } else {
                    "Send Code".to_string()
                },
                palette.accent,
                palette.text_on_accent,
                !busy,
                Modifier::empty().fill_max_width(),
                move || submit_btn.call(),
            );
            let d2 = dispatch.clone();
            PillButtonEnabled(
                if busy {
                    "Fetching QR…".to_string()
                } else {
                    "Sign in with QR".to_string()
                },
                palette.surface_elevated,
                palette.accent_text,
                !busy,
                Modifier::empty().fill_max_width(),
                move || d2.send(ClientCommand::StartQrLogin),
            );
            let d3 = dispatch.clone();
            PillButton(
                "Change API Credentials".to_string(),
                Color::from_rgba_u8(0, 0, 0, 0),
                palette.text_muted,
                Modifier::empty().fill_max_width(),
                move || d3.send(ClientCommand::LogOut),
            );
        },
    );
}

#[composable]
fn CodeForm(phone: String, busy: bool, palette: CrangramPalette, dispatch: Dispatch) {
    let code_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let error_msg = remember(|| mutableStateOf(None::<String>)).with(|s| *s);

    let d_submit = dispatch.clone();
    let submit = Callback::new(move || {
        if busy {
            return;
        }
        let code = code_state.text().trim().to_string();
        if code.is_empty() || !code.chars().all(|ch| ch.is_ascii_digit() || ch == '-') {
            error_msg.set(Some("Enter the numeric verification code.".to_string()));
            return;
        }
        error_msg.set(None);
        d_submit.send(ClientCommand::SubmitCode { code });
    });

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                format!("Enter the code sent to {phone}."),
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            StyledTextField(
                code_state,
                InputFieldSpec::single_line("Verification code")
                    .with_keyboard(KeyboardOptions {
                        keyboard_type: KeyboardType::Number,
                        ime_action: ImeAction::Done,
                        auto_correct: false,
                        ..KeyboardOptions::default()
                    })
                    .with_submit(submit.clone()),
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
                    "Verifying…".to_string()
                } else {
                    "Verify".to_string()
                },
                palette.accent,
                palette.text_on_accent,
                !busy,
                Modifier::empty().fill_max_width(),
                move || submit_btn.call(),
            );
            let d2 = dispatch.clone();
            PillButtonEnabled(
                "Back to phone".to_string(),
                palette.surface,
                palette.text_secondary,
                !busy,
                Modifier::empty().fill_max_width(),
                move || d2.send(ClientCommand::CancelQrLogin),
            );
        },
    );
}

#[composable]
fn PasswordForm(hint: String, busy: bool, palette: CrangramPalette, dispatch: Dispatch) {
    let pw_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let revealed = remember(|| mutableStateOf(false)).with(|s| *s);
    let error_msg = remember(|| mutableStateOf(None::<String>)).with(|s| *s);

    let d_submit = dispatch.clone();
    let submit = Callback::new(move || {
        if busy {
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
        d_submit.send(ClientCommand::SubmitPassword { password });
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
            let submit_pw = submit.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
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
                        .with_submit(submit_pw.clone()),
                        Modifier::empty().weight(1.0),
                        palette,
                    );
                    VectorIconButton(
                        if revealed.get() {
                            IconKind::EyeOff
                        } else {
                            IconKind::Eye
                        },
                        IconButtonSpec::round(palette.surface, palette.text_secondary, 40.0),
                        move || revealed.set(!revealed.get()),
                    );
                },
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
                !busy,
                Modifier::empty().fill_max_width(),
                move || submit_btn.call(),
            );
            let d2 = dispatch.clone();
            PillButtonEnabled(
                "Log Out".to_string(),
                palette.surface,
                palette.danger_red,
                !busy,
                Modifier::empty().fill_max_width(),
                move || d2.send(ClientCommand::LogOut),
            );
        },
    );
}

#[composable]
fn QrLoginForm(
    token_url: String,
    expires_at: i32,
    busy: bool,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let matrix = QrMatrix::encode(token_url.as_bytes());
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            Text(
                "Scan with Telegram → Settings → Devices → Link Desktop Device.",
                Modifier::empty(),
                text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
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
                                "Token unavailable",
                                Modifier::empty(),
                                text_style(13.0, FontWeight::MEDIUM, palette.text_muted),
                            );
                        },
                    );
                }
            }
            QrCountdownText(expires_at, palette);
            let d1 = dispatch.clone();
            let d2 = dispatch.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let da = d1.clone();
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
                        move || da.send(ClientCommand::StartQrLogin),
                    );
                    let db = d2.clone();
                    PillButton(
                        "Use phone".to_string(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().weight(1.0),
                        move || db.send(ClientCommand::CancelQrLogin),
                    );
                },
            );
        },
    );
}

// Isolated so the 1-second timer only recomposes this label and never redraws the QR canvas.
#[composable]
fn QrCountdownText(expires_at: i32, palette: CrangramPalette) {
    let now_secs = remember(|| mutableStateOf(unix_time_secs() as i64)).with(|s| *s);
    LaunchedEffect(expires_at, async move |_| {
        loop {
            let now = unix_time_secs() as i64;
            now_secs.set(now);
            if now >= i64::from(expires_at) {
                break;
            }
            delay(Duration::from_secs(1)).await;
        }
    });
    let remaining = (i64::from(expires_at) - now_secs.get()).max(0);
    Text(
        if remaining > 0 {
            format!("Expires in {remaining}s")
        } else {
            "QR token expired".to_string()
        },
        Modifier::empty(),
        text_style(
            12.5,
            FontWeight::MEDIUM,
            if remaining > 5 {
                palette.text_secondary
            } else {
                palette.warning_amber
            },
        ),
    );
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
