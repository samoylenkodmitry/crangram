//! A checked channel invite carries its own Stars form. A current subscriber
//! rejoins through the ordinary invite without ever submitting that form.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::payments, types},
};

use super::{
    PendingRpc, TelegramClient, checkout, social, stars_balance, stars_history, tracked_rpc,
};
use crate::{
    AuthStage, DeepLinkPreview, DirtySlices, StarPayment, StarsPage,
    deep_link_preview::{InviteAccess, SubscriptionDecision, SubscriptionOffer},
};

pub(super) fn check(c: &mut TelegramClient, invite: &types::ChatInvite) -> InviteAccess {
    let Some(price) = &invite.subscription_pricing else {
        return if invite.subscription_form_id.is_some() || invite.can_refulfill_subscription {
            InviteAccess::Unavailable
        } else {
            InviteAccess::Free
        };
    };
    if !invite.channel || !invite.broadcast || invite.megagroup || invite.request_needed {
        return InviteAccess::Unavailable;
    }
    if invite.can_refulfill_subscription {
        return InviteAccess::Rejoin;
    }
    let (Some(account), Some(form), Some(amount), Ok(period)) = (
        c.session.user_id,
        invite.subscription_form_id,
        u64::try_from(price.amount)
            .ok()
            .and_then(std::num::NonZeroU64::new),
        u64::try_from(price.period),
    ) else {
        return InviteAccess::Unavailable;
    };
    if period == 0 || form == 0 || invite.fake || invite.scam {
        return InviteAccess::Unavailable;
    }
    c.checked_invite_form = Some(form);
    InviteAccess::Subscription(SubscriptionOffer {
        account,
        sequence: c.deep_link_seq,
        amount,
        period: std::time::Duration::from_secs(period),
        reviewing: false,
    })
}

pub(super) fn decide(
    c: &mut TelegramClient,
    offer: SubscriptionOffer,
    decision: SubscriptionDecision,
) {
    if c.deep_link_seq != offer.sequence
        || c.session.user_id != Some(offer.account)
        || !matches!(c.auth_stage, AuthStage::Authorized)
        || !c.app_lock.admits_content()
        || c.deep_link_preview.busy
    {
        return;
    }
    let Some(DeepLinkPreview::PrivateInvite { access, hash, .. }) =
        c.deep_link_preview.preview.as_mut()
    else {
        return;
    };
    if *access != InviteAccess::Subscription(offer) {
        return;
    }
    let seq = c.deep_link_seq.wrapping_add(1);
    match (offer.reviewing, decision) {
        (false, SubscriptionDecision::Review) | (true, SubscriptionDecision::Cancel) => {
            *access = InviteAccess::Subscription(SubscriptionOffer {
                sequence: seq,
                reviewing: !offer.reviewing,
                ..offer
            });
        }
        (true, SubscriptionDecision::Subscribe) => {
            let Some(form_id) = c.checked_invite_form.take() else {
                return;
            };
            let invoice = enums::InputInvoice::ChatInviteSubscription(
                types::InputInvoiceChatInviteSubscription { hash: hash.clone() },
            );
            if !c.link.is_ready()
                || c.pending_rpcs
                    .values()
                    .any(|p| matches!(p, PendingRpc::InvitePayment { .. }))
                || tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &payments::SendStarsForm { form_id, invoice },
                    PendingRpc::InvitePayment {
                        seq,
                        account: offer.account,
                    },
                )
                .is_err()
            {
                return failed(c, offer.sequence, "");
            }
            *access = InviteAccess::Submitting;
            c.deep_link_preview.busy = true;
        }
        _ => return,
    }
    c.deep_link_preview.error = None;
    c.deep_link_seq = seq;
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, account: i64, body: &[u8], now_ms: u64) {
    if c.session.user_id != Some(account) {
        return;
    }
    let Ok(result) = types::payments::PaymentResult::from_bytes(body) else {
        return failed(c, seq, "");
    };
    social::invite_joined(c, seq, result.updates, now_ms);
    stars_balance::load(c);
    stars_history::subscriptions(c, StarsPage::Latest);
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64, error: &str) {
    if seq != c.deep_link_seq {
        return;
    }
    let Some(DeepLinkPreview::PrivateInvite { access, .. }) = c.deep_link_preview.preview.as_mut()
    else {
        return;
    };
    let text = match checkout::stars::rejection(error) {
        StarPayment::LowBalance => "You need more Stars. Reopen the invite after topping up.",
        StarPayment::RefreshRequired => {
            "Reopen the invite to check the current subscription price."
        }
        _ => {
            "Telegram did not confirm this subscription. Check Stars subscriptions before paying again."
        }
    };
    *access = InviteAccess::Unavailable;
    c.checked_invite_form = None;
    c.deep_link_preview.busy = false;
    c.deep_link_preview.error = Some(text.into());
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(super) fn disconnect(c: &mut TelegramClient) {
    if let Some(DeepLinkPreview::PrivateInvite { access, .. }) =
        c.deep_link_preview.preview.as_ref()
    {
        match access {
            InviteAccess::Subscription(_) => failed(c, c.deep_link_seq, "FORM_EXPIRED"),
            InviteAccess::Submitting => failed(c, c.deep_link_seq, ""),
            _ => {}
        }
    }
}
