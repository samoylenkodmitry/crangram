//! Public location edits need a review before they leave the device.
use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{BusinessAddress, BusinessPoint, ClientCommand};

use crate::data::TelegramRepository;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum AddressReview {
    Editing,
    Invalid(&'static str),
    Publish(BusinessAddress),
    Remove,
}

pub(crate) struct BusinessAddressEditor {
    _scope: MainScope,
    telegram: TelegramRepository,
    previous: Option<BusinessAddress>,
    review: MutableStateFlow<AddressReview>,
}

impl BusinessAddressEditor {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        previous: Option<BusinessAddress>,
    ) -> Self {
        Self {
            _scope: scope,
            telegram,
            previous,
            review: MutableStateFlow::new(AddressReview::Editing),
        }
    }
    pub(crate) fn review(&self) -> StateFlow<AddressReview> {
        self.review.as_state_flow()
    }
    pub(crate) fn previous(&self) -> Option<&BusinessAddress> {
        self.previous.as_ref()
    }
    pub(crate) fn on_review(&self, text: &str, lat: &str, lon: &str) {
        let pin = match (lat.trim(), lon.trim()) {
            ("", "") => None,
            (a, b) => {
                let point = a
                    .parse()
                    .ok()
                    .zip(b.parse().ok())
                    .and_then(|(x, y)| BusinessPoint::new(x, y));
                if point.is_none() {
                    self.review.set(AddressReview::Invalid(
                        "Enter a valid latitude and longitude or leave both fields empty.",
                    ));
                    return;
                }
                point
            }
        };
        self.review.set(match BusinessAddress::new(text, pin) {
            Ok(place) if self.previous.as_ref() == Some(&place) => {
                AddressReview::Invalid("The business address has not changed.")
            }
            Ok(place) => AddressReview::Publish(place),
            Err(error) => AddressReview::Invalid(error),
        });
    }
    pub(crate) fn on_remove(&self) {
        if self.previous.is_some() {
            self.review.set(AddressReview::Remove);
        }
    }
    pub(crate) fn on_cancel(&self) {
        self.review.set(AddressReview::Editing);
    }
    pub(crate) fn on_confirm(&self) {
        let address = match self.review.value() {
            AddressReview::Publish(value) => Some(value),
            AddressReview::Remove => None,
            AddressReview::Editing | AddressReview::Invalid(_) => return,
        };
        self.on_cancel();
        self.telegram
            .dispatch(ClientCommand::UpdateBusinessAddress {
                previous: self.previous.clone(),
                address,
            });
    }
}
