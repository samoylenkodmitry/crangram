// Home-screen shortcut pinning (`cranpose_services::home_shortcut`, `L913`) and
// minimized multi-Mini-App switcher dock (`L911`).

use crangram_client::{ActiveMiniAppSession, mini_app_display_host};
use cranpose::{
    prelude::{
        Alignment, Column, ColumnSpec, LinearArrangement, Modifier, MutableState, Point, Row,
        RowSpec, Text, TextWithOptions, VerticalAlignment, composable, key, window_insets,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;
use cranpose_services::{
    HomeShortcutError, HomeShortcutOutcome, HomeShortcutRequest, home_shortcut_supported,
    pin_home_shortcut,
};

use crate::{
    icons::{IconKind, VectorIcon},
    presentation::MiniAppsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, single_line_options},
};

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ShortcutFeedback {
    None,
    Notice(String),
    Error(String),
}

fn shortcut_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "mini-app".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn pin_mini_app_shortcut(
    session: &ActiveMiniAppSession,
) -> (ShortcutFeedback, &'static str) {
    let host = mini_app_display_host(&session.url);
    let id = format!(
        "crangram-miniapp-{}-{}",
        session.bot_id,
        shortcut_slug(&session.title)
    );
    let label = if session.title.trim().is_empty() {
        session.bot_name.clone()
    } else {
        session.title.clone()
    };
    let req = HomeShortcutRequest::new(id, label.clone(), session.url.clone());
    match pin_home_shortcut(req) {
        Ok(HomeShortcutOutcome::Pinned) => (
            ShortcutFeedback::Notice(format!("Added \"{label}\" ({host}) to your home screen.")),
            "home_screen_added",
        ),
        Ok(HomeShortcutOutcome::PendingConfirmation) => (
            ShortcutFeedback::Notice(format!(
                "Confirm adding \"{label}\" ({host}) in the system prompt."
            )),
            "home_screen_added",
        ),
        Err(HomeShortcutError::Unsupported) => (
            ShortcutFeedback::Notice(format!(
                "Home-screen shortcuts are unavailable on this platform — open {host} in your browser to bookmark it."
            )),
            "home_screen_failed",
        ),
        Err(err) => (
            ShortcutFeedback::Error(err.to_string()),
            "home_screen_failed",
        ),
    }
}

#[composable]
pub(crate) fn MiniAppShortcutSection(
    session: ActiveMiniAppSession,
    feedback: MutableState<ShortcutFeedback>,
    palette: CrangramPalette,
) {
    let supported = home_shortcut_supported();
    let host = mini_app_display_host(&session.url);
    let identity = format!("{} · {host}", session.bot_name);
    let session_click = session;

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("mini-app-shortcut-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let click_target = session_click.clone();
            let id_label = identity.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let click_inner = click_target.clone();
                    PillButton(
                        if supported {
                            "Add to Home Screen"
                        } else {
                            "Home Shortcut (Unavailable)"
                        }
                        .to_owned(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().test_tag("mini-app-home-shortcut-btn"),
                        move || {
                            let (result, _) = pin_mini_app_shortcut(&click_inner);
                            feedback.set(result);
                        },
                    );
                    TextWithOptions(
                        id_label.clone(),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("mini-app-shortcut-identity"),
                        text_style(11.0, FontWeight::MEDIUM, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            match feedback.get() {
                ShortcutFeedback::None => {}
                ShortcutFeedback::Notice(msg) => {
                    Text(
                        msg,
                        Modifier::empty().test_tag("mini-app-shortcut-feedback"),
                        text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                }
                ShortcutFeedback::Error(err) => {
                    Text(
                        err,
                        Modifier::empty().test_tag("mini-app-shortcut-error"),
                        text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                    );
                }
            }
        },
    );
}

#[composable]
pub(crate) fn MiniAppSwitcherStrip(
    sessions: Vec<ActiveMiniAppSession>,
    vm: Handle<MiniAppsViewModel>,
    palette: CrangramPalette,
) {
    if sessions.is_empty() {
        return;
    }
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("mini-app-switcher-strip"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                format!("Minimized Mini Apps ({})", sessions.len()),
                Modifier::empty(),
                text_style(11.5, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            let list = sessions.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for (idx, item) in list.iter().enumerate() {
                        let key_id = (item.bot_id, item.url.clone());
                        let label = item.title.clone();
                        key(key_id, move || {
                            MiniAppDockChip(idx, label.clone(), "mini-app-switch", vm, palette);
                        });
                    }
                },
            );
        },
    );
}

#[composable]
pub(crate) fn MinimizedMiniAppsTray(
    sessions: Vec<ActiveMiniAppSession>,
    vm: Handle<MiniAppsViewModel>,
    palette: CrangramPalette,
) {
    if sessions.is_empty() {
        return;
    }
    let insets = window_insets().safe_area;
    Row(
        crate::glass::floating_bar(
            Modifier::empty()
                .align(Alignment::BOTTOM_CENTER)
                .padding_each(12.0, 0.0, 12.0, insets.bottom + 14.0),
            palette,
        )
        .padding_symmetric(10.0, 6.0)
        .test_tag("mini-app-minimized-tray"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            for (idx, item) in sessions.iter().enumerate() {
                let key_id = (item.bot_id, item.url.clone());
                let label = item.title.clone();
                key(key_id, move || {
                    MiniAppDockChip(idx, label.clone(), "mini-app-minimized", vm, palette);
                });
            }
        },
    );
}

#[composable]
fn MiniAppDockChip(
    index: usize,
    title: String,
    tag_prefix: &'static str,
    vm: Handle<MiniAppsViewModel>,
    palette: CrangramPalette,
) {
    Row(
        crate::glass::panel(Modifier::empty(), 14.0, palette.accent_soft)
            .padding_symmetric(8.0, 5.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                title.clone(),
                Modifier::empty()
                    .clickable(move |_: Point| vm.get().on_restore_minimized(index))
                    .test_tag(format!("{tag_prefix}-chip-{index}")),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                single_line_options(),
            );
            Row(
                Modifier::empty()
                    .clickable(move |_: Point| vm.get().on_dismiss_minimized(index))
                    .padding(2.0)
                    .content_description(format!("Dismiss {title}"))
                    .test_tag(format!("{tag_prefix}-dismiss-{index}")),
                RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Close, palette.accent_text, 12.0);
                },
            );
        },
    );
}
