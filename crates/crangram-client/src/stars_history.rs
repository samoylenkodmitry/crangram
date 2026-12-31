//! Telegram Stars activity for the active account.

use std::sync::Arc;

use crate::{SearchPhase, StarAmount};

/// Which part of the account's activity to request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarsPage {
    /// Discard the previous activity and fetch the newest transactions.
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

/// Read-only account activity. Only the client handles the pagination cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StarsHistory {
    /// Progress for the current request.
    pub phase: SearchPhase,
    /// Transactions in server order, newest first.
    pub entries: Arc<Vec<StarTransaction>>,
    /// Telegram supplied a cursor for more entries.
    pub next_offset: Option<String>,
}
