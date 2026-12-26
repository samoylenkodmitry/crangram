// Settings dialog showing account profile, edit profile, connection info, theme, and API credentials.

use std::rc::Rc;

use crangram_client::model::{AccountProfile, ClientCommand, ConnectionStatus};
use crangram_mtproto::Environment;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Column, ColumnSpec, ImeAction, KeyboardOptions,
        KeyboardType, LinearArrangement, Modifier, Point, RoundedCornerShape, Row, RowSpec,
        ScrollState, Text, TextFieldState, TextObfuscationMode, VerticalAlignment, composable,
        mutableStateOf, remember,
    },
    text::FontWeight,
    widgets::{Dialog, DialogSpec},
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, ConfirmActionRow, ConnectionDot, Dispatch, FocusRef,
        InputFieldSpec, PillButton, SecureFieldSpec, StyledSecureField, StyledTextField,
        connection_label,
    },
};

#[derive(Clone, PartialEq)]
pub(crate) struct SettingsViewData {
    pub(crate) profile: Option<AccountProfile>,
    pub(crate) connection: ConnectionStatus,
    pub(crate) active_dc_id: i16,
    pub(crate) active_layer: i32,
    pub(crate) saved_api_id: Option<i32>,
    pub(crate) dark_theme_override: Option<bool>,
}

#[composable]
pub(crate) fn SettingsDialog(
    data: SettingsViewData,
    palette: CrangramPalette,
    on_dismiss: Callback,
    dispatch: Dispatch,
) {
    let show_api_editor = remember(|| mutableStateOf(false)).with(|s| *s);
    let show_profile_editor = remember(|| mutableStateOf(false)).with(|s| *s);
    let reveal_api_id = remember(|| mutableStateOf(false)).with(|s| *s);
    let confirm_clear_cache = remember(|| mutableStateOf(false)).with(|s| *s);
    let confirm_logout = remember(|| mutableStateOf(false)).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let dismiss_bg = on_dismiss.clone();
    Dialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let info = data.clone();
            let d = dispatch.clone();
            let close = on_dismiss.clone();
            Column(
                Modifier::empty()
                    .width_in(300.0, 440.0)
                    .height_in(0.0, 640.0)
                    .vertical_scroll(scroll, false)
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
                    if let Some(profile) = info.profile.clone() {
                        ProfileCard(profile.clone(), palette, move || {
                            show_profile_editor.set(!show_profile_editor.get());
                        });
                        if show_profile_editor.get() {
                            ProfileEditorCard(profile.clone(), palette, d.clone(), move || {
                                show_profile_editor.set(false);
                            });
                        }
                        StatusRowsCard(
                            profile,
                            &info,
                            reveal_api_id,
                            confirm_clear_cache,
                            palette,
                            d.clone(),
                        );
                    }
                    ThemeSelector(info.dark_theme_override, palette, d.clone());
                    if show_api_editor.get() {
                        ApiReconfigCard(info.saved_api_id, palette, d.clone(), move || {
                            show_api_editor.set(false);
                        });
                    } else {
                        PillButton(
                            "Reconfigure API Credentials".to_string(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().fill_max_width(),
                            move || show_api_editor.set(true),
                        );
                    }
                    if confirm_logout.get() {
                        let d_out = d.clone();
                        let close_out = close.clone();
                        ConfirmActionRow(
                            "Log out and clear session?",
                            "Confirm Log Out",
                            palette,
                            move || {
                                d_out.send(ClientCommand::LogOut);
                                confirm_logout.set(false);
                                close_out.call();
                            },
                            move || confirm_logout.set(false),
                        );
                    } else {
                        PillButton(
                            "Log Out".to_string(),
                            palette.danger_red,
                            palette.text_on_accent,
                            Modifier::empty().fill_max_width(),
                            move || confirm_logout.set(true),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn ProfileCard(
    profile: AccountProfile,
    palette: CrangramPalette,
    on_edit_toggle: impl Fn() + 'static,
) {
    let edit_cb = Rc::new(on_edit_toggle);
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
                    ring_color: palette.surface,
                    cache_key: None,
                    image_bytes: None,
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
                        text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                },
            );
            let ec = Rc::clone(&edit_cb);
            VectorIconButton(
                IconKind::Edit,
                IconButtonSpec::round(palette.surface_elevated, palette.accent_text, 36.0),
                move || ec(),
            );
        },
    );
}

#[composable]
fn ProfileEditorCard(
    profile: AccountProfile,
    palette: CrangramPalette,
    dispatch: Dispatch,
    on_done: impl Fn() + 'static,
) {
    let first_state = remember(|| TextFieldState::new(profile.first_name.clone())).with(|s| *s);
    let last_state = remember(|| TextFieldState::new(profile.last_name.clone())).with(|s| *s);
    let about_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let error_msg = remember(|| mutableStateOf(None::<String>)).with(|s| *s);
    let last_focus = remember(FocusRef::new).with(Clone::clone);
    let about_focus = remember(FocusRef::new).with(Clone::clone);
    let done = Rc::new(on_done);

    let d_save = dispatch;
    let done_save = Rc::clone(&done);
    let submit = Callback::new(move || {
        let first_name = first_state.text().trim().to_string();
        if first_name.is_empty() {
            error_msg.set(Some("First name cannot be empty.".to_string()));
            return;
        }
        error_msg.set(None);
        d_save.send(ClientCommand::UpdateProfile {
            first_name,
            last_name: last_state.text().trim().to_string(),
            about: about_state.text().trim().to_string(),
        });
        done_save();
    });

    let lf_next = last_focus.clone();
    let focus_last = Callback::new(move || {
        lf_next.request_focus();
    });
    let af_next = about_focus.clone();
    let focus_about = Callback::new(move || {
        af_next.request_focus();
    });

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Edit Profile",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            StyledTextField(
                first_state,
                InputFieldSpec::single_line("First name")
                    .with_ime_action(ImeAction::Next)
                    .with_submit(focus_last.clone()),
                Modifier::empty().fill_max_width(),
                palette,
            );
            StyledTextField(
                last_state,
                InputFieldSpec::single_line("Last name (optional)")
                    .with_focus(last_focus.clone())
                    .with_ime_action(ImeAction::Next)
                    .with_submit(focus_about.clone()),
                Modifier::empty().fill_max_width(),
                palette,
            );
            StyledTextField(
                about_state,
                InputFieldSpec::single_line("Bio / About (optional)")
                    .with_focus(about_focus.clone())
                    .with_ime_action(ImeAction::Done)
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
            let s_btn = submit.clone();
            let c_btn = Rc::clone(&done);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let s_click = s_btn.clone();
                    PillButton(
                        "Save Profile".to_string(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0),
                        move || s_click.call(),
                    );
                    let c_click = Rc::clone(&c_btn);
                    PillButton(
                        "Cancel".to_string(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty().weight(1.0),
                        move || c_click(),
                    );
                },
            );
        },
    );
}

