//! Confirm one change to the current account's existing Stars subscription.
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::payments, types},
};

use super::{PendingRpc, TelegramClient, random_i64, stars_history, sync, tracked_rpc};
use crate::{
    AuthStage, DirtySlices, SearchPhase, StarsPage, SubscriptionAction as Action,
    SubscriptionIntent as Intent, SubscriptionPhase as Phase, SubscriptionReview as Review,
};

fn publish(c: &mut TelegramClient, next: Option<Review>) {
    c.self_extended_profile.subscription_review = next;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn valid(c: &TelegramClient, review: &Review) -> bool {
    let list = &c.self_extended_profile.stars_subscriptions;
    matches!(c.auth_stage, AuthStage::Authorized)
        && c.app_lock.admits_content()
        && list.phase == SearchPhase::Ready
        && list
            .entries
            .iter()
            .any(|r| r.id == review.id && r.revision == review.revision && r.allows(review.action))
}

pub(super) fn sending(c: &TelegramClient) -> bool {
    c.self_extended_profile
        .subscription_review
        .as_ref()
        .is_some_and(|r| r.phase == Phase::Sending)
}

pub(super) fn dispatch(c: &mut TelegramClient, intent: Intent) {
    match intent {
        Intent::Review {
            id,
            revision,
            action,
        } => {
            let review = Review {
                id,
                revision,
                action,
                phase: Phase::Review,
                key: random_i64(),
            };
            if c.self_extended_profile.subscription_review.is_none() && valid(c, &review) {
                publish(c, Some(review));
            }
        }
        Intent::Cancel(key) => {
            if c.self_extended_profile
                .subscription_review
                .as_ref()
                .is_some_and(|r| r.key == key && r.phase == Phase::Review)
            {
                publish(c, None);
            }
        }
        Intent::Confirm(key) => {
            confirm(c, key);
        }
    }
}

fn confirm(c: &mut TelegramClient, key: i64) {
    let Some(review) = c.self_extended_profile.subscription_review.as_ref() else {
        return;
    };
    if review.key != key || review.phase != Phase::Review {
        return;
    }
    if !valid(c, review) {
        return publish(c, None);
    }
    let action = review.action;
    let subscription_id = review.id.clone();
    let peer = enums::InputPeer::Self_(types::InputPeerSelf);
    let pending = PendingRpc::SubscriptionChange(key);
    let sent = c.link.is_ready()
        && match action {
            Action::Stop | Action::Resume => tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &payments::ChangeStarsSubscription {
                    peer,
                    subscription_id,
                    canceled: Some(action == Action::Stop),
                },
                pending,
            ),
            Action::Rejoin => tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &payments::FulfillStarsSubscription {
                    peer,
                    subscription_id,
                },
                pending,
            ),
        }
        .is_ok();
    if let Some(review) = c.self_extended_profile.subscription_review.as_mut() {
        review.phase = if sent {
            Phase::Sending
        } else {
            Phase::Unconfirmed
        };
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn finish(c: &mut TelegramClient, key: i64, body: Option<&[u8]>) {
    let Some(review) = c.self_extended_profile.subscription_review.as_mut() else {
        return;
    };
    if review.key != key || review.phase != Phase::Sending {
        return;
    }
    if !body.is_some_and(|bytes| matches!(bool::from_bytes(bytes), Ok(true))) {
        review.phase = Phase::Unconfirmed;
        c.self_extended_profile.stars_subscriptions.next_offset = None;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let rejoined = review.action == Action::Rejoin;
    publish(c, None);
    stars_history::subscriptions(c, StarsPage::Latest);
    if rejoined {
        sync::request_initial_sync(c);
    }
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    if let Some(review) = c.self_extended_profile.subscription_review.as_mut() {
        if review.phase == Phase::Review {
            publish(c, None);
        } else {
            review.phase = Phase::Unconfirmed;
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        }
    }
}
