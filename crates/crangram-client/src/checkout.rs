//! Account-local invoice review. Payment credentials and personal data stay outside snapshots.

use std::fmt;

use crate::ChatId;

/// Amount and flags shown on the original unpaid message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvoiceOffer {
    /// Telegram currency code.
    pub currency: String,
    /// Total in minor units.
    pub amount: i64,
    /// Telegram test invoice.
    pub test: bool,
    /// Whether the original invoice requested a shipping address.
    pub shipping: bool,
}

/// One visible invoice session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    /// Conversation containing the invoice.
    pub chat: ChatId,
    /// Invoice message ID, or the client-generated random ID for a giveaway purchase.
    pub source: i64,
    /// Changes whenever a new review starts.
    pub session: u64,
    /// Form or current request progress.
    pub status: CheckoutStatus,
}

/// State of the itemized review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckoutStatus {
    /// A form request is pending.
    Loading,
    /// Telegram could not supply a consistent form.
    Unavailable,
    /// The validated form contains no payment credentials.
    Review(std::sync::Arc<InvoiceReview>),
    /// One-time order with an identified provider and at least one payment option.
    SavedReview(std::sync::Arc<InvoiceReview>),
    /// Explicit payment method review for this order.
    Saved(std::sync::Arc<SavedCheckout>),
    /// Result for one submitted provider payment.
    Provider(ProviderPayment),
    /// A provider result with the exact submitted giveaway, even after reopening.
    Giveaway(std::sync::Arc<crate::GiveawayPurchase>, ProviderPayment),
    /// A read-only reminder after the original checkout session ended.
    InterruptedGiveaway {
        /// Prize from the approved quote.
        prize: crate::GiveawayPrize,
        /// Requested number of recipients.
        winners: i32,
        /// Scheduled end time in Unix seconds.
        until: i32,
        /// The originally reviewed amount in the provider currency.
        total: String,
        /// Whether the payer used the test environment.
        test: bool,
    },
    /// Verified one-time Stars invoice, before any authorization.
    StarsReview(std::sync::Arc<InvoiceReview>),
    /// The buyer must approve the displayed recipient and amount for this session.
    ConfirmStars(std::sync::Arc<InvoiceReview>),
    /// State after explicit payment confirmation.
    Payment(StarPayment),
}

/// The server's response determines whether another attempt is appropriate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarPayment {
    /// The request has been submitted exactly once.
    Sending,
    /// Telegram returned a successful payment result.
    Paid,
    /// The balance is too low for this invoice.
    LowBalance,
    /// Telegram rejected this form. Fetch and review a new one.
    RefreshRequired,
    /// The connection was not available at the point of submission.
    Offline,
    /// Telegram did not establish whether the charge succeeded.
    Unconfirmed,
}

/// One item in a price breakdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceLine {
    /// Seller-provided item description.
    pub label: String,
    /// Signed amount with currency.
    pub price: String,
}

/// Information the merchant requested for this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContactField {
    /// Recipient name.
    Name,
    /// Contact number.
    Phone,
    /// Contact email.
    Email,
    /// Street and number.
    Street,
    /// Optional second address line.
    Unit,
    /// Delivery city.
    City,
    /// State or region.
    Region,
    /// Two-letter country code.
    Country,
    /// Postal code.
    PostalCode,
}

/// Temporary user input for an explicit validation request.
#[derive(Clone, Default)]
pub struct OrderDetails(pub(crate) Vec<(ContactField, String)>);

impl FromIterator<(ContactField, String)> for OrderDetails {
    fn from_iter<T: IntoIterator<Item = (ContactField, String)>>(values: T) -> Self {
        Self(values.into_iter().collect())
    }
}

impl fmt::Debug for OrderDetails {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OrderDetails [redacted]")
    }
}

/// Public details for the selected invoice. Amounts use integer minor units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvoiceReview {
    /// Original message price and mode.
    pub offer: InvoiceOffer,
    /// Name of the item.
    pub title: String,
    /// Seller name from the payment form.
    pub seller: String,
    /// Public payment provider identity from Telegram, when available.
    pub provider: Option<String>,
    /// Charges and discounts.
    pub lines: Vec<PriceLine>,
    /// Price before variable shipping.
    pub subtotal: String,
    /// Whether the invoice sets up recurring payments.
    pub recurring: bool,
    /// Contact and delivery fields required by the form.
    pub fields: Vec<ContactField>,
    /// Data the provider may also receive.
    pub provider_fields: Vec<ContactField>,
    /// Whether the seller needs to quote delivery.
    pub flexible: bool,
    /// Last delivery quote for the unchanged form.
    pub quote: OrderQuote,
}

