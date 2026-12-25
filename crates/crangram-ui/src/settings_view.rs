// Settings dialog showing account profile, push/storage stats, theme selector, and API credentials.

use crangram_client::model::{AccountProfile, AppSnapshot, ClientCommand};
use crangram_mtproto::Environment;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Column, ColumnSpec, KeyboardOptions, KeyboardType,
        LinearArrangement, Modifier, Point, RoundedCornerShape, Row, RowSpec, Text, TextFieldState,
        VerticalAlignment, composable, mutableStateOf, remember,
    },
    text::FontWeight,
    widgets::{Dialog, DialogSpec},
};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, Dispatch, IconChip, InputFieldSpec, PillButton,
        StyledSecureField, StyledTextField,
    },
};

#[composable]
pub(crate) fn SettingsDialog(
    snapshot: AppSnapshot,
    palette: CrangramPalette,
    on_dismiss: Callback,
    dispatch: Dispatch,
) {
    let show_api_editor = remember(|| mutableStateOf(false)).with(|s| *s);
    let dismiss_bg = on_dismiss.clone();
    Dialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let snap = snapshot.clone();
            let d = dispatch.clone();
            let close = on_dismiss.clone();
            Column(
                Modifier::empty()
                    .width_in(300.0, 440.0)
                    .background(palette.sidebar_bg)
                    .rounded_corners(18.0)
                    .border(
                        1.0,
                        Brush::solid(palette.divider),
                        RoundedCornerShape::uniform(18.0),
                    )
                    .padding(20.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    let close_hdr = close.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Text(
                                "Settings",
                                Modifier::empty(),
                                text_style(18.0, FontWeight::BOLD, palette.text_primary),
                            );
                            let c = close_hdr.clone();
                            IconChip(
                                "×".to_string(),
                                palette.surface,
                                palette.text_secondary,
                                30.0,
                                move || c.call(),
                            );
                        },
                    );
                    if let Some(profile) = snap.profile.clone() {
                        ProfileCard(profile.clone(), palette);
                        StatusRowsCard(profile, palette, d.clone());
                    }
                    ThemeSelector(snap.dark_theme_override, palette, d.clone());
                    if show_api_editor.get() {
                        ApiReconfigCard(snap.saved_api_id, palette, d.clone(), move || {
                            show_api_editor.set(false);
                        });
                    } else {
                        PillButton(
                            "Reconfigure API Credentials".to_string(),
                            palette.surface,
                            palette.accent,
                            Modifier::empty().fill_max_width(),
                            move || show_api_editor.set(true),
                        );
                    }
                    let d_out = d.clone();
                    let close_out = close.clone();
                    PillButton(
                        "Log Out".to_string(),
                        palette.danger_red,
                        palette.text_on_accent,
                        Modifier::empty().fill_max_width(),
                        move || {
                            d_out.send(ClientCommand::LogOut);
                            close_out.call();
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn ProfileCard(profile: AccountProfile, palette: CrangramPalette) {
    let full_name = format!("{} {}", profile.first_name, profile.last_name)
        .trim()
        .to_string();
    let display_name = if full_name.is_empty() {
        "Telegram User".to_string()
    } else {
        full_name
    };
    let color_idx = (profile.user_id.unsigned_abs() % 8) as u8;
    let subtitle = profile
        .username
        .as_deref()
        .map(|u| format!("@{u}"))
        .or_else(|| profile.phone.clone())
        .unwrap_or_else(|| format!("ID {}", profile.user_id));
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(12.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Avatar(
                display_name.clone(),
                AvatarSpec {
                    color_index: color_idx,
                    size: 50.0,
                    online: true,
                    is_secret: false,
                },
                palette,
            );
            let name_col = display_name.clone();
            let sub_col = subtitle.clone();
            let dc_label = format!("DC{} · {}", profile.dc_id, profile.environment);
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    Text(
                        name_col.clone(),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                    );
                    Text(
                        sub_col.clone(),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                    Text(
                        dc_label.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::MEDIUM, palette.accent),
                    );
                },
            );
        },
    );
}