#[composable]
fn StatusRowsCard(
    profile: AccountProfile,
    info: &SettingsViewData,
    reveal_api_id: cranpose::MutableState<bool>,
    confirm_clear_cache: cranpose::MutableState<bool>,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let conn = info.connection.clone();
    let conn_lbl = connection_label(&conn);
    let dc_layer = format!("DC{} · Layer {}", info.active_dc_id, info.active_layer);
    let saved_api_id = info.saved_api_id;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let c = conn.clone();
            let dc_row = dc_layer.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Connection",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    let c_inner = c.clone();
                    let dc = dc_row.clone();
                    Row(
                        Modifier::empty(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            ConnectionDot(c_inner.clone(), palette);
                            Text(
                                format!("{conn_lbl} · {dc}"),
                                Modifier::empty(),
                                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                        },
                    );
                },
            );
            if let Some(api_id) = saved_api_id {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            "API ID",
                            Modifier::empty(),
                            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                        Row(
                            Modifier::empty(),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                Text(
                                    if reveal_api_id.get() {
                                        api_id.to_string()
                                    } else {
                                        "•••••••".to_string()
                                    },
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                );
                                VectorIconButton(
                                    if reveal_api_id.get() {
                                        IconKind::EyeOff
                                    } else {
                                        IconKind::Eye
                                    },
                                    IconButtonSpec::compact(
                                        palette.surface_elevated,
                                        palette.text_secondary,
                                        28.0,
                                    ),
                                    move || reveal_api_id.set(!reveal_api_id.get()),
                                );
                            },
                        );
                    },
                );
            }
            StatRow("Push Notifications", profile.push_status.clone(), palette);
            StatRow(
                "Active Secret Chats",
                profile.secret_chat_count.to_string(),
                palette,
            );
            if confirm_clear_cache.get() {
                let d_clear = dispatch.clone();
                ConfirmActionRow(
                    "Remove cached media files?",
                    "Confirm Clear",
                    palette,
                    move || {
                        d_clear.send(ClientCommand::ClearCache);
                        confirm_clear_cache.set(false);
                    },
                    move || confirm_clear_cache.set(false),
                );
            } else {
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
                        PillButton(
                            "Clear Cache".to_string(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty(),
                            move || confirm_clear_cache.set(true),
                        );
                    },
                );
            }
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
                                .height_in(40.0, f32::INFINITY)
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
    let reveal_hash = remember(|| mutableStateOf(false)).with(|s| *s);
    let env_state = remember(|| mutableStateOf(Environment::Production)).with(|s| *s);
    let error_msg = remember(|| mutableStateOf(None::<String>)).with(|s| *s);
    let hash_focus = remember(FocusRef::new).with(Clone::clone);
    let done = Rc::new(on_done);

    let d_save = dispatch;
    let f_save = Rc::clone(&done);
    let submit = Callback::new(move || {
        let hash = hash_state.text().trim().to_string();
        let Ok(api_id) = id_state.text().trim().parse::<i32>() else {
            error_msg.set(Some("Enter a valid numeric API ID.".to_string()));
            return;
        };
        if api_id <= 0 || hash.len() < 16 {
            error_msg.set(Some(
                "Positive API ID and full API Hash required.".to_string(),
            ));
            return;
        }
        error_msg.set(None);
        d_save.send(ClientCommand::SetApiCredentials {
            api_id,
            api_hash: hash,
            env: env_state.get(),
        });
        f_save();
    });

    let hf_next = hash_focus.clone();
    let focus_hash = Callback::new(move || {
        hf_next.request_focus();
    });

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
                InputFieldSpec::single_line("API ID")
                    .with_keyboard(KeyboardOptions {
                        keyboard_type: KeyboardType::Number,
                        ime_action: ImeAction::Next,
                        auto_correct: false,
                        ..KeyboardOptions::default()
                    })
                    .with_submit(focus_hash.clone()),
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
                        hash_state,
                        SecureFieldSpec::new(
                            "New API Hash",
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
                        IconButtonSpec::round(
                            palette.surface_elevated,
                            palette.text_secondary,
                            40.0,
                        ),
                        move || reveal_hash.set(!reveal_hash.get()),
                    );
                },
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
            if let Some(err) = error_msg.get() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let s_click = submit.clone();
            let fin2 = Rc::clone(&done);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let sc = s_click.clone();
                    PillButton(
                        "Save".to_string(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0),
                        move || sc.call(),
                    );
                    let f_cancel = Rc::clone(&fin2);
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
