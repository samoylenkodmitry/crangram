//! Account-specific giveaway answers exist only in the open conversation.
use crangram_tl::{
    TlDeserialize,
    api::{enums::payments::GiveawayInfo, functions::payments::GetGiveawayInfo},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{AuthStage, ChatId, DirtySlices, GiveawayStatus as Status, MessageAttachment};

fn status(c: &mut TelegramClient, chat: ChatId, source: i64) -> Option<&mut Status> {
    if c.active_chat != Some(chat) || !matches!(chat, ChatId::Channel(_)) {
        return None;
    }
    let message = c
        .messages
        .get_mut(&chat.stable_key())?
        .iter_mut()
        .find(|m| m.id == source)?;
    if message.forwarded_from.is_some() || message.forwarded_from_chat.is_some() {
        return None;
    }
    let MessageAttachment::Giveaway { status, .. } = message.attachment.as_mut()? else {
        return None;
    };
    Some(status)
}

pub(super) enum Action {
    Status,
    ReviewGift,
}

#[derive(Clone, Copy)]
pub(crate) struct Request {
    chat: ChatId,
    source: i64,
    account: i64,
    review_sequence: Option<u64>,
}

fn current_account(c: &TelegramClient) -> Option<i64> {
    if matches!(c.auth_stage, AuthStage::Authorized) && c.app_lock.admits_content() {
        c.session.user_id
    } else {
        None
    }
}

pub(super) fn check(c: &mut TelegramClient, chat: ChatId, source: i64, action: Action) {
    let Some(account) = current_account(c) else {
        return;
    };
    let Some(msg_id) = i32::try_from(source).ok().filter(|id| *id > 0) else {
        return;
    };
    let review_sequence = match action {
        Action::Status => None,
        Action::ReviewGift if c.deep_link_preview.is_open() || c.deep_link_preview.busy => return,
        Action::ReviewGift => Some(c.deep_link_seq),
    };
    let Some(slot) = status(c, chat, source) else {
        return;
    };
    if *slot == Status::Checking || (review_sequence.is_some() && *slot != Status::PremiumWon) {
        return;
    }
    *slot = Status::Checking;
    c.bot_store.giveaways.insert(source);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    let request = Request {
        chat,
        source,
        account,
        review_sequence,
    };
    let Some(peer) = c.input_peer_for(chat) else {
        return finish(c, request, None);
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &GetGiveawayInfo { peer, msg_id },
        PendingRpc::Giveaway(request),
    )
    .is_err()
    {
        finish(c, request, None);
    }
}

fn answer(response: GiveawayInfo) -> String {
    match response {
        GiveawayInfo::GiveawayInfo(info) => {
            if info.preparing_results {
                "Telegram is preparing the results."
            } else if info.participating {
                "You are participating."
            } else if info.joined_too_early_date.is_some() {
                "You joined before this giveaway started."
            } else if info.admin_disallowed_chat_id.is_some() {
                "Admins of a participating chat cannot enter."
            } else if info.disallowed_country.is_some() {
                "Your phone number’s country is ineligible."
            } else {
                "You are not participating."
            }
        }
        .into(),
        GiveawayInfo::Results(info) => {
            if info.refunded {
                return "The organizer canceled this giveaway. Telegram refunded the payment."
                    .into();
            }
            if !info.winner {
                return "You did not win this giveaway.".into();
            }
            if let Some(amount) = info
                .stars_prize
                .and_then(|n| u64::try_from(n).ok())
                .filter(|n| *n > 0)
            {
                return format!("You won {}.", crate::invoice::stars_label(amount));
            }
            if info.gift_code_slug.is_some() {
                return "You won Telegram Premium. Check your Telegram service messages for the gift code.".into();
            }
            "You won this giveaway.".into()
        }
    }
}

pub(super) fn finish(c: &mut TelegramClient, request: Request, body: Option<&[u8]>) {
    let same_account = current_account(c) == Some(request.account);
    let Some(slot) = status(c, request.chat, request.source) else {
        return;
    };
    if *slot != Status::Checking {
        return;
    }

    // A fresh result supplies the code only when the winner asks to review it.
    let mut gift = None;
    *slot = if !same_account {
        Status::Idle
    } else if let Some(response) = body.and_then(|bytes| GiveawayInfo::from_bytes(bytes).ok()) {
        if let GiveawayInfo::Results(info) = &response
            && info.winner
            && !info.refunded
            && info.stars_prize.is_none()
            && let Some(link) = info
                .gift_code_slug
                .as_deref()
                .and_then(crate::deep_link::gift_code)
        {
            gift = Some(link);
            Status::PremiumWon
        } else {
            Status::Answer(answer(response))
        }
    } else {
        Status::Unavailable
    };
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    if let Some(link) = gift
        && request.review_sequence == Some(c.deep_link_seq)
        && !c.deep_link_preview.is_open()
        && !c.deep_link_preview.busy
    {
        super::deep_link_preview::open_extended_link(c, None, link);
    }
}

pub(super) fn leave(c: &mut TelegramClient) {
    if c.bot_store.giveaways.is_empty() {
        return;
    }
    c.pending_rpcs
        .retain(|_, req| !matches!(req, PendingRpc::Giveaway(..)));
    if let Some(chat) = c.active_chat
        && let Some(messages) = c.messages.get_mut(&chat.stable_key())
    {
        for message in messages {
            if c.bot_store.giveaways.contains(&message.id)
                && let Some(MessageAttachment::Giveaway { status, .. }) = &mut message.attachment
            {
                *status = Status::Idle;
            }
        }
    }
    c.bot_store.giveaways.clear();
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}
