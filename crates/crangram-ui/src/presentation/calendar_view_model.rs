//! Each open day picker owns one window of its chat or profile.
use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    CalendarPage, CalendarSource, CalendarStatus, CalendarWindow, ClientCommand, HistoryDay,
};

use crate::data::TelegramRepository;

pub(crate) struct CalendarViewModel {
    _scope: MainScope,
    source: CalendarSource,
    telegram: TelegramRepository,
}

impl CalendarViewModel {
    pub(crate) fn new(
        scope: MainScope,
        source: CalendarSource,
        telegram: TelegramRepository,
    ) -> Self {
        Self {
            _scope: scope,
            source,
            telegram,
        }
    }
    pub(crate) fn page(&self) -> StateFlow<Option<Arc<CalendarPage>>> {
        self.telegram.calendar()
    }
    pub(crate) fn window(&self, first: i64, end: i64) -> Option<CalendarWindow> {
        (end >= first).then_some(())?;
        Some(CalendarWindow {
            source: self.source,
            first: HistoryDay::from_unix_days(first)?,
            last: HistoryDay::from_unix_days(end)?,
        })
    }
    pub(crate) fn on_month(&self, window: Option<CalendarWindow>) {
        if let Some(window) = window {
            self.telegram.dispatch(ClientCommand::LoadCalendar(window));
        } else {
            self.on_close();
        }
    }
    pub(crate) fn on_continue(&self, window: CalendarWindow) {
        if let Some(page) = self.page().value()
            && page.window == window
        {
            match page.status {
                CalendarStatus::More(_) => {
                    self.telegram.dispatch(ClientCommand::MoreCalendar(window));
                }
                CalendarStatus::Failed | CalendarStatus::Offline => self.on_month(Some(window)),
                _ => {}
            }
        }
    }
    pub(crate) fn on_close(&self) {
        self.telegram
            .dispatch(ClientCommand::CloseCalendar(self.source));
    }
}
