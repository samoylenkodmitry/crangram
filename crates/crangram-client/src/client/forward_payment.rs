//! Resolve private recipient requirements before any part of a batch leaves the composer.

use std::{num::NonZeroU64, sync::Arc};

use super::{TelegramClient, contact_policy, forwarding, messaging, random_i64};
use crate::{ChatId, ContactPolicy, DirtySlices, ForwardBatch, ForwardDestination, ForwardPayment};

#[derive(Default)]
pub(super) struct Consent {
    waiting: Option<ForwardBatch>,
    review: Option<Approval>,
}

pub(super) struct Approval {
    owner: i64,
    batch: ForwardBatch,
    ids: Vec<i32>,
    view: Arc<ForwardPayment>,
}

impl Consent {
    pub(super) fn snapshot(&self) -> Option<Arc<ForwardPayment>> {
        self.review.as_ref().map(|r| Arc::clone(&r.view))
    }
}

pub(super) fn start(c: &mut TelegramClient, batch: ForwardBatch) {
    clear(c);
    let mut unresolved = Vec::new();
    for &chat in &batch.destinations {
        match contact_policy::policy(c, chat) {
            ContactPolicy::Checking if !unresolved.contains(&chat) => unresolved.push(chat),
            ContactPolicy::Premium | ContactPolicy::Unavailable | ContactPolicy::Replies => {
                contact_policy::reject(c, chat);
                return;
            }
            _ => {}
        }
    }
    if unresolved.is_empty() {
        forwarding::prepare(c, batch, None);
    } else {
        c.forward_consent.waiting = Some(batch);
        for chat in unresolved {
            contact_policy::request(c, chat);
        }
    }
}

pub(super) fn resolved(c: &mut TelegramClient, chat: ChatId) {
    let Some(batch) = c.forward_consent.waiting.as_ref() else {
        return;
    };
    if !batch.destinations.contains(&chat)
        || batch
            .destinations
            .iter()
            .any(|&target| contact_policy::policy(c, target) == ContactPolicy::Checking)
    {
        return;
    }
    if let Some(batch) = c.forward_consent.waiting.take() {
        start(c, batch);
    }
}

pub(super) fn clear(c: &mut TelegramClient) {
    c.forward_consent.waiting = None;
    if c.forward_consent.review.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn cancel(c: &mut TelegramClient, id: i64) {
    if c.forward_consent
        .review
        .as_ref()
        .is_some_and(|r| r.view.id == id)
    {
        clear(c);
    }
}

pub(super) fn confirm(c: &mut TelegramClient, id: i64) {
    if c.forward_consent
        .review
        .as_ref()
        .is_none_or(|r| r.view.id != id)
    {
        return;
    }
    let Some(Approval {
        owner,
        batch,
        ids,
        view,
    }) = c.forward_consent.review.take()
    else {
        return;
    };
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    if c.session.user_id == Some(owner) {
        forwarding::prepare(c, batch, Some((ids, view)));
    }
}

pub(super) type Confirmed = (Vec<i32>, Arc<ForwardPayment>);

pub(super) fn review(
    c: &TelegramClient,
    batch: &ForwardBatch,
    ids: &[i32],
    destinations: impl Iterator<Item = ChatId>,
) -> Result<Option<ForwardPayment>, &'static str> {
    let count = ids.len() + usize::from(!batch.comment.trim().is_empty());
    let mut recipients = Vec::new();
    let mut total = 0i64;
    for chat in destinations {
        let unit = match contact_policy::policy(c, chat) {
            ContactPolicy::Free | ContactPolicy::Exempt => None,
            ContactPolicy::Stars(amount) if amount > 0 => NonZeroU64::new(amount.cast_unsigned()),
            _ => return Err("Check the message permissions before forwarding."),
        };
        let recipient = ForwardDestination {
            chat,
            name: messaging::chat_title_for(c, chat),
            unit,
        };
        total = recipient
            .price(count)
            .and_then(|amount| total.checked_add(amount))
            .ok_or("The total price is too large to forward this selection.")?;
        recipients.push(recipient);
    }
    Ok(
        NonZeroU64::new(total.cast_unsigned()).map(|total| ForwardPayment {
            id: random_i64(),
            source: messaging::chat_title_for(c, batch.source),
            message_count: ids.len(),
            recipients,
            total,
            comment: batch.comment.trim().to_owned(),
        }),
    )
}

pub(super) fn present(
    c: &mut TelegramClient,
    batch: ForwardBatch,
    ids: Vec<i32>,
    view: ForwardPayment,
) {
    let Some(owner) = c.session.user_id else {
        return;
    };
    c.forward_consent.review = Some(Approval {
        owner,
        batch,
        ids,
        view: Arc::new(view),
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}
