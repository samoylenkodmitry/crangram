//! The owner reviews normalized local times before publication.
use std::sync::Arc;

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow};
use crangram_client::{BusinessSchedule as Week, BusinessTimezones, ClientCommand};

use crate::data::TelegramRepository;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum HoursReview {
    Edit,
    ChooseZone,
    Invalid(&'static str),
    Publish(Week),
    Remove,
}

pub(crate) struct BusinessHoursEditor {
    _scope: MainScope,
    telegram: TelegramRepository,
    previous: Option<Week>,
    review: MutableStateFlow<HoursReview>,
    zone: MutableStateFlow<String>,
    search: MutableStateFlow<String>,
    matches: StateFlow<Arc<[String]>>,
}

impl BusinessHoursEditor {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        previous: Option<Week>,
    ) -> Self {
        let search = MutableStateFlow::new(String::new());
        let matches = telegram
            .self_extended_profile()
            .combine(search.as_state_flow(), |profile, query| {
                let BusinessTimezones::Ready(ids) = &profile.business_timezones else {
                    return Arc::from([]);
                };
                let pattern = query.trim().to_lowercase().replace(' ', "_");
                if pattern.is_empty() {
                    return Arc::clone(ids);
                }
                ids.iter()
                    .filter(|id| id.to_lowercase().contains(&pattern))
                    .cloned()
                    .collect::<Arc<[String]>>()
            })
            .state_in(
                &scope,
                SharingStarted::while_subscribed(std::time::Duration::ZERO),
                Arc::from([]),
            );
        let zone = MutableStateFlow::new(previous.as_ref().map_or("", Week::timezone).to_owned());
        Self {
            _scope: scope,
            telegram,
            previous,
            review: MutableStateFlow::new(HoursReview::Edit),
            zone,
            search,
            matches,
        }
    }
    pub(crate) fn previous(&self) -> Option<&Week> {
        self.previous.as_ref()
    }
    pub(crate) fn review(&self) -> StateFlow<HoursReview> {
        self.review.as_state_flow()
    }
    pub(crate) fn zone(&self) -> StateFlow<String> {
        self.zone.as_state_flow()
    }
    pub(crate) fn matches(&self) -> StateFlow<Arc<[String]>> {
        self.matches.clone()
    }
    pub(crate) fn on_search(&self, q: String) {
        self.search.set(q);
    }
    pub(crate) fn on_choose(&self) {
        self.search.set(String::new());
        self.review.set(HoursReview::ChooseZone);
    }
    pub(crate) fn on_zone(&self, id: &str) {
        self.zone.set(id.to_owned());
        self.on_cancel();
    }
    pub(crate) fn on_review(&self, days: [String; 7]) {
        self.review.set(
            match Week::parse(&self.zone.value(), days.each_ref().map(String::as_str)) {
                Ok(week) if Some(&week) == self.previous.as_ref() => {
                    HoursReview::Invalid("The opening hours have not changed.")
                }
                Ok(week) => HoursReview::Publish(week),
                Err(error) => HoursReview::Invalid(error),
            },
        );
    }
    pub(crate) fn on_remove(&self) {
        if self.previous.is_some() {
            self.review.set(HoursReview::Remove);
        }
    }
    pub(crate) fn on_cancel(&self) {
        self.review.set(HoursReview::Edit);
    }
    pub(crate) fn on_confirm(&self) {
        let hours = match self.review.value() {
            HoursReview::Publish(week) => Some(week),
            HoursReview::Remove => None,
            _ => return,
        };
        self.on_cancel();
        self.telegram.dispatch(ClientCommand::UpdateBusinessHours {
            previous: self.previous.clone(),
            hours,
        });
    }
}
