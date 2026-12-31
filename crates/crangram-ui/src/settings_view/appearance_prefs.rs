// Extended appearance, accent themes, scalable text, reduced motion/transparency,
// and per-chat wallpaper customization dialogs (X02).

use std::rc::Rc;

use crangram_client::{
    AppearanceAccent, AppearancePrefsState, ChatId, ChatWallpaperOverride, ChatWallpaperScope,
    TEXT_SCALE_PRESETS, TelegramWallpaperEntry,
};
use cranpose::{
    CornerRadii,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, LinearArrangement, Modifier,
        Point, RoundedCornerShape, Row, RowSpec, ScrollState, Size, Text, VerticalAlignment,
        composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::{AppServices, Backdrop},
    dye,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::AppearancePrefsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, CrangramVerticalScrollbar, PillButton, glass_modal_modifier},
};

const CHAT_THEME_EMOTICONS: [&str; 6] = ["🌊", "🌿", "🔥", "💜", "🌙", "✨"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChipState {
    Selected,
    Unselected,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToggleState {
    On,
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChatWallpaperAudience {
    GroupOrChannel,
    Private(ChatWallpaperScope),
}

#[composable]
pub(crate) fn AppearancePrefsDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_dismiss: Callback,
) {
    let vm = viewModel("appearance-prefs", move |scope| {
        AppearancePrefsViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let dialogs = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let dismiss_bg = on_dismiss.clone();

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let state = state.clone();
            let dialogs = dialogs.clone();
            let close = on_dismiss.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("appearance-prefs-dialog")
                        .width_in(0.0, 440.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let state = state.clone();
                    let dialogs = dialogs.clone();
                    let close_hdr = close.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(14.0)),
                        move || {
                            DialogHeader("Appearance & Accessibility", palette, close_hdr.clone());
                            StatusFeedback(&state, palette);
                            AccentThemeSection(vm, state.accent_theme, palette);
                            TextScaleSection(vm, state.text_scale_percent, palette);
                            AccessibilitySection(vm, &state, palette);
                            super::power_night_prefs::AutoNightModeSection(services, palette);
                            super::power_night_prefs::PowerSavingSection(services, palette);
                            super::app_icon_prefs::AppIconSection(palette);
                            crate::chat_swipe_prefs::ChatSwipeSettingsSection(services, palette);
                            PerChatWallpapersSummarySection(vm, &state, &dialogs.dialogs, palette);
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
pub(crate) fn ChatAppearanceDialog(
    chat: ChatId,
    chat_title: String,
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_dismiss: Callback,
) {
    let vm = viewModel(("chat-appearance", chat), move |scope| {
        AppearancePrefsViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let apply_for_both = rememberMutableStateOf(|| false);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let current = state.chat_override(chat).cloned();
    let is_private = matches!(chat, ChatId::User(_));
    let dismiss_bg = on_dismiss.clone();

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let state = state.clone();
            let current = current.clone();
            let title = format!("Wallpaper · {chat_title}");
            let close = on_dismiss.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("chat-appearance-dialog")
                        .width_in(0.0, 440.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let state = state.clone();
                    let current = current.clone();
                    let close_hdr = close.clone();
                    let title = title.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            DialogHeader(&title, palette, close_hdr.clone());
                            StatusFeedback(&state, palette);
                            if state.updating_chat == Some(chat) {
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(16.0, 16.0),
                                            palette.accent,
                                            2.0,
                                        );
                                        Text(
                                            "Applying chat appearance...",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::MEDIUM,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                            }
                            ChatBackdropPicker(chat, vm, current.as_ref(), palette);
                            ChatAccentPicker(chat, vm, current.as_ref(), palette);
                            ChatThemeEmoticonPicker(chat, vm, current.as_ref(), palette);
                            let audience = if is_private {
                                ChatWallpaperAudience::Private(if apply_for_both.get() {
                                    ChatWallpaperScope::ForBoth
                                } else {
                                    ChatWallpaperScope::SelfOnly
                                })
                            } else {
                                ChatWallpaperAudience::GroupOrChannel
                            };
                            ChatTelegramWallpapersSection(
                                chat,
                                audience,
                                Callback::new(move || apply_for_both.set(!apply_for_both.get())),
                                vm,
                                &state,
                                palette,
                            );
                            PillButton(
                                "Reset to Default".to_string(),
                                palette.danger_soft,
                                palette.danger_red,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("chat-wallpaper-revert-btn"),
                                move || vm.get().on_revert_chat_wallpaper(chat),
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
fn DialogHeader(title: &str, palette: CrangramPalette, on_close: Callback) {
    let title = title.to_owned();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                title.clone(),
                Modifier::empty().weight(1.0),
                text_style(17.0, FontWeight::BOLD, palette.text_primary),
            );
            let close = on_close.clone();
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 34.0),
                move || close.call(),
            );
        },
    );
}

#[composable]
fn StatusFeedback(state: &AppearancePrefsState, palette: CrangramPalette) {
    if let Some(err) = &state.error {
        let err = err.clone();
        Text(
            err,
            Modifier::empty().test_tag("appearance-prefs-error"),
            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
        );
    } else if let Some(msg) = &state.status_message {
        let msg = msg.clone();
        Text(
            msg,
            Modifier::empty().test_tag("appearance-prefs-status"),
            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
        );
    }
}

#[composable]
fn AccentThemeSection(
    vm: Handle<AppearancePrefsViewModel>,
    active: AppearanceAccent,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Accent Theme",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for preset in AppearanceAccent::ALL {
                        key(preset.to_u8(), move || {
                            let chip_state = if preset == active {
                                ChipState::Selected
                            } else {
                                ChipState::Unselected
                            };
                            AccentChip(
                                preset,
                                chip_state,
                                format!("accent-theme-{}", preset.key()),
                                palette,
                                Callback::new(move || vm.get().on_select_accent(preset)),
                            );
                        });
                    }
                },
            );
        },
    );
}

#[composable]
fn AccentChip(
    preset: AppearanceAccent,
    state: ChipState,
    tag: String,
    palette: CrangramPalette,
    on_click: Callback,
) {
    let selected = state == ChipState::Selected;
    let [light, deep] = dye::accent_swatch(preset);
    let bg = if selected {
        palette.accent
    } else {
        palette.surface
    };
    let fg = if selected {
        palette.text_on_accent
    } else {
        palette.text_primary
    };
    Row(
        crate::glass::pill(Modifier::empty(), bg)
            .padding_symmetric(10.0, 6.0)
            .semantics(move |cfg| cfg.selected = Some(selected))
            .test_tag(tag)
            .clickable(move |_: Point| on_click.call()),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(12.0, 12.0)
                    .draw_behind(move |scope| {
                        let Size { width, height } = scope.size();
                        scope.draw_circle(
                            Brush::vertical_gradient(vec![light, deep], 0.0, height),
                            Point::new(width * 0.5, height * 0.5),
                            width.min(height) * 0.5,
                        );
                    }),
                BoxSpec::new(),
                || {},
            );
            Text(
                preset.label(),
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, fg),
            );
        },
    );
}

