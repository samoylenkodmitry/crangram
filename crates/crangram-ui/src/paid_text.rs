//! A single review covers one recipient, a specific draft and a Stars maximum.
use crangram_client::PrivateTextState;
use cranpose::{
    prelude::{
        Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier, Row, RowSpec, Text,
        TextFieldState, composable, key, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    payment_receipt::InvoiceDialog,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField},
};

#[composable]
pub(crate) fn PaidMessageReview(
    recipient: String,
    amount: String,
    body: String,
    palette: CrangramPalette,
    dismiss: Callback,
    confirm: Callback,
) {
    PaidDeliveryReview(recipient, amount, body, None, palette, dismiss, confirm);
}

#[composable]
pub(crate) fn PaidDeliveryReview(
    recipient: String,
    amount: String,
    body: String,
    schedule: Option<crangram_client::ScheduleDate>,
    palette: CrangramPalette,
    dismiss: Callback,
    confirm: Callback,
) {
    let (title, details, action) = match schedule {
        Some(date) => (
            format!("Schedule delivery to {recipient} for {amount}?"),
            format!("{}\n{body}", crate::schedule_picker::schedule_label(date)),
            format!("Pay {amount} and schedule"),
        ),
        None => (
            format!("Send to {recipient} for {amount}?"),
            body,
            format!("Pay {amount} and send"),
        ),
    };
    InvoiceDialog("paid-text-review", palette, dismiss.clone(), move || {
        Text(
            title.clone(),
            Modifier::empty(),
            text_style(17.0, FontWeight::BOLD, palette.text_primary),
        );
        Text(
            details.clone(),
            Modifier::empty().test_tag("paid-text-body"),
            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
        );
        let pay = confirm.clone();
        PillButton(
            action.clone(),
            palette.accent,
            palette.text_on_accent,
            Modifier::empty()
                .fill_max_width()
                .test_tag("paid-text-confirm"),
            move || pay.call(),
        );
        let cancel = dismiss.clone();
        PillButton(
            "Cancel".into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("paid-text-cancel"),
            move || cancel.call(),
        );
    });
}

#[composable]
pub(crate) fn PrivateTextBar(
    draft: TextFieldState,
    recipient: &str,
    state: PrivateTextState,
    bottom: f32,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let review = key(state.quote.map(|q| q.revision), || {
        rememberMutableStateOf(|| None::<String>)
    });
    let submitted = rememberMutableStateOf(|| None::<(i64, String)>);
    LaunchedEffect(state.delivered, async move |_| {
        if let Some((revision, text)) = submitted.get()
            && Some(revision) == state.delivered
        {
            if draft.text() == text {
                draft.set_text("");
            }
            submitted.set(None);
        }
    });
    if let (Some(quote), Some(body)) = (state.quote, review.get()) {
        PaidMessageReview(
            recipient.into(),
            quote.amount(),
            body,
            palette,
            Callback::new(move || review.set(None)),
            Callback::new(move || {
                if let Some(text) = review.get() {
                    review.set(None);
                    if draft.text() == text && vm.get().on_confirm_private_text(quote, &text) {
                        submitted.set(Some((quote.revision, text)));
                    }
                }
            }),
        );
    }
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_each(12.0, 6.0, 12.0, bottom + 6.0)
            .test_tag("contact-policy"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    if let Some(quote) = state.quote {
                        VectorIconButtonWithModifier(
                            IconKind::Attach,
                            IconButtonSpec::round(palette.surface, palette.accent_text, 44.0),
                            Modifier::empty().test_tag("private-media-attach"),
                            move || vm.get().on_open_album_composer(quote.recipient),
                        );
                    }
                    StyledTextField(
                        draft,
                        InputFieldSpec::single_line("Message…"),
                        Modifier::empty().weight(1.0).test_tag("private-text-input"),
                        palette,
                    );
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    if let Some(q) = state.quote {
                        PillButtonEnabled(
                            format!("Review · {}", q.amount()),
                            palette.accent,
                            palette.text_on_accent,
                            !draft.text().trim().is_empty(),
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("private-text-review"),
                            move || review.set(Some(draft.text())),
                        );
                        PillButton(
                            "Check again".into(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("contact-policy-retry"),
                            move || vm.get().on_refresh_contact_policy(),
                        );
                    } else {
                        Text(
                            "Sending…",
                            Modifier::empty(),
                            text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
pub(crate) fn ForwardReview(services: Handle<crate::data::AppServices>, palette: CrangramPalette) {
    use cranpose_coroflow::{StateFlowCollect, viewModel};
    let vm = viewModel((), move |scope| {
        crate::presentation::ForwardPaymentViewModel::new(scope, &services.get())
    });
    let Some(view) = vm.get().state().collectAsStateWithLifecycle().get() else {
        return;
    };
    let id = view.id;
    let recipients = view
        .recipients
        .iter()
        .map(crangram_client::ForwardDestination::label)
        .collect::<Vec<_>>()
        .join("\n");
    let count = view.message_count;
    let noun = if count == 1 { "message" } else { "messages" };
    let comment = if view.comment.is_empty() {
        String::new()
    } else {
        format!("\nPlus one comment per chat\n{}", view.comment)
    };
    let title = match view.recipients.as_slice() {
        [one] => one.name.clone(),
        many => format!("{} chats", many.len()),
    };
    PaidMessageReview(
        title,
        view.amount(),
        format!(
            "{count} {noun} from {}{comment}\n\n{recipients}",
            view.source
        ),
        palette,
        Callback::new(move || vm.get().on_cancel(id)),
        Callback::new(move || vm.get().on_confirm(id)),
    );
}
