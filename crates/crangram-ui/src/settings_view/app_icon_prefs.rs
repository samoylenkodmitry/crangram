// Runtime alternate application icon picker backed by `cranpose_services::app_icon` (`L1040`).

use cranpose::{
    prelude::{
        Box, BoxSpec, Color, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row, RowSpec,
        Text, VerticalAlignment, composable, key, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_services::{
    AppIconError, AppIconOutcome, rememberAppIconState, reset_app_icon, set_app_icon,
};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::Callback,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChoiceSelection {
    Selected,
    Unselected,
}

impl ChoiceSelection {
    const fn from_selected(selected: bool) -> Self {
        if selected {
            Self::Selected
        } else {
            Self::Unselected
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum AppIconFeedback {
    None,
    Notice(String),
    Error(String),
}

fn icon_tag_slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "custom".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn icon_display_label(name: &str) -> String {
    let cleaned = name
        .strip_prefix("AppIcon")
        .or_else(|| name.strip_prefix("app_icon_"))
        .or_else(|| name.strip_prefix("icon_"))
        .unwrap_or(name)
        .trim_matches(['-', '_', ' ']);
    if cleaned.is_empty() {
        name.to_owned()
    } else {
        cleaned.replace(['_', '-'], " ")
    }
}

fn swatch_color(name: Option<&str>, palette: CrangramPalette) -> Color {
    let Some(raw) = name else {
        return palette.accent;
    };
    let lower = raw.to_ascii_lowercase();
    if lower.contains("dark") || lower.contains("midnight") || lower.contains("night") {
        Color::from_rgb_u8(28, 38, 62)
    } else if lower.contains("sunset") || lower.contains("warm") || lower.contains("orange") {
        Color::from_rgb_u8(232, 108, 62)
    } else if lower.contains("emerald") || lower.contains("mint") || lower.contains("green") {
        Color::from_rgb_u8(36, 178, 120)
    } else if lower.contains("violet") || lower.contains("purple") || lower.contains("amethyst") {
        Color::from_rgb_u8(138, 86, 224)
    } else if lower.contains("arctic") || lower.contains("ice") || lower.contains("classic") {
        Color::from_rgb_u8(56, 168, 240)
    } else {
        palette.accent
    }
}

fn apply_icon_choice(target: Option<&str>) -> AppIconFeedback {
    let result = match target {
        Some(name) => set_app_icon(Some(name)),
        None => reset_app_icon(),
    };
    match result {
        Ok(AppIconOutcome::Applied) => match target {
            Some(name) => AppIconFeedback::Notice(format!(
                "App icon switched to {}.",
                icon_display_label(name)
            )),
            None => AppIconFeedback::Notice("Restored the default app icon.".to_owned()),
        },
        Ok(AppIconOutcome::PendingConfirmation) => {
            AppIconFeedback::Notice("Confirm the app icon change in the system prompt.".to_owned())
        }
        Err(AppIconError::Unsupported) => AppIconFeedback::Error(
            "Alternate app icons are not supported on this platform.".to_owned(),
        ),
        Err(err) => AppIconFeedback::Error(err.to_string()),
    }
}

#[composable]
pub(super) fn AppIconSection(palette: CrangramPalette) {
    let state = rememberAppIconState().value();
    let feedback = rememberMutableStateOf(|| AppIconFeedback::None);
    let active_label = state
        .active
        .as_deref()
        .map(icon_display_label)
        .unwrap_or_else(|| "Default".to_owned());

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("app-icon-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let active_hdr = active_label.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "App Icon",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        format!("Active: {active_hdr}"),
                        Modifier::empty().test_tag("app-icon-active-label"),
                        text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                },
            );

            if !state.supported {
                Text(
                    "Alternate app icons are not supported on this platform.",
                    Modifier::empty().test_tag("app-icon-unsupported-note"),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
                return;
            }

            let available = state.available.clone();
            let active = state.active.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(8.0),
                move || {
                    let is_default = active.is_none();
                    AppIconChoiceChip(
                        "Default".to_owned(),
                        swatch_color(None, palette),
                        ChoiceSelection::from_selected(is_default),
                        "app-icon-option-default".to_owned(),
                        palette,
                        Callback::new(move || {
                            feedback.set(apply_icon_choice(None));
                        }),
                    );
                    for name in &available {
                        let key_name = name.clone();
                        let selected = active.as_deref() == Some(name.as_str());
                        let display = icon_display_label(name);
                        let tag = format!("app-icon-option-{}", icon_tag_slug(name));
                        let swatch = swatch_color(Some(name), palette);
                        let name_click = name.clone();
                        key(key_name, move || {
                            let name_for_cb = name_click.clone();
                            AppIconChoiceChip(
                                display.clone(),
                                swatch,
                                ChoiceSelection::from_selected(selected),
                                tag.clone(),
                                palette,
                                Callback::new(move || {
                                    feedback.set(apply_icon_choice(Some(&name_for_cb)));
                                }),
                            );
                        });
                    }
                },
            );

            if state.available.is_empty() {
                Text(
                    "Only the primary app icon is bundled on this device.",
                    Modifier::empty().test_tag("app-icon-empty-note"),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
            }

            match feedback.get() {
                AppIconFeedback::None => {}
                AppIconFeedback::Notice(msg) => {
                    Text(
                        msg,
                        Modifier::empty().test_tag("app-icon-feedback"),
                        text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                }
                AppIconFeedback::Error(err) => {
                    Text(
                        err,
                        Modifier::empty().test_tag("app-icon-error"),
                        text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                    );
                }
            }
        },
    );
}

#[composable]
fn AppIconChoiceChip(
    label: String,
    swatch: Color,
    selection: ChoiceSelection,
    tag: String,
    palette: CrangramPalette,
    on_select: Callback,
) {
    let selected = selection == ChoiceSelection::Selected;
    let bg = if selected {
        palette.accent_soft
    } else {
        palette.surface
    };
    let fg = if selected {
        palette.accent_text
    } else {
        palette.text_primary
    };
    Row(
        crate::glass::panel(Modifier::empty(), 14.0, bg)
            .clickable(move |_: Point| on_select.call())
            .semantics(move |cfg| cfg.selected = Some(selected))
            .padding_symmetric(10.0, 7.0)
            .test_tag(tag),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(16.0, 16.0)
                    .background(swatch)
                    .rounded_corners(5.0),
                BoxSpec::new(),
                || {},
            );
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, fg),
            );
        },
    );
}
