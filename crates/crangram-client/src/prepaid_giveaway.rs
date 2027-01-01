//! Telegram supplies the prizes, winner counts and prices for giveaway setup.

/// An existing prize attached to a specific channel or supergroup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrepaidGiveaway {
    /// Server identifier of this prepaid prize.
    pub id: i64,
    /// Number of winners.
    pub quantity: i32,
    /// Subscription length or total Stars.
    pub prize: GiveawayPrize,
}

/// Type of prize to look up in Telegram's catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiveawayCategory {
    /// Premium subscriptions with a fixed duration.
    Premium,
    /// Stars distributed to a specified number of winners.
    Stars,
}

/// One purchase option and its exact server quote. Hosts select an index in
/// the current list. They cannot submit a currency or a total.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveawayOffer {
    /// Prize per winner or total Stars pool.
    pub prize: GiveawayPrize,
    /// Winner count from the offer.
    pub quantity: i32,
    /// Currency and amount formatted with the Telegram minor unit exponent.
    pub price: String,
    /// Telegram's Stars allocation per winner, when applicable.
    pub per_user_stars: Option<i64>,
    /// Boosts granted for one year by a Stars giveaway.
    pub yearly_boosts: Option<i32>,
    pub(crate) currency: String,
    pub(crate) amount: i64,
    pub(crate) store_product: Option<String>,
    pub(crate) store_quantity: Option<i32>,
}

/// A purchase still requires review of a separate Telegram payment form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveawayPurchase {
    /// Selected fixed price and prize.
    pub offer: GiveawayOffer,
    /// Reviewed audience, end time and any extra prize.
    pub terms: GiveawayTerms,
}

/// Value of a giveaway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiveawayPrize {
    /// Months of Premium per winner.
    Premium(i32),
    /// Total prize pool.
    Stars(i64),
}

/// How a prospective giveaway participant can reach a required chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiveawayAccess {
    /// A channel or supergroup with an active public username.
    Public(String),
    /// A channel without a public link.
    PrivateChannel,
    /// A supergroup without a public link.
    PrivateGroup,
}

/// A channel or supergroup that the participant must join in addition to the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveawayChannel {
    /// Bare Telegram channel ID.
    pub id: i64,
    /// Name displayed at review time.
    pub title: String,
    /// Access shown to the host and rechecked at launch.
    pub access: GiveawayAccess,
}

/// Telegram scheduling and audience options for this chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveawayOptions {
    /// Maximum delay in seconds.
    pub period: u32,
    /// Maximum number of regional restrictions. Zero disables selection.
    pub countries: u32,
    /// Maximum additional memberships allowed by Telegram.
    pub channel_limit: u32,
    /// Eligible channels and supergroups other than the current host.
    pub channels: Vec<GiveawayChannel>,
}

/// Choices to review before using a prepaid prize.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveawayTerms {
    /// End time in Unix seconds.
    pub until: i32,
    /// Allow people who join after launch only.
    pub new_members_only: bool,
    /// Show the winners publicly.
    pub show_winners: bool,
    /// Required memberships beyond the host.
    pub channels: Vec<GiveawayChannel>,
    /// Eligible countries as ISO 3166-1 alpha-2 codes. Empty permits all.
    pub countries: Vec<String>,
    /// Extra prize offered by the host, separate from Telegram's award.
    pub prize_description: Option<String>,
}

/// A channel owner must confirm the complete terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiveawayReview {
    /// The selected prepaid prize.
    pub prepaid: PrepaidGiveaway,
    /// Public eligibility and timing.
    pub terms: GiveawayTerms,
}

/// Channel profile giveaway setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiveawayStep {
    /// Fetch the available prepaid prizes or Telegram's scheduling limit.
    Loading,
    /// Choose one of the prepaid prizes for this chat.
    Choose(Vec<PrepaidGiveaway>),
    /// Pick an end date within the maximum duration in seconds.
    Setup(PrepaidGiveaway, GiveawayOptions),
    /// Explicit review of the selected prize and its terms.
    Review(GiveawayReview),
    /// Server offers for this host, with the current eligibility rules.
    Offers(Vec<GiveawayOffer>, GiveawayOptions),
    /// Select the audience and end time for a new prize.
    PurchaseSetup(GiveawayOffer, GiveawayOptions),
    /// Show the entire order before opening checkout.
    PurchaseReview(GiveawayPurchase),
    /// Fetch the catalogue or revalidate the complete order before checkout.
    Pricing,
    /// Revalidate the selected prize and launch once.
    Starting,
    /// The response included the giveaway post for this chat.
    Published,
}

/// Profile intents for prepaid and new giveaways.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiveawayAction {
    /// Fetch this channel's prepaid prizes.
    Open,
    /// Select a prize by its Telegram ID.
    Select(i64),
    /// Check purchase availability and load the requested prices.
    Prices(GiveawayCategory),
    /// Select a quoted option from this panel revision.
    PickOffer(usize),
    /// Request an invoice. This cannot authorize a payment.
    Checkout,
    /// Review the timing and eligibility choices.
    Review(GiveawayTerms),
    /// Use the reviewed prize once.
    Launch,
}
