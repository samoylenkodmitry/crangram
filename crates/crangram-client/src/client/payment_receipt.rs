//! Telegram receipts for paid invoices. The client exposes no payment operation.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{
    ChatId, DirtySlices, InlineButtonAction, PaymentReceipt, ReceiptDetails, ReceiptStatus, invoice,
};

pub(super) fn close(c: &mut TelegramClient) {
    if c.bot_store.receipt.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

fn receipt_id(c: &TelegramClient, chat: ChatId, source: i64) -> Option<i32> {
    let kb = c
        .bot_store
        .inline_keyboards
        .get(&(chat.stable_key(), source))?;
    kb.rows
        .iter()
        .flatten()
        .find_map(|button| match button.action {
            InlineButtonAction::Receipt(id) if id > 0 => i32::try_from(id).ok(),
            _ => None,
        })
}

pub(super) fn open(c: &mut TelegramClient, chat: ChatId, source: i64) {
    if c.active_chat != Some(chat)
        || chat.is_secret()
        || c.bot_store
            .receipt
            .as_ref()
            .is_some_and(|r| r.source == source && r.status == ReceiptStatus::Loading)
    {
        return;
    }
    let Some(msg_id) = receipt_id(c, chat, source) else {
        return;
    };
    super::checkout::dismiss(c);
    c.bot_store.receipt_seq = c.bot_store.receipt_seq.wrapping_add(1);
    let seq = c.bot_store.receipt_seq;
    c.bot_store.receipt = Some(PaymentReceipt {
        chat,
        source,
        message_id: i64::from(msg_id),
        status: ReceiptStatus::Loading,
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    let Some(peer) = c.input_peer_for(chat) else {
        return failed(c, seq);
    };
    let request = functions::payments::GetPaymentReceipt { peer, msg_id };
    if !c.link.is_ready()
        || tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &request,
            PendingRpc::PaymentReceipt(seq),
        )
        .is_err()
    {
        failed(c, seq);
    }
}

fn finish(c: &mut TelegramClient, seq: u64, status: ReceiptStatus) {
    if seq == c.bot_store.receipt_seq
        && let Some(receipt) = c.bot_store.receipt.as_mut()
        && c.active_chat == Some(receipt.chat)
        && receipt.status == ReceiptStatus::Loading
    {
        receipt.status = status;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64) {
    finish(c, seq, ReceiptStatus::Unavailable);
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.bot_store.receipt_seq
        || !c
            .bot_store
            .receipt
            .as_ref()
            .is_some_and(|r| c.active_chat == Some(r.chat) && r.status == ReceiptStatus::Loading)
    {
        return;
    }
    let result = decode(c, body).map_or(ReceiptStatus::Unavailable, ReceiptStatus::Ready);
    finish(c, seq, result);
}

fn merchant(
    c: &mut TelegramClient,
    bot_id: i64,
    users: &[enums::User],
) -> Option<crate::ReceiptSeller> {
    let seller=users.iter().find(|user| matches!(user,enums::User::User(u)
        if u.id==bot_id && u.id>0 && u.bot && !u.deleted && !u.min && !u.fake && !u.scam && u.access_hash.is_some_and(|hash| hash!=0)))?;
    super::sync::ingest_users_chats(c, std::slice::from_ref(seller), &[]);
    Some(crate::ReceiptSeller {
        bot_id,
        name: super::sync::display_name_for_peer(c, ChatId::User(bot_id)),
    })
}

fn decode(c: &mut TelegramClient, body: &[u8]) -> Option<ReceiptDetails> {
    use enums::payments::PaymentReceipt as Response;
    match Response::from_bytes(body).ok()? {
        Response::Stars(r) if r.currency == "XTR" && r.invoice.currency == r.currency => {
            Some(ReceiptDetails {
                title: r.title,
                date: r.date,
                test: r.invoice.test,
                total: invoice::price(&r.currency, r.total_amount)?,
                transaction_id: Some(r.transaction_id),
                shipping: None,
                tip: None,
                seller: merchant(c, r.bot_id, &r.users),
            })
        }
        Response::PaymentReceipt(r) if r.currency == r.invoice.currency && r.currency != "XTR" => {
            let r = *r;
            Some(ReceiptDetails {
                title: r.title,
                date: r.date,
                test: r.invoice.test,
                total: invoice::price(&r.currency, r.total_amount)?,
                transaction_id: None,
                shipping: r.shipping.map(|delivery| delivery.title),
                tip: match r.tip_amount {
                    Some(amount) if amount != 0 => Some(invoice::price(&r.currency, amount)?),
                    _ => None,
                },
                seller: merchant(c, r.bot_id, &r.users),
            })
        }
        _ => None,
    }
}
