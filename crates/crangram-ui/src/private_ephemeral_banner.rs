use crangram_client::{ChatId, EphemeralButtonAction, EphemeralPostItem};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable, key, local_uri_handler, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    inline_button_confirm::{InlineButtonConfirmDialog, PendingButtonConfirmation},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton},
};

#[composable]
pub(crate) fn PrivateBotResponsesBanner(
    chat: ChatId,
    posts: Vec<EphemeralPostItem>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if posts.is_empty() {
        return;
    }
    let pending_confirm = rememberMutableStateOf(|| None::<PendingButtonConfirmation>);
    let local_notice = rememberMutableStateOf(|| None::<String>);

    if let Some(pending) = pending_confirm.get() {
        let uri_handler = local_uri_handler().current();
        InlineButtonConfirmDialog(
            pending.clone(),
            palette,
            Callback::new(move || {
                match &pending {
                    PendingButtonConfirmation::ExternalUrl { url, .. } => {
                        if crangram_client::parse_telegram_link(url).is_some() {
                            vm.get().on_open_telegram_link(url.clone());
                        } else {
                            let _ = uri_handler.open_uri(url);
                        }
                    }
                    PendingButtonConfirmation::CopyText { text, .. } => {
                        clipboard_write_text(text);
                        local_notice.set(Some("Copied text to clipboard.".to_owned()));
                    }
                    PendingButtonConfirmation::BotCallback { .. } => {}
                }
                pending_confirm.set(None);
            }),
            Callback::new(move || pending_confirm.set(None)),
        );
    }

    let now_secs = cranpose_services::unix_time_secs() as i64;
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(10.0, 4.0)
            .test_tag("private-bot-responses-banner"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for item in posts.iter().cloned() {
                let post_id = item.id;
                let receiver = (item.receiver_id != 0).then_some(item.receiver_id);
                let expiry_label = item.expires_at_secs.map(|exp| {
                    let rem = (exp - now_secs).max(0);
                    format!("Expires in {rem}s")
                });
                key(post_id, move || {
                    let text = item.text.clone();
                    let buttons = item.buttons.clone();
                    let expiry = expiry_label.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .background(palette.surface_elevated)
                            .rounded_corners(12.0)
                            .padding_symmetric(10.0, 8.0)
                            .test_tag(format!("private-bot-response-{post_id}")),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                        move || {
                            let expiry_hdr = expiry.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    let badge = match expiry_hdr.as_deref() {
                                        Some(exp) => format!("Only visible to you · {exp}"),
                                        None => "Only visible to you".to_owned(),
                                    };
                                    Text(
                                        badge,
                                        Modifier::empty()
                                            .test_tag(format!("private-bot-badge-{post_id}")),
                                        text_style(
                                            11.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.accent_text,
                                        ),
                                    );
                                    PillButton(
                                        "Dismiss".to_owned(),
                                        palette.surface,
                                        palette.text_secondary,
                                        Modifier::empty()
                                            .test_tag(format!("private-bot-dismiss-{post_id}")),
                                        move || {
                                            vm.get().on_delete_temporary_ephemeral_post(
                                                chat, post_id, receiver,
                                            );
                                        },
                                    );
                                },
                            );
                            Text(
                                text.clone(),
                                Modifier::empty(),
                                text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                            );
                            if !buttons.is_empty() {
                                let row_buttons = buttons.clone();
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                                    move || {
                                        for (b_idx, btn) in row_buttons.iter().enumerate() {
                                            let label = btn.label.clone();
                                            let action = btn.action.clone();
                                            PillButton(
                                                label.clone(),
                                                palette.surface,
                                                palette.accent_text,
                                                Modifier::empty().test_tag(format!(
                                                    "private-bot-btn-{post_id}-{b_idx}"
                                                )),
                                                move || match &action {
                                                    EphemeralButtonAction::Url(url) => {
                                                        pending_confirm.set(Some(
                                                            PendingButtonConfirmation::ExternalUrl {
                                                                label: label.clone(),
                                                                url: url.clone(),
                                                            },
                                                        ));
                                                    }
                                                    EphemeralButtonAction::CopyText(copy) => {
                                                        pending_confirm.set(Some(
                                                            PendingButtonConfirmation::CopyText {
                                                                label: label.clone(),
                                                                text: copy.clone(),
                                                            },
                                                        ));
                                                    }
                                                    EphemeralButtonAction::Callback(data) => {
                                                        vm.get().on_invoke_ephemeral_callback(
                                                            chat,
                                                            post_id,
                                                            data.clone(),
                                                        );
                                                    }
                                                },
                                            );
                                        }
                                    },
                                );
                            }
                        },
                    );
                });
            }
            if let Some(notice) = local_notice.get() {
                Text(
                    notice,
                    Modifier::empty(),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
        },
    );
}