impl InvoiceReview {
    /// Order total after validation and any shipping selection. This never authorizes payment.
    #[must_use]
    pub fn confirmed_total(&self) -> Option<&str> {
        match &self.quote {
            OrderQuote::Editing if self.fields.is_empty() && !self.flexible => Some(&self.subtotal),
            OrderQuote::Validated if !self.flexible => Some(&self.subtotal),
            OrderQuote::Options {
                choices,
                selected: Some(id),
            } if self.flexible => choices
                .iter()
                .find(|choice| &choice.id == id)
                .map(|choice| choice.total.as_str()),
            _ => None,
        }
    }
}

/// A hosted payment form scoped to a single checkout attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewayPage {
    pub(crate) url: crate::SensitiveText,
    pub(crate) origin: String,
    pub(crate) prefix: crate::SensitiveText,
}

impl GatewayPage {
    /// Telegram supplies the provider URL for this invoice.
    #[must_use]
    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    /// Canonical HTTPS origin for the provider label and bridge.
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Reject navigation outside the selected provider.
    #[must_use]
    pub fn accepts_url(&self, raw: &str) -> bool {
        url::Url::parse(raw).is_ok_and(|url| {
            url.username().is_empty()
                && url.password().is_none()
                && url.scheme() == "https"
                && url.origin().ascii_serialization() == self.origin
        })
    }

    /// Initialize the top frame with the Telegram payment event bridge for this attempt.
    #[must_use]
    pub fn init_script(&self) -> crate::SensitiveText {
        let args = serde_json::json!({"origin":self.origin(),"prefix":self.prefix.as_str()});
        crate::SensitiveText::new(format!(
            "({})({args});",
            include_str!("checkout/payment_form.js")
        ))
    }
}

/// Each action targets one active payment session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GatewayAction {
    /// Open one of the methods offered by Telegram.
    Choose(usize),
    /// Deliver a response from the hosted form.
    Event(crate::SensitiveText),
    /// Retire an unavailable form or an unexpected navigation.
    Failed,
    /// Submit the reviewed payment after the user presses Pay.
    Pay,
}

/// Public view of the payment options. Credentials stay inside the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedCheckout {
    /// Order with the selected delivery option.
    pub order: std::sync::Arc<InvoiceReview>,
    /// Masked provider labels in the same order as this session's private method IDs.
    pub methods: std::sync::Arc<[crate::SensitiveText]>,
    /// Provider labels with canonical HTTPS origins.
    pub gateways: std::sync::Arc<[String]>,
    /// Present only during provider entry.
    pub page: Option<std::sync::Arc<GatewayPage>>,
    /// Provider method label for final confirmation.
    pub new_method: Option<crate::SensitiveText>,
    /// Current decision or check.
    pub step: SavedStep,
}

/// Each choice invalidates the previous confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedStep {
    /// The buyer must select a method.
    Choose,
    /// The hosted method is open.
    Entering(usize),
    /// The provider returned a method. Payment still needs confirmation.
    ConfirmNew(usize),
    /// Telegram is preparing two-step verification for this method.
    Preparing(usize),
    /// Confirm a saved method with the Telegram two-step password.
    Confirm(usize),
    /// The action awaits Telegram's temporary authorization.
    Authorizing(usize),
    /// Nothing was charged. The buyer can choose again.
    Failed(&'static str),
}

/// Status of a provider charge, independent of the dialog lifetime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderPayment {
    /// The request has left the device.
    Sending,
    /// Telegram confirmed the payment.
    Paid,
    /// A further provider check is required. The link never counts as a receipt.
    Verification(VerificationLink),
    /// The request failed before payment or Telegram rejected it.
    Rejected(&'static str),
    /// Payment may have succeeded. Never retry automatically.
    Unconfirmed,
}

/// An HTTPS verification link from Telegram. Debug output omits the entire URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationLink {
    pub(crate) host: String,
    pub(crate) url: crate::SensitiveText,
}

impl VerificationLink {
    /// Domain to show before leaving the app.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Destination for the explicit browser action.
    #[must_use]
    pub fn url(&self) -> &str {
        self.url.as_str()
    }
}

/// Validation progress. Editing invalidates the previous delivery estimate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OrderQuote {
    /// No information has been submitted.
    #[default]
    Editing,
    /// Telegram is processing the request.
    Checking,
    /// A user-safe error from local or remote validation.
    Failed(&'static str),
    /// Telegram accepted the details without a separate shipping charge.
    Validated,
    /// Seller-provided options. The user must select one explicitly.
    Options {
        /// Available shipping choices.
        choices: Vec<ShippingChoice>,
        /// Selected option identifier.
        selected: Option<String>,
    },
}

/// A shipping choice offered for this invoice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShippingChoice {
    /// Telegram identifier.
    pub id: String,
    /// Shipping method.
    pub title: String,
    /// Delivery charges, including discounts.
    pub lines: Vec<PriceLine>,
    /// Shipping price with currency.
    pub price: String,
    /// Total with this shipping option.
    pub total: String,
}