#[composable]
fn StatusRowsCard(profile: AccountProfile, palette: CrangramPalette, dispatch: Dispatch) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            StatRow("Push Notifications", profile.push_status.clone(), palette);
            StatRow(
                "Active Secret Chats",
                profile.secret_chat_count.to_string(),
                palette,
            );
            let d_row = dispatch.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        format!("Cached Blobs: {}", profile.cached_blobs),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    let d = d_row.clone();
                    PillButton(
                        "Clear Cache".to_string(),
                        palette.surface_elevated,
                        palette.accent,
                        Modifier::empty(),
                        move || d.send(ClientCommand::ClearCache),
                    );
                },
            );
        },
    );
}

#[composable]
fn StatRow(label: &'static str, value: String, palette: CrangramPalette) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpaceBetween),
        move || {
            Text(
                label,
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            Text(
                value.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
        },
    );
}

#[composable]
fn ThemeSelector(current: Option<bool>, palette: CrangramPalette, dispatch: Dispatch) {
    let options: [(&'static str, Option<bool>); 3] = [
        ("System", None),
        ("Dark", Some(true)),
        ("Light", Some(false)),
    ];
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Theme",
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            let d_row = dispatch.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for (label, value) in options {
                        let selected = current == value;
                        let d = d_row.clone();
                        Box(
                            Modifier::empty()
                                .weight(1.0)
                                .background(if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                })
                                .rounded_corners(10.0)
                                .clickable(move |_: Point| {
                                    d.send(ClientCommand::SetThemeOverride(value));
                                })
                                .padding_vertical(8.0),
                            BoxSpec::new().content_alignment(Alignment::CENTER),
                            move || {
                                Text(
                                    label,
                                    Modifier::empty(),
                                    text_style(
                                        13.0,
                                        FontWeight::SEMI_BOLD,
                                        if selected {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_primary
                                        },
                                    ),
                                );
                            },
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn ApiReconfigCard(
    saved_api_id: Option<i32>,
    palette: CrangramPalette,
    dispatch: Dispatch,
    on_done: impl Fn() + 'static,
) {
    let id_state = remember(|| {
        TextFieldState::new(saved_api_id.map_or_else(String::new, |id| id.to_string()))
    })
    .with(|s| *s);
    let hash_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let env_state = remember(|| mutableStateOf(Environment::Production)).with(|s| *s);
    let done = std::rc::Rc::new(on_done);

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            StyledTextField(
                id_state,
                InputFieldSpec::single_line("API ID").with_keyboard(KeyboardOptions {
                    keyboard_type: KeyboardType::Number,
                    auto_correct: false,
                    ..KeyboardOptions::default()
                }),
                Modifier::empty().fill_max_width(),
                palette,
            );
            StyledSecureField(
                hash_state,
                "New API Hash".to_string(),
                false,
                Modifier::empty().fill_max_width(),
                palette,
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let prod = env_state.get() == Environment::Production;
                    PillButton(
                        "Prod".to_string(),
                        if prod {
                            palette.accent
                        } else {
                            palette.surface_elevated
                        },
                        if prod {
                            palette.text_on_accent
                        } else {
                            palette.text_secondary
                        },
                        Modifier::empty().weight(1.0),
                        move || env_state.set(Environment::Production),
                    );
                    PillButton(
                        "Test".to_string(),
                        if !prod {
                            palette.warning_amber
                        } else {
                            palette.surface_elevated
                        },
                        if !prod {
                            palette.text_on_accent
                        } else {
                            palette.text_secondary
                        },
                        Modifier::empty().weight(1.0),
                        move || env_state.set(Environment::Test),
                    );
                },
            );
            let d = dispatch.clone();
            let fin1 = std::rc::Rc::clone(&done);
            let fin2 = std::rc::Rc::clone(&done);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let d_save = d.clone();
                    let f = std::rc::Rc::clone(&fin1);
                    PillButton(
                        "Save".to_string(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0),
                        move || {
                            let hash = hash_state.text().trim().to_string();
                            if let Ok(api_id) = id_state.text().trim().parse::<i32>()
                                && api_id > 0
                                && !hash.is_empty()
                            {
                                d_save.send(ClientCommand::SetApiCredentials {
                                    api_id,
                                    api_hash: hash,
                                    env: env_state.get(),
                                });
                                f();
                            }
                        },
                    );
                    let f_cancel = std::rc::Rc::clone(&fin2);
                    PillButton(
                        "Cancel".to_string(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty().weight(1.0),
                        move || f_cancel(),
                    );
                },
            );
        },
    );
}
