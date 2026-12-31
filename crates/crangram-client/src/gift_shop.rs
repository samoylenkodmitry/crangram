//! Standard gifts. The form ID and peer access hash stay inside the client.
use std::sync::Arc;

use crate::{ChatId, SharedBytes, StarPayment};

/// Types of standard gifts the recipient permits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiftAccess {
    /// Any standard gift.
    All,
    /// No limited editions.
    Unlimited,
    /// Only limited editions.
    Limited,
}

/// A design from the server catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftDesign {
    /// Telegram gift ID.
    pub id: i64,
    /// Display title or sticker emoji.
    pub title: String,
    /// Sticker preview if Telegram included one.
    pub thumbnail: Option<SharedBytes>,
    /// Price before the optional upgrade.
    pub stars: i64,
    /// Prepaid upgrade cost when offered.
    pub upgrade: Option<i64>,
    /// Remaining stock of a limited edition.
    pub remaining: Option<i32>,
    /// Telegram needs to check this account before purchase.
    pub check_access: bool,
    /// The buyer needs Premium.
    pub premium: bool,
}

/// The user's choices before submitting a payment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftDraft {
    /// Catalog entry.
    pub id: i64,
    /// Optional note visible to the recipient.
    pub message: String,
    /// Hide the sender name on the recipient's profile.
    pub hide_name: bool,
    /// Cover the price of conversion to a collectible.
    pub upgrade: bool,
}

/// A frozen summary of the requested purchase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftQuote {
    /// Exact settings for the invoice.
    pub draft: GiftDraft,
    /// Stars, including the prepaid upgrade if selected.
    pub total: i64,
}

/// A collectible from the signed-in user's own inventory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferGift {
    /// Unique collectible ID.
    pub id: i64,
    /// Original service message in the owner's account.
    pub message_id: i32,
    /// Title with collectible number.
    pub name: String,
    /// Telegram omits this field for a free transfer.
    pub fee: Option<std::num::NonZeroU64>,
}

impl TransferGift {
    /// Price displayed on the selector and confirmation.
    #[must_use]
    pub fn cost(&self) -> String {
        self.fee.map_or_else(
            || "Free".into(),
            |fee| crate::invoice::stars_label(fee.get()),
        )
    }
}

/// Current stage of a single gift order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiftStep {
    /// A page of eligible collectibles with an optional next page.
    Collectibles(Arc<Vec<TransferGift>>, Option<String>),
    /// Telegram is rechecking ownership and transfer terms.
    CheckingTransfer(Arc<TransferGift>),
    /// The user must authorize this one transfer.
    ConfirmTransfer(Arc<TransferGift>),
    /// The result of the submitted transfer.
    TransferResult(StarPayment),
    /// The catalog is in flight.
    Loading,
    /// The user may edit their choice.
    Choose,
    /// Telegram is checking eligibility or preparing an invoice.
    Checking(Arc<GiftQuote>),
    /// The invoice matches these details. The user must explicitly confirm them.
    Confirm(Arc<GiftQuote>),
    /// The user must review this explanation before continuing.
    Error(String),
    /// The status of a submitted purchase.
    Payment(StarPayment),
}

/// A gift shop is scoped to one full profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftShop {
    /// The connected data center handles test invoices.
    pub test: bool,
    /// Only actions from this review session may advance the flow.
    pub session: u64,
    /// Current stage.
    pub step: GiftStep,
    /// Server limit in UTF-16 units. None disables notes until known.
    pub note_limit: Option<u32>,
    /// Direct purchase options after recipient and stock checks.
    pub designs: Arc<Vec<GiftDesign>>,
}

/// Profile and order intents. A price request cannot authorize payment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiftAction {
    /// Browse transferable collectibles for this recipient.
    OpenTransfers(ChatId),
    /// Continue from the current inventory page.
    MoreTransfers(u64),
    /// Request a new quote for the selected collectible ID.
    ReviewTransfer(u64, i64),
    /// Submit the reviewed collectible transfer once.
    ConfirmTransfer(u64),
    /// Load offers for this profile.
    Open(ChatId),
    /// Fetch the price for a chosen design.
    Review(u64, GiftDraft),
    /// Submit only the invoice from the visible confirmation.
    Confirm(u64),
    /// Return to the catalog and invalidate the quote.
    Back(u64),
    /// Close the current view. Pending payments keep their status.
    Close(u64),
}
