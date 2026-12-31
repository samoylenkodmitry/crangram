//! Exact read-only Telegram Stars balances. One Star contains one billion nanostars.

use std::fmt;

/// Signed balance in nanostars. Debits can result in a negative balance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarAmount(i128);

impl StarAmount {
    const SCALE: i128 = 1_000_000_000;

    pub(crate) fn from_wire(amount: &crangram_tl::api::enums::StarsAmount) -> Option<Self> {
        let crangram_tl::api::enums::StarsAmount::StarsAmount(stars) = amount else {
            return None;
        };
        Self::from_parts(stars.amount, stars.nanos)
    }

    /// Combine signed whole Stars and a fractional amount of less than a billion nanostars.
    #[must_use]
    pub fn from_parts(amount: i64, nanos: i32) -> Option<Self> {
        let fraction = i128::from(nanos);
        (fraction.abs() < Self::SCALE).then(|| Self(i128::from(amount) * Self::SCALE + fraction))
    }
}

pub(crate) fn write_nano_amount(f: &mut fmt::Formatter<'_>, amount: i128) -> fmt::Result {
    if amount < 0 {
        f.write_str("-")?;
    }
    let value = amount.abs();
    write!(f, "{}", value / StarAmount::SCALE)?;
    let mut fraction = value % StarAmount::SCALE;
    if fraction != 0 {
        let mut places = 9;
        while fraction % 10 == 0 {
            fraction /= 10;
            places -= 1;
        }
        write!(f, ".{fraction:0places$}")?;
    }
    Ok(())
}

impl fmt::Display for StarAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_nano_amount(f, self.0)?;
        let value = self.0.abs();
        if value == Self::SCALE {
            f.write_str(" Star")
        } else {
            f.write_str(" Stars")
        }
    }
}

/// In-memory state of the account balance in Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StarsBalance {
    /// The user has not requested a balance in this session.
    #[default]
    Hidden,
    /// Telegram has not answered the current request.
    Loading,
    /// The latest balance came from Telegram.
    Available(StarAmount),
    /// The request failed or returned an invalid amount. Retry is available.
    Unavailable,
}
