use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable,
    },
    text::FontWeight,
};

use crate::{
    list_actions::ActionDialog,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, glass_modal_modifier},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PendingButtonConfirmation {
    ExternalUrl {
        label: String,
        url: String,
    },
    CopyText {
        label: String,
        text: String,
    },
    BotCallback {
        label: String,
        summary: String,
        requires_password: bool,
    },
}

fn url_host_hint(url: &str) -> String {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("tg://"))
        .unwrap_or(trimmed);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    host.to_owned()
}

#[composable]
pub(crate) fn InlineButtonConfirmDialog(
    pending: PendingButtonConfirmation,
    palette: CrangramPalette,
    on_confirm: Callback,
    on_cancel: Callback,
) {
    let cancel_outer = on_cancel.clone();
    ActionDialog(on_cancel, move |place| {
        let pending = pending.clone();
        let confirm = on_confirm.clone();
        let cancel = cancel_outer.clone();

        let (title, detail, destination, accept_label) = match &pending {
            PendingButtonConfirmation::ExternalUrl { label, url } => {
                let host = url_host_hint(url);
                (
                    format!("Open Link · {label}"),
                    format!(
                        "This interactive button opens {host}. Confirm the destination before leaving the chat:"
                    ),
                    url.clone(),
                    "Open Link",
                )
            }
            PendingButtonConfirmation::CopyText { label, text } => (
                format!("Copy Text · {label}"),
                "This interactive button copies the following text to your clipboard:".to_owned(),
                text.clone(),
                "Copy Text",
            ),
            PendingButtonConfirmation::BotCallback {
                label,
                summary,
                requires_password,
            } => (
                format!("Confirm Bot Action · {label}"),
                if *requires_password {
                    "This bot callback requests protected confirmation before executing:".to_owned()
                } else {
                    "This interactive button sends a callback payload to the bot:".to_owned()
                },
                summary.clone(),
                "Run Callback",
            ),
        };

        Column(
            glass_modal_modifier(
                place
                    .padding(14.0)
                    .width_in(280.0, 400.0)
                    .test_tag("inline-btn-confirm-dialog"),
                20.0,
                palette,
            )
            .keep_taps()
            .padding(16.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                Text(
                    title.clone(),
                    Modifier::empty(),
                    text_style(16.0, FontWeight::BOLD, palette.text_primary),
                );
                Text(
                    detail.clone(),
                    Modifier::empty(),
                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                );
                Text(
                    destination.clone(),
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface)
                        .rounded_corners(10.0)
                        .padding(10.0)
                        .test_tag("inline-btn-confirm-destination"),
                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                );
                let confirm_btn = confirm.clone();
                let cancel_btn = cancel.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let c = cancel_btn.clone();
                        PillButton(
                            "Cancel".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("inline-btn-confirm-cancel"),
                            move || c.call(),
                        );
                        let ok = confirm_btn.clone();
                        PillButton(
                            accept_label.to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("inline-btn-confirm-accept"),
                            move || ok.call(),
                        );
                    },
                );
            },
        );
    });
}
