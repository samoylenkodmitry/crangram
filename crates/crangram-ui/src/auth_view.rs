// Onboarding and authentication views for API credentials, phone, code, 2FA, and QR login.

use std::time::Duration;

use crangram_client::{
    model::{AuthStage, ClientCommand, ConnectionStatus},
    qr::QrMatrix,
};
use crangram_mtproto::Environment;
use cranpose::{
    LaunchedEffect, delay,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, HorizontalAlignment,
        KeyboardOptions, KeyboardType, LinearArrangement, Modifier, Point, Rect,
        RoundedCornerShape, Row, RowSpec, Size, Text, TextFieldState, VerticalAlignment,
        composable, local_uri_handler, mutableStateOf, remember, unix_time_secs,
    },
    text::FontWeight,
};

use crate::{
    theme::{CrangramPalette, link_style, text_style},
    widgets::{
        ConnectionDot, Dispatch, InputFieldSpec, PillButton, StyledSecureField, StyledTextField,
        connection_label,
    },
};

#[composable]
pub(crate) fn AuthView(
    auth: AuthStage,
    connection: ConnectionStatus,
    saved_api_id: Option<i32>,
    status_banner: Option<String>,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let conn_label = connection_label(&connection);
    Box(
        Modifier::empty()
            .fill_max_size()
            .background(palette.window_bg)
            .padding(20.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let conn = connection.clone();
            let banner_opt = status_banner.clone();
            let auth_cur = auth.clone();
            let d = dispatch.clone();
            Column(
                Modifier::empty()
                    .width_in(280.0, 420.0)
                    .fill_max_width()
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
                    AuthHeader(conn.clone(), conn_label, palette);
                    if let Some(banner) = &banner_opt {
                        StatusStrip(banner.clone(), palette, d.clone());
                    }
                    match auth_cur.clone() {
                        AuthStage::NeedsApiCredentials { env } => {
                            ApiCredentialsForm(env, saved_api_id, palette, d.clone());
                        }
                        AuthStage::EnterPhone { env } => {
                            PhoneForm(env, palette, d.clone());
                        }
                        AuthStage::EnterCode { phone, .. } => {
                            CodeForm(phone, palette, d.clone());
                        }
                        AuthStage::EnterPassword { hint } => {
                            PasswordForm(hint, palette, d.clone());
                        }
                        AuthStage::QrLogin {
                            token_url,
                            expires_at,
                        } => {
                            QrLoginForm(token_url, expires_at, palette, d.clone());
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
                    Text(
                        "CG",
                        Modifier::empty(),
                        text_style(22.0, FontWeight::BOLD, palette.text_on_accent),
                    );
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
            Text(
                "×",
                Modifier::empty()
                    .clickable(move |_: Point| d.send(ClientCommand::DismissBanner))
                    .padding_horizontal(4.0),
                text_style(16.0, FontWeight::BOLD, palette.text_secondary),
            );
        },
    );
}

#[composable]
fn ApiCredentialsForm(
    initial_env: Environment,
    saved_api_id: Option<i32>,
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
    let uri_handler = local_uri_handler().current();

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
                InputFieldSpec::single_line("API ID (e.g. 1234567)").with_keyboard(
                    KeyboardOptions {
                        keyboard_type: KeyboardType::Number,
                        auto_correct: false,
                        ..KeyboardOptions::default()
                    },
                ),
                Modifier::empty().fill_max_width(),
                palette,
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledSecureField(
                        api_hash_state,
                        "API Hash".to_string(),
                        reveal_hash.get(),
                        Modifier::empty().weight(1.0),
                        palette,
                    );
                    PillButton(
                        if reveal_hash.get() { "Hide" } else { "Show" }.to_string(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty(),
                        move || reveal_hash.set(!reveal_hash.get()),
                    );
                },
            );
            EnvToggleRow(env_state.get(), palette, move |next| env_state.set(next));
            if let Some(err) = error_msg.get() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let d = dispatch.clone();
            PillButton(
                "Save & Connect".to_string(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().fill_max_width(),
                move || {
                    let raw_id = api_id_state.text();
                    let raw_hash = api_hash_state.text();
                    let hash = raw_hash.trim().to_string();
                    let Ok(api_id) = raw_id.trim().parse::<i32>() else {
                        error_msg.set(Some("Enter a valid numeric API ID.".to_string()));
                        return;
                    };
                    if api_id <= 0 || hash.is_empty() {
                        error_msg.set(Some(
                            "API ID must be positive and API Hash required.".to_string(),
                        ));
                        return;
                    }
                    error_msg.set(None);
                    d.send(ClientCommand::SetApiCredentials {
                        api_id,
                        api_hash: hash,
                        env: env_state.get(),
                    });
                },
            );
            let uri = std::rc::Rc::clone(&uri_handler);
            Text(
                "Get credentials at my.telegram.org",
                Modifier::empty().clickable(move |_: Point| {
                    if let Err(err) = uri.open_uri("https://my.telegram.org") {
                        log::warn!("failed to open my.telegram.org: {err}");
                    }
                }),
                link_style(12.5, palette.accent),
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
    let pick = std::rc::Rc::new(on_select);
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let p1 = std::rc::Rc::clone(&pick);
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
            let p2 = std::rc::Rc::clone(&pick);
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
fn PhoneForm(env: Environment, palette: CrangramPalette, dispatch: Dispatch) {
    let phone_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let env_badge = match env {
        Environment::Production => "Production DCs",
        Environment::Test => "Test DCs",
    };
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
                InputFieldSpec::single_line("+1 555 123 4567").with_keyboard(KeyboardOptions {
                    keyboard_type: KeyboardType::Phone,
                    auto_correct: false,
                    ..KeyboardOptions::default()
                }),
                Modifier::empty().fill_max_width(),
                palette,
            );
            let d1 = dispatch.clone();
            PillButton(
                "Send Code".to_string(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().fill_max_width(),
                move || {
                    let phone = phone_state.text().trim().to_string();
                    if !phone.is_empty() {
                        d1.send(ClientCommand::SubmitPhone { phone });
                    }
                },
            );
            let d2 = dispatch.clone();
            PillButton(
                "Sign in with QR".to_string(),
                palette.surface_elevated,
                palette.accent,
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
fn CodeForm(phone: String, palette: CrangramPalette, dispatch: Dispatch) {
    let code_state = remember(|| TextFieldState::new("")).with(|s| *s);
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
                InputFieldSpec::single_line("Verification code").with_keyboard(KeyboardOptions {
                    keyboard_type: KeyboardType::Number,
                    auto_correct: false,
                    ..KeyboardOptions::default()
                }),
                Modifier::empty().fill_max_width(),
                palette,
            );
            let d1 = dispatch.clone();
            PillButton(
                "Verify".to_string(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().fill_max_width(),
                move || {
                    let code = code_state.text().trim().to_string();
                    if !code.is_empty() {
                        d1.send(ClientCommand::SubmitCode { code });
                    }
                },
            );
            let d2 = dispatch.clone();
            PillButton(
                "Back to phone".to_string(),
                palette.surface,
                palette.text_secondary,
                Modifier::empty().fill_max_width(),
                move || d2.send(ClientCommand::CancelQrLogin),
            );
        },
    );
}

#[composable]
fn PasswordForm(hint: String, palette: CrangramPalette, dispatch: Dispatch) {
    let pw_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let revealed = remember(|| mutableStateOf(false)).with(|s| *s);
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
                    text_style(12.5, FontWeight::MEDIUM, palette.accent),
                );
            }
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledSecureField(
                        pw_state,
                        "Cloud password".to_string(),
                        revealed.get(),
                        Modifier::empty().weight(1.0),
                        palette,
                    );
                    PillButton(
                        if revealed.get() { "Hide" } else { "Show" }.to_string(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty(),
                        move || revealed.set(!revealed.get()),
                    );
                },
            );
            let d1 = dispatch.clone();
            PillButton(
                "Unlock".to_string(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().fill_max_width(),
                move || {
                    let password = pw_state.text();
                    if !password.is_empty() {
                        d1.send(ClientCommand::SubmitPassword { password });
                    }
                },
            );
            let d2 = dispatch.clone();
            PillButton(
                "Log Out".to_string(),
                palette.surface,
                palette.danger_red,
                Modifier::empty().fill_max_width(),
                move || d2.send(ClientCommand::LogOut),
            );
        },
    );
}

#[composable]
fn QrLoginForm(token_url: String, expires_at: i32, palette: CrangramPalette, dispatch: Dispatch) {
    let now_secs = remember(|| mutableStateOf(unix_time_secs() as i64)).with(|s| *s);
    LaunchedEffect(expires_at, async move |_| {
        loop {
            now_secs.set(unix_time_secs() as i64);
            delay(Duration::from_secs(1)).await;
        }
    });
    let remaining = (i64::from(expires_at) - now_secs.get()).max(0);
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
            let d1 = dispatch.clone();
            let d2 = dispatch.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let da = d1.clone();
                    PillButton(
                        "Refresh QR".to_string(),
                        palette.accent,
                        palette.text_on_accent,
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
                    let total = qr.size() + quiet * 2;
                    let module = (size.width.min(size.height) / total as f32).max(1.0);
                    let ox = (size.width - module * total as f32) * 0.5;
                    let oy = (size.height - module * total as f32) * 0.5;
                    for y in 0..qr.size() {
                        for x in 0..qr.size() {
                            if qr.is_dark(x, y) {
                                let rect = Rect::from_origin_size(
                                    Point {
                                        x: ox + (x + quiet) as f32 * module,
                                        y: oy + (y + quiet) as f32 * module,
                                    },
                                    Size {
                                        width: module + 0.15,
                                        height: module + 0.15,
                                    },
                                );
                                scope.draw_rect_at(rect, dark_brush.clone());
                            }
                        }
                    }
                },
            );
        },
    );
}