#[composable]
fn TextScaleSection(
    vm: Handle<AppearancePrefsViewModel>,
    active_percent: u16,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                format!("Text Size ({active_percent}%)"),
                Modifier::empty().test_tag("text-scale-label"),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for preset in TEXT_SCALE_PRESETS {
                        key(preset, move || {
                            let selected = preset == active_percent;
                            PillButton(
                                format!("{preset}%"),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty()
                                    .weight(1.0)
                                    .semantics(move |cfg| cfg.selected = Some(selected))
                                    .test_tag(format!("text-scale-{preset}")),
                                move || vm.get().on_select_text_scale(preset),
                            );
                        });
                    }
                },
            );
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.bubble_in)
                    .rounded_corners(12.0)
                    .padding(10.0)
                    .test_tag("text-scale-preview"),
                BoxSpec::new(),
                move || {
                    Text(
                        "Preview message text scales smoothly across chats, comments, and menus.",
                        Modifier::empty(),
                        text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                    );
                },
            );
        },
    );
}

#[composable]
fn AccessibilitySection(
    vm: Handle<AppearancePrefsViewModel>,
    state: &AppearancePrefsState,
    palette: CrangramPalette,
) {
    let reduce_motion = state.reduce_motion;
    let reduce_transparency = state.reduce_transparency;
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Motion & Transparency",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            ToggleCard(
                "Reduce motion",
                "Freeze live wallpaper drift and disable spring transitions.",
                if reduce_motion {
                    ToggleState::On
                } else {
                    ToggleState::Off
                },
                "accessibility-reduce-motion",
                palette,
                Callback::new(move || vm.get().on_toggle_reduce_motion()),
            );
            ToggleCard(
                "Reduce transparency",
                "Use high-contrast opaque panels instead of blurred glass lenses.",
                if reduce_transparency {
                    ToggleState::On
                } else {
                    ToggleState::Off
                },
                "accessibility-reduce-transparency",
                palette,
                Callback::new(move || vm.get().on_toggle_reduce_transparency()),
            );
        },
    );
}

