//! Read-only receipt details, separate from checkout and bot callbacks.
use crangram_client::{ChatId, PaymentReceipt, ReceiptStatus};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, Text, composable, remember,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    list_actions::ActionDialog,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, glass_modal_modifier},
};

#[composable]
pub(crate) fn ReceiptDialog(chat: ChatId, vm: Handle<ChatViewModel>, palette: CrangramPalette) {
    let bots = vm.get().bot_chat().collectAsStateWithLifecycle();
    let Some(receipt) =
        bots.read(|state| state.receipt.as_ref().filter(|r| r.chat == chat).cloned())
    else {
        return;
    };
    InvoiceDialog(
        "payment-receipt",
        palette,
        Callback::new(move || vm.get().on_close_receipt()),
        move || ReceiptContent(&receipt, vm, palette),
    );
}

#[composable]
pub(crate) fn InvoiceDialog(
    tag: &'static str,
    palette: CrangramPalette,
    dismiss: Callback,
    content: impl Fn() + Clone + 'static,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|state| *state);
    ActionDialog(dismiss, move |place| {
        let body = content.clone();
        Column(
            glass_modal_modifier(
                place.padding(16.0).width_in(0.0, 360.0).test_tag(tag),
                20.0,
                palette,
            )
            .padding(16.0)
            .vertical_scroll(scroll, false),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            body,
        );
    });
}

#[composable]
fn ReceiptContent(receipt: &PaymentReceipt, vm: Handle<ChatViewModel>, palette: CrangramPalette) {
    let chat = receipt.chat;
    let source = receipt.source;
    let message = receipt.message_id;
    let heading = if matches!(&receipt.status, ReceiptStatus::Ready(details) if details.test) {
        "Test receipt"
    } else {
        "Payment receipt"
    };
    Text(
        heading,
        Modifier::empty(),
        text_style(18.0, FontWeight::BOLD, palette.text_primary),
    );
    let detail = |text: String| {
        Text(
            text,
            Modifier::empty(),
            text_style(15.0, FontWeight::NORMAL, palette.text_primary),
        );
    };
    match &receipt.status {
        ReceiptStatus::Loading => detail("Loading receipt…".into()),
        ReceiptStatus::Unavailable => {
            detail("Receipt details unavailable".into());
            PillButton(
                "Retry".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().fill_max_width().test_tag("receipt-retry"),
                move || vm.get().on_open_receipt(chat, source),
            );
        }
        ReceiptStatus::Ready(data) => {
            detail(data.title.clone());
            detail(crate::schedule_picker::delivery_label(data.date));
            if let Some(shipping) = &data.shipping {
                detail(format!("Shipping · {shipping}"));
            }
            if let Some(tip) = &data.tip {
                detail(format!("Tip · {tip}"));
            }
            detail(format!("Total · {}", data.total));
            if let Some(id) = &data.transaction_id {
                detail(format!("Transaction · {id}"));
            }
            if let Some(seller) = &data.seller {
                let bot_id = seller.bot_id;
                let command = if data.transaction_id.is_some() {
                    "/paysupport"
                } else {
                    "/support"
                };
                detail(format!(
                    "For refunds or payment help, send {command} to {}.",
                    seller.name
                ));
                PillButton(
                    "Contact seller".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("receipt-seller"),
                    move || vm.get().on_contact_seller(bot_id),
                );
            }
        }
    }
    PillButton(
        "View message".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("receipt-message"),
        move || {
            vm.get().on_close_receipt();
            vm.get().on_jump_to_message(chat, message);
        },
    );
    PillButton(
        "Close".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty().fill_max_width().test_tag("receipt-close"),
        move || vm.get().on_close_receipt(),
    );
}
