//! A lost receipt leaves delivery uncertain until Telegram supplies the message ID.
use crangram_client::{ChatId, DeliveryState, LocalDocument, MessageRecovery};
use cranpose::{
    prelude::{Modifier, Text, composable, rememberMutableStateOf},
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

#[composable]
pub(super) fn UnconfirmedMessage(
    chat: ChatId,
    random_id: i64,
    delivery: DeliveryState,
    local_document: Option<LocalDocument>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let connected = vm
        .get()
        .connection()
        .collectAsStateWithLifecycle()
        .get()
        .can_submit_message();
    let writable = state.active_chat == Some(chat)
        && state.messages.forum_manage.posting_restriction.is_none()
        && state.dialog.is_none_or(|d| d.can_post);
    let paused = delivery == DeliveryState::UploadPaused;
    let missing = local_document == Some(LocalDocument::Missing);
    let confirmation = rememberMutableStateOf(|| false);
    let confirming = confirmation.get();
    Text(
        match (paused, confirming) {
            (true, true) => "Discard this upload and remove the local copy?",
            (true, false) => "Upload interrupted",
            (false, true) => "Remove the local copy? Telegram may still deliver this message.",
            (false, false) => "Delivery unconfirmed",
        },
        Modifier::empty(),
        text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
    );
    if !confirming && (missing || !connected || !writable) {
        Text(
            if missing && paused {
                "Attach the original file again."
            } else if missing {
                "Telegram may still deliver this file."
            } else if !writable {
                "You cannot send messages here."
            } else {
                "Reconnect to retry."
            },
            Modifier::empty(),
            text_style(12.0, FontWeight::NORMAL, palette.text_primary),
        );
    }
    FlowRow(
        Modifier::empty(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(4.0),
        move || {
            if confirming {
                PillButton(
                    "Cancel".into(),
                    palette.sidebar_bg,
                    palette.text_primary,
                    Modifier::empty().test_tag("keep-message"),
                    move || confirmation.set(false),
                );
                PillButton(
                    "Remove".into(),
                    palette.sidebar_bg,
                    palette.danger_red,
                    Modifier::empty().test_tag("remove-local-message"),
                    move || {
                        vm.get()
                            .on_recover_message(chat, random_id, MessageRecovery::Dismiss);
                    },
                );
            } else {
                PillButtonEnabled(
                    if paused { "Resume upload" } else { "Retry" }.into(),
                    palette.sidebar_bg,
                    palette.text_primary,
                    connected && writable && !missing,
                    Modifier::empty().test_tag("retry-message"),
                    move || {
                        vm.get()
                            .on_recover_message(chat, random_id, MessageRecovery::Retry);
                    },
                );
                PillButton(
                    "Dismiss".into(),
                    palette.sidebar_bg,
                    palette.text_primary,
                    Modifier::empty().test_tag("dismiss-message"),
                    move || confirmation.set(true),
                );
            }
        },
    );
}