#[composable]
fn ToggleCard(
    title: &'static str,
    subtitle: &'static str,
    state: ToggleState,
    tag: &'static str,
    palette: CrangramPalette,
    on_toggle: Callback,
) {
    let enabled = state == ToggleState::On;
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Column(
                Modifier::empty()
                    .weight(1.0)
                    .padding_each(0.0, 0.0, 8.0, 0.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    Text(
                        title,
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        subtitle,
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            let on_toggle = on_toggle.clone();
            PillButton(
                if enabled { "On" } else { "Off" }.to_string(),
                if enabled {
                    palette.accent
                } else {
                    palette.surface_elevated
                },
                if enabled {
                    palette.text_on_accent
                } else {
                    palette.text_secondary
                },
                Modifier::empty()
                    .semantics(move |cfg| cfg.selected = Some(enabled))
                    .test_tag(tag),
                move || on_toggle.call(),
            );
        },
    );
}

#[composable]
fn PerChatWallpapersSummarySection(
    vm: Handle<AppearancePrefsViewModel>,
    state: &AppearancePrefsState,
    dialogs: &[crangram_client::DialogSummary],
    palette: CrangramPalette,
) {
    let overrides = state.chat_wallpapers.clone();
    let loading = state.loading_wallpapers;
    let catalog_count = state.wallpapers_catalog.len();
    let chat_names: Rc<Vec<(ChatId, String)>> = Rc::new(
        overrides
            .iter()
            .map(|ov| {
                let title = dialogs.iter().find(|d| d.id == ov.chat_id).map_or_else(
                    || format!("Chat {}", ov.chat_id.stable_key()),
                    |d| d.title.clone(),
                );
                (ov.chat_id, title)
            })
            .collect(),
    );

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                format!("Per-Chat Wallpapers ({})", overrides.len()),
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            PillButton(
                if loading {
                    "Loading Telegram Wallpapers...".to_string()
                } else if catalog_count > 0 {
                    format!("Reload Telegram Wallpapers ({catalog_count})")
                } else {
                    "Load Telegram Wallpapers".to_string()
                },
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("load-wallpapers-btn"),
                move || vm.get().on_load_wallpapers(),
            );
            if overrides.is_empty() {
                Text(
                    "Open any chat's info panel and tap Chat Wallpaper to set a custom backdrop, accent, or Telegram wallpaper for that conversation.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            } else {
                for (ov, (_, title)) in overrides.iter().zip(chat_names.iter()) {
                    let chat_id = ov.chat_id;
                    let title = title.clone();
                    let detail = describe_override(ov);
                    key(chat_id.stable_key(), move || {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .background(palette.surface)
                                .rounded_corners(10.0)
                                .padding(10.0),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                let title = title.clone();
                                let detail = detail.clone();
                                Column(
                                    Modifier::empty().weight(1.0),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                    move || {
                                        Text(
                                            title.clone(),
                                            Modifier::empty(),
                                            text_style(
                                                13.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_primary,
                                            ),
                                        );
                                        Text(
                                            detail.clone(),
                                            Modifier::empty(),
                                            text_style(
                                                11.5,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                                PillButton(
                                    "Reset".to_string(),
                                    palette.danger_soft,
                                    palette.danger_red,
                                    Modifier::empty().test_tag(format!(
                                        "chat-wallpaper-reset-{}",
                                        chat_id.stable_key()
                                    )),
                                    move || vm.get().on_revert_chat_wallpaper(chat_id),
                                );
                            },
                        );
                    });
                }
            }
        },
    );
}

#[composable]
fn ChatBackdropPicker(
    chat: ChatId,
    vm: Handle<AppearancePrefsViewModel>,
    current: Option<&ChatWallpaperOverride>,
    palette: CrangramPalette,
) {
    let active_key = current.and_then(|ov| ov.local_backdrop.clone());
    let active_accent = current.and_then(|ov| ov.accent_override);
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Chat Backdrop",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            let active_key_row = active_key.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for backdrop in Backdrop::ALL {
                        let is_selected = active_key_row.as_deref() == Some(backdrop.key());
                        key(backdrop as usize, move || {
                            PillButton(
                                backdrop.label().to_string(),
                                if is_selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if is_selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty()
                                    .semantics(move |cfg| cfg.selected = Some(is_selected))
                                    .test_tag(format!("chat-backdrop-{}", backdrop.key())),
                                move || {
                                    vm.get().on_set_chat_local(
                                        chat,
                                        Some(backdrop.key().to_owned()),
                                        active_accent,
                                    );
                                },
                            );
                        });
                    }
                },
            );
        },
    );
}

