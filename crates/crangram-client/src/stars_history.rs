//! Telegram Stars activity for the active account.

use std::sync::Arc;

use crate::{SearchPhase, StarAmount};

/// Which part of the account's activity to request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarsPage {
    /// Replace the visible list once the first page loads successfully.
    Latest,
    /// Use the opaque cursor returned with the previous page.
    Older,
}

/// The server may report an unfinished or unsuccessful transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarTransferStatus {
    /// Telegram reports no pending or failure flag.
    Complete,
    /// The transfer is still pending.
    Pending,
    /// The transfer failed.
    Failed,
}

/// A read-only entry. An original transaction and a refund can share an ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StarTransaction {
    /// Telegram transaction identifier.
    pub id: String,
    /// Distinguishes a refund from the original transfer.
    pub refund: bool,
    /// Exact signed amount.
    pub amount: StarAmount,
    /// Unix seconds supplied by Telegram.
    pub date: i32,
    /// Counterparty or distribution channel.
    pub source: String,
    /// Optional item title from Telegram.
    pub title: Option<String>,
    /// Completion state reported by Telegram.
    pub status: StarTransferStatus,
}

/// One recurring payment in the account's Stars subscription list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StarSubscription {
    /// Opaque subscription identifier.
    pub id: String,
    /// Bot or channel billing the user.
    pub source: String,
    /// Product name, if provided by Telegram.
    pub title: Option<String>,
    /// Price of one period.
    pub amount: StarAmount,
    /// Billing period in seconds.
    pub period: std::time::Duration,
    /// End of the current period in Unix seconds.
    pub until_date: i32,
    /// Renewal state reported by Telegram.
    pub status: SubscriptionStatus,
}

/// Current renewal state. Viewing this information does not change a subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubscriptionStatus {
    /// The subscription is set to renew.
    Renewing,
    /// The subscriber stopped renewal.
    Canceled,
    /// The bot stopped renewal.
    CanceledByBot,
    /// The balance could not cover renewal.
    InsufficientBalance,
    /// The user left a channel while its subscription was still valid.
    CanRejoin,
}

/// One independently paged list of Stars account data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StarsList<T> {
    /// Progress for the current request.
    pub phase: SearchPhase,
    /// Items in Telegram's order.
    pub entries: Arc<Vec<T>>,
    /// Opaque cursor for the next page, if any.
    pub next_offset: Option<String>,
}

impl<T> Default for StarsList<T> {
    fn default() -> Self {
        Self {
            phase: SearchPhase::Ready,
            entries: Arc::default(),
            next_offset: None,
        }
    }
}

/// Read-only Stars transactions.
pub type StarsHistory = StarsList<StarTransaction>;

/// Read-only Stars subscriptions. The two lists have independent cursors.
pub type StarsSubscriptions = StarsList<StarSubscription>;
