//! Telegram Premium gift checks and one-time confirmation.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, sync, tracked_rpc};
use crate::{
    ChatId, DeepLinkPreview, DeepLinkPreviewState, DirtySlices,
    deep_link_preview::{GiftDecision, GiftOffer, GiftRecipient, GiftStage},
    updates::{extract_chat_record, extract_user_record, peer_to_chat_id},
};

pub(super) fn unavailable(c: &mut TelegramClient, seq: u64) {
    show_error(c, seq, "Telegram could not verify this gift code.");
}

pub(super) fn checked(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if c.deep_link_seq != seq {
        return;
    }
    let Some(gift) = types::payments::CheckedGiftCode::from_bytes(body)
        .ok()
        .filter(|g| g.days > 0)
    else {
        unavailable(c, seq);
        return;
    };
    let Some(account) = c.session.user_id else {
        unavailable(c, seq);
        return;
    };
    let stage = if gift.used_date.is_some() {
        c.checked_gift = None;
        GiftStage::Used
    } else {
        GiftStage::Ready(GiftOffer {
            account,
            sequence: seq,
        })
    };
    let name = |id| {
        gift.users
            .iter()
            .filter_map(|user| extract_user_record(user, gift.date))
            .find(|user| user.id == id)
            .map(|user| user.display_name())
    };
    let sender = gift
        .from_id
        .as_ref()
        .map(peer_to_chat_id)
        .and_then(|peer| match peer {
            ChatId::User(id) => name(id),
            ChatId::Group(id) | ChatId::Channel(id) => gift
                .chats
                .iter()
                .filter_map(extract_chat_record)
                .find(|room| room.id == id && room.is_channel == matches!(peer, ChatId::Channel(_)))
                .map(|room| room.title),
            ChatId::Secret(_) => None,
        });
    let recipient = match gift.to_id {
        None => GiftRecipient::Unspecified,
        Some(id) if Some(id) == c.session.user_id => GiftRecipient::CurrentAccount,
        Some(id) => GiftRecipient::Other(name(id)),
    };
    c.deep_link_preview.loading = false;
    c.deep_link_preview.preview = Some(DeepLinkPreview::GiftCode {
        days: gift.days,
        sender,
        recipient,
        account_name: c
            .users
            .get(&account)
            .map(crate::updates::UserRecord::display_name)
            .or_else(|| name(account)),
        stage,
        giveaway: gift.via_giveaway,
    });
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(super) fn decide(c: &mut TelegramClient, offer: GiftOffer, decision: GiftDecision) {
    if c.session.user_id != Some(offer.account) || c.deep_link_seq != offer.sequence {
        return;
    }
    let Some(DeepLinkPreview::GiftCode { stage, .. }) = c.deep_link_preview.preview.as_mut() else {
        return;
    };
    // Each step has a new identity, including when the user returns to review.
    let seq = c.deep_link_seq.wrapping_add(1);
    let next = GiftOffer {
        sequence: seq,
        ..offer
    };
    *stage = match (*stage, decision) {
        (GiftStage::Ready(displayed), GiftDecision::Review) if displayed == offer => {
            GiftStage::Confirm(next)
        }
        (GiftStage::Confirm(displayed), GiftDecision::Cancel) if displayed == offer => {
            GiftStage::Ready(next)
        }
        (GiftStage::Confirm(displayed), GiftDecision::Redeem) if displayed == offer => {
            let Some(code) = c.checked_gift.take() else {
                return;
            };
            let request = functions::payments::ApplyGiftCode { slug: code.0 };
            if tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &request,
                PendingRpc::ApplyGiftCode { seq },
            )
            .is_err()
            {
                uncertain(c, offer.sequence);
                return;
            }
            c.deep_link_preview.busy = true;
            GiftStage::Redeeming
        }
        _ => return,
    };
    c.deep_link_seq = seq;
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(super) fn applied(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        uncertain(c, seq);
        return;
    };
    // Dismissing a sheet does not cancel an accepted change to the account.
    sync::process_updates(c, updates, now_ms);
    if c.deep_link_seq == seq
        && let Some(DeepLinkPreview::GiftCode { stage, .. }) = c.deep_link_preview.preview.as_mut()
    {
        *stage = GiftStage::Redeemed;
        c.deep_link_preview.busy = false;
        c.mark_dirty_slices(DirtySlices::DEEP_LINK);
    }
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64, error: &str) {
    let message = match error {
        "GIFT_SLUG_EXPIRED" => "This gift code has expired.",
        "GIFT_SLUG_INVALID" => "This gift code is invalid.",
        _ if error.starts_with("PREMIUM_SUB_ACTIVE_UNTIL_") => {
            "You already have Premium. Try again after your subscription ends."
        }
        _ => return uncertain(c, seq),
    };
    show_error(c, seq, message);
}

pub(super) fn uncertain(c: &mut TelegramClient, seq: u64) {
    show_error(c, seq, "Reopen the gift link to check its status.");
}

fn show_error(c: &mut TelegramClient, seq: u64, message: &str) {
    if c.deep_link_seq != seq {
        return;
    }
    c.checked_gift = None;
    c.deep_link_preview = DeepLinkPreviewState {
        error: Some(message.to_owned()),
        ..Default::default()
    };
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}