#[composable]
fn ChatAccentPicker(
    chat: ChatId,
    vm: Handle<AppearancePrefsViewModel>,
    current: Option<&ChatWallpaperOverride>,
    palette: CrangramPalette,
) {
    let active_backdrop = current.and_then(|ov| ov.local_backdrop.clone());
    let active_accent = current.and_then(|ov| ov.accent_override);
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Chat Accent Override",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            let active_backdrop_row = active_backdrop.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for preset in AppearanceAccent::ALL {
                        let backdrop = active_backdrop_row.clone();
                        let chip_state =
                            if active_accent.unwrap_or(AppearanceAccent::Default) == preset {
                                ChipState::Selected
                            } else {
                                ChipState::Unselected
                            };
                        key(preset.to_u8(), move || {
                            let backdrop = backdrop.clone();
                            AccentChip(
                                preset,
                                chip_state,
                                format!("chat-accent-{}", preset.key()),
                                palette,
                                Callback::new(move || {
                                    let chosen =
                                        (preset != AppearanceAccent::Default).then_some(preset);
                                    vm.get().on_set_chat_local(chat, backdrop.clone(), chosen);
                                }),
                            );
                        });
                    }
                },
            );
        },
    );
}

#[composable]
fn ChatThemeEmoticonPicker(
    chat: ChatId,
    vm: Handle<AppearancePrefsViewModel>,
    current: Option<&ChatWallpaperOverride>,
    palette: CrangramPalette,
) {
    let active_emoticon = current.and_then(|ov| ov.theme_emoticon.clone());
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Telegram Chat Theme",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            let active_row = active_emoticon.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for (idx, emoji) in CHAT_THEME_EMOTICONS.into_iter().enumerate() {
                        let selected = active_row.as_deref() == Some(emoji);
                        key(idx, move || {
                            PillButton(
                                emoji.to_string(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty().test_tag(format!("chat-theme-emoji-{idx}")),
                                move || vm.get().on_set_chat_theme(chat, Some(emoji.to_owned())),
                            );
                        });
                    }
                    PillButton(
                        "Clear".to_string(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty().test_tag("chat-theme-clear"),
                        move || vm.get().on_set_chat_theme(chat, None),
                    );
                },
            );
        },
    );
}

