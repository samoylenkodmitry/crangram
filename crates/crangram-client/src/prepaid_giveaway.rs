//! Prepaid prizes are separate from purchases. Telegram assigns their value and winner count.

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

/// Value of a prepaid giveaway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiveawayPrize {
    /// Months of Premium per winner.
    Premium(i32),
    /// Total prize pool.
    Stars(i64),
}

/// Choices to review before using a prepaid prize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GiveawayTerms {
    /// End time in Unix seconds.
    pub until: i32,
    /// Allow people who join after launch only.
    pub new_members_only: bool,
    /// Show the winners publicly.
    pub show_winners: bool,
}

/// A channel owner must confirm the complete terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    Setup(PrepaidGiveaway, u32),
    /// Explicit review of the selected prize and its terms.
    Review(GiveawayReview),
    /// Revalidate the selected prize and launch once.
    Starting,
    /// The response included the giveaway post for this chat.
    Published,
}

/// Profile intents for a prepaid giveaway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiveawayAction {
    /// Fetch this channel's prepaid prizes.
    Open,
    /// Select a prize by its Telegram ID.
    Select(i64),
    /// Review the timing and eligibility choices.
    Review(GiveawayTerms),
    /// Use the reviewed prize once.
    Launch,
}
