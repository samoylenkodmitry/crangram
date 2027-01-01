//! Standard gifts. The form ID and peer access hash stay inside the client.
use std::sync::Arc;

/// A collectible currently offered for a fixed, whole-Star price.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResaleGift {
    /// Server item identifier.
    pub id: i64,
    /// Unique listing used by the invoice.
    pub slug: String,
    /// Design title and edition number.
    pub name: String,
    /// Exact Stars price.
    pub stars: i64,
    /// Only Premium recipients of the offer can buy it.
    pub premium: bool,
}

/// One design's current listings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResalePage {
    /// Catalog design.
    pub design: i64,
    /// Listings in server order.
    pub items: Vec<ResaleGift>,
    /// Opaque continuation.
    pub next: Option<String>,
}

/// An optional message and explicit attribution choice for a single listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResaleDraft {
    /// Identifier from the current page.
    pub id: i64,
    /// Whether to include the sender's signature.
    pub signed: bool,
    /// Accompanying text.
    pub message: String,
}

/// One frozen marketplace purchase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResaleReview {
    /// Offer with exact price.
    pub item: ResaleGift,
    /// Attribution and comment.
    pub draft: ResaleDraft,
}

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

/// Payment route advertised by a gift's catalog entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiftPrice {
    /// Lowest advertised resale price for this collectible design.
    Resale(i64),
    /// Immediate purchase for this many Stars.
    Fixed(i64),
    /// The auction sets the price independently of the catalog.
    Auction,
}

/// Telegram's current public round for a collectible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuctionRound {
    /// The seller has announced a start time.
    Upcoming(i32),
    /// Current round and its deadline.
    Open {
        /// Current round number.
        number: i32,
        /// Number of rounds in this auction.
        total: i32,
        /// Remaining prizes across rounds.
        left: i32,
        /// Scheduled end of the current round, in Unix seconds.
        until: i32,
        /// Minimum bid before any account-specific adjustment.
        minimum: i64,
    },
    /// Sales are over. Telegram reports the average winning price in Stars.
    Finished(i64),
}

/// An outstanding bid locks the recipient and the original message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StandingBid {
    /// Total Stars already committed.
    pub amount: i64,
    /// Telegram's minimum for an increase.
    pub minimum: i64,
    /// Original destination.
    pub recipient: ChatId,
}

/// Snapshot of an auction for the signed-in account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftAuction {
    /// Gift identifier from the catalog.
    pub gift_id: i64,
    /// Revision of the public auction data.
    pub version: Option<i32>,
    /// Availability and timing.
    pub round: AuctionRound,
    /// Earlier bid, if still active.
    pub standing: Option<StandingBid>,
    /// Telegram refunded an earlier bid.
    pub returned: bool,
    /// Gifts already won in this auction.
    pub acquired: i32,
    /// End of Telegram's update subscription in Unix seconds.
    pub expires: i64,
}

impl GiftAuction {
    /// The earliest expiry of the current price or Telegram's subscription.
    #[must_use]
    pub fn deadline(&self) -> Option<i64> {
        match self.round {
            AuctionRound::Open { until, .. } => Some(self.expires.min(i64::from(until))),
            AuctionRound::Upcoming(start) => Some(self.expires.min(i64::from(start))),
            AuctionRound::Finished(_) => None,
        }
    }

    /// Minimum total for this recipient. A raise keeps the original recipient.
    #[must_use]
    pub fn minimum(&self, recipient: ChatId) -> Option<i64> {
        let AuctionRound::Open { minimum, .. } = self.round else {
            return None;
        };
        match self.standing {
            None => Some(minimum),
            Some(bid) if bid.recipient == recipient => {
                Some(bid.minimum.max(bid.amount.checked_add(1)?))
            }
            Some(_) => None,
        }
    }
}

/// Options for a new bid. An increase cannot change the message or visibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuctionBid {
    /// Desired total Stars, including the existing bid.
    pub amount: i64,
    /// Optional message for the winner's recipient.
    pub message: String,
    /// Hide the sender on the recipient's public profile.
    pub hide_name: bool,
}

/// Terms that must survive unchanged from review to confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BidReview {
    /// Auction state at review.
    pub auction: Arc<GiftAuction>,
    /// Bid as entered.
    pub bid: AuctionBid,
    /// Additional Stars to debit now.
    pub charge: i64,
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
    /// Purchase route and base price.
    pub price: GiftPrice,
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

/// One collectible awarded by a Telegram auction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuctionWin {
    /// Name of the final recipient.
    pub recipient: String,
    /// Winning bid in Stars.
    pub amount: i64,
    /// Round in which Telegram accepted the bid.
    pub round: i32,
    /// Ranking within this round.
    pub position: i32,
    /// Assigned edition number, once available.
    pub number: Option<i32>,
    /// Award time in Unix seconds.
    pub date: i32,
    /// Original message on the gift.
    pub message: Option<String>,
    /// The recipient can see the sender even when the profile hides the name.
    pub hidden: bool,
}

/// Per-auction delivery history, separate from whether a bid is still active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuctionWins {
    /// The history request is in flight.
    Loading,
    /// The request failed. The reader can retry.
    Failed,
    /// The server returned the account's history.
    Ready(Arc<Vec<AuctionWin>>),
}

/// Current stage of a single gift order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiftStep {
    /// Waiting for a page of resale items.
    LoadingResale(Arc<ResalePage>),
    /// Choose a collectible to buy from its current owner.
    Market(Arc<ResalePage>),
    /// Waiting for an exact invoice match.
    CheckingResale(Arc<ResaleReview>),
    /// Review a signature and exact cost before the payment.
    ConfirmResale(Arc<ResaleReview>),
    /// Auction ID and its award history.
    Wins(i64, AuctionWins),
    /// Waiting for the selected gift's auction.
    LoadingAuction(i64),
    /// A price may be entered when bidding is open.
    Auction(Arc<GiftAuction>),
    /// The server must verify the price before a bid can be confirmed.
    CheckingBid(Arc<BidReview>),
    /// Only explicit confirmation may place this bid.
    ConfirmBid(Arc<BidReview>),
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
    /// Browse marketplace designs for this recipient.
    Market(ChatId),
    /// Load listings or continue the current design's page.
    Listings(u64, i64),
    /// Review a single marketplace gift.
    ReviewResale(u64, ResaleDraft),
    /// Request the account's prizes for the displayed auction or retry a failed request.
    Wins(u64),
    /// Open an auction or refresh the current one.
    Auction(u64, i64),
    /// Verify the requested bid without authorizing a payment.
    ReviewBid(u64, AuctionBid),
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
