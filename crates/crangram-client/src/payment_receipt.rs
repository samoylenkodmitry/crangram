//! Read-only details of a paid Telegram invoice.

use crate::ChatId;

/// A receipt belongs to a specific invoice in a specific conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaymentReceipt {
    /// Chat in which the invoice appears.
    pub chat: ChatId,
    /// Source invoice message.
    pub source: i64,
    /// Receipt message advertised by Telegram.
    pub message_id: i64,
    /// Loading, failed or available state for the receipt dialog.
    pub status: ReceiptStatus,
}

/// Result of a request for an existing receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceiptStatus {
    /// The dialog is waiting for the selected receipt.
    Loading,
    /// The server returned the receipt.
    Ready(ReceiptDetails),
    /// The user can retry or open the receipt message.
    Unavailable,
}

/// Receipt data safe to present in the chat. Shipping addresses and payment credentials stay out of snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptDetails {
    /// Seller matched to the bot in this receipt, when Telegram supplies a usable peer.
    pub seller: Option<ReceiptSeller>,
    /// Item name from the invoice.
    pub title: String,
    /// Payment time in Unix seconds.
    pub date: i32,
    /// Whether the invoice used Telegram's test mode.
    pub test: bool,
    /// Exact total with currency units.
    pub total: String,
    /// Telegram Stars transaction identifier, when present.
    pub transaction_id: Option<String>,
    /// Shipping method name.
    pub shipping: Option<String>,
    /// Optional formatted tip.
    pub tip: Option<String>,
}

/// The merchant bot for a single payment. The payment provider is a different peer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptSeller {
    /// ID of the bot that issued the invoice.
    pub bot_id: i64,
    /// Display name of the bot.
    pub name: String,
}
