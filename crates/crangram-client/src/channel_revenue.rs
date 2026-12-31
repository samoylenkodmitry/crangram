//! Read-only channel revenue, separate from the personal balance.

use crate::StarAmount;

/// Currency selected in channel statistics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevenueUnit {
    /// Creator earnings in Telegram Stars.
    Stars,
    /// Advertising revenue in TON.
    Ton,
}

/// Exact value from payments.getStarsRevenueStats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevenueAmount {
    /// Whole Stars and nanostars.
    Stars(StarAmount),
    /// A signed number of nanograms.
    Ton(i64),
}

impl RevenueAmount {
    /// Unit of this value.
    #[must_use]
    pub const fn unit(self) -> RevenueUnit {
        match self {
            Self::Stars(_) => RevenueUnit::Stars,
            Self::Ton(_) => RevenueUnit::Ton,
        }
    }
}

impl std::fmt::Display for RevenueAmount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stars(stars) => stars.fmt(f),
            Self::Ton(amount) => {
                crate::stars_balance::write_nano_amount(f, i128::from(*amount))?;
                f.write_str(" TON")
            }
        }
    }
}

/// Telegram balances for the selected channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelBalances {
    /// Total revenue over the lifetime of the channel.
    pub overall: RevenueAmount,
    /// Funds remaining in the channel.
    pub current: RevenueAmount,
    /// Amount eligible for withdrawal.
    pub available: RevenueAmount,
    /// Whether Telegram currently permits withdrawals.
    pub withdrawal_enabled: bool,
    /// Earliest time for the next withdrawal, in Unix seconds.
    pub next_withdrawal_at: Option<i32>,
}

/// Revenue view inside channel statistics. Only the owner can request balances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelRevenue {
    /// This account does not own the channel.
    Hidden,
    /// Owner has not requested these balances.
    Unloaded,
    /// Telegram has not answered this request.
    Loading(RevenueUnit),
    /// The owner may retry a failed request.
    Failed(RevenueUnit),
    /// Telegram returned all three balances in one currency.
    Ready(ChannelBalances),
}
