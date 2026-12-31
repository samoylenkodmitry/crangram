//! The public address of the signed-in business.
use crate::BusinessPoint;

/// Address text and the optional pin published with it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BusinessAddress {
    address: String,
    pin: Option<BusinessPoint>,
}

impl BusinessAddress {
    /// Telegram limits a business address to 96 Unicode characters.
    pub const MAX_LENGTH: usize = 96;

    /// Checks the text before an edit. Clearing an address requires a separate removal.
    pub fn new(address: &str, pin: Option<BusinessPoint>) -> Result<Self, &'static str> {
        let address = address.trim();
        if address.is_empty() {
            return Err("Enter a business address.");
        }
        if address.chars().count() > Self::MAX_LENGTH {
            return Err("Enter up to 96 characters.");
        }
        Ok(Self {
            address: address.to_owned(),
            pin,
        })
    }

    /// The public postal address.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Optional point published on the map.
    #[must_use]
    pub fn pin(&self) -> Option<BusinessPoint> {
        self.pin
    }
}