#[composable]
fn ChatTelegramWallpapersSection(
    chat: ChatId,
    audience: ChatWallpaperAudience,
    on_toggle_both: Callback,
    vm: Handle<AppearancePrefsViewModel>,
    state: &AppearancePrefsState,
    palette: CrangramPalette,
) {
    let catalog = state.wallpapers_catalog.clone();
    let loading = state.loading_wallpapers;
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Telegram Cloud Wallpapers",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if let ChatWallpaperAudience::Private(scope) = audience {
                let for_both = scope == ChatWallpaperScope::ForBoth;
                let toggle = on_toggle_both.clone();
                PillButton(
                    if for_both {
                        "Scope: Apply for both participants"
                    } else {
                        "Scope: Only for me"
                    }
                    .to_string(),
                    if for_both {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("chat-wallpaper-for-both"),
                    move || toggle.call(),
                );
            }
            if catalog.is_empty() {
                PillButton(
                    if loading {
                        "Loading Telegram Wallpapers..."
                    } else {
                        "Load Telegram Wallpapers"
                    }
                    .to_string(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("chat-load-wallpapers-btn"),
                    move || vm.get().on_load_wallpapers(),
                );
            } else {
                let catalog_row = catalog.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(8.0)
                        .cross_axis_spacing(8.0),
                    move || {
                        for entry in catalog_row.iter().take(12) {
                            let wp = entry.clone();
                            let scope = match audience {
                                ChatWallpaperAudience::Private(s) => s,
                                ChatWallpaperAudience::GroupOrChannel => {
                                    ChatWallpaperScope::SelfOnly
                                }
                            };
                            key(wp.id, move || {
                                TelegramWallpaperSwatch(wp.clone(), palette, move || {
                                    vm.get().on_set_chat_telegram_wallpaper(
                                        chat,
                                        wp.clone(),
                                        scope,
                                    );
                                });
                            });
                        }
                    },
                );
            }
        },
    );
}

#[composable]
fn TelegramWallpaperSwatch(
    entry: TelegramWallpaperEntry,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let top = rgb24_to_color(entry.background_color.unwrap_or(0x143254));
    let bottom = rgb24_to_color(
        entry
            .second_background_color
            .or(entry.background_color)
            .unwrap_or(0x0A1A2F),
    );
    let label = entry
        .slug
        .clone()
        .or_else(|| entry.emoticon.clone())
        .unwrap_or_else(|| format!("#{}", entry.id));
    let id = entry.id;
    let click = Rc::new(on_click);
    Box(
        Modifier::empty()
            .size_points(88.0, 56.0)
            .rounded_corners(12.0)
            .clip_to_bounds()
            .draw_behind(move |scope| {
                let Size { width, height } = scope.size();
                scope.draw_round_rect(
                    Brush::vertical_gradient(vec![top, bottom], 0.0, height),
                    CornerRadii::uniform(12.0),
                );
                let _ = width;
            })
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(12.0),
            )
            .padding(6.0)
            .test_tag(format!("tg-wallpaper-{id}"))
            .clickable(move |_: Point| click()),
        BoxSpec::new().content_alignment(Alignment::BOTTOM_START),
        move || {
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(10.5, FontWeight::SEMI_BOLD, Color::WHITE),
            );
        },
    );
}

fn describe_override(ov: &ChatWallpaperOverride) -> String {
    let mut parts = Vec::new();
    if let Some(bg) = &ov.local_backdrop {
        parts.push(format!("Backdrop: {bg}"));
    }
    if let Some(accent) = ov.accent_override {
        parts.push(format!("Accent: {}", accent.label()));
    }
    if let Some(theme) = &ov.theme_emoticon {
        parts.push(format!("Theme: {theme}"));
    }
    if ov.telegram_wallpaper.is_some() {
        parts.push(if ov.for_both {
            "Cloud wallpaper (both)".to_owned()
        } else {
            "Cloud wallpaper".to_owned()
        });
    }
    if parts.is_empty() {
        "Custom appearance".to_owned()
    } else {
        parts.join(" · ")
    }
}

pub(crate) fn rgb24_to_color(rgb: u32) -> Color {
    let r = ((rgb >> 16) & 0xFF) as u8;
    let g = ((rgb >> 8) & 0xFF) as u8;
    let b = (rgb & 0xFF) as u8;
    Color::from_rgb_u8(r, g, b)
}
