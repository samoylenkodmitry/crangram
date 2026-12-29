//! Dates present in a conversation or an individual shared media tab.
use std::collections::BTreeMap;

use crate::{ChatId, HistoryDay, SharedBytes, SharedMediaTab};

/// One view of a peer's history. General has its own topic ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CalendarSource {
    /// A chat or one of its forum topics.
    History(ChatId, Option<i32>),
    /// A profile's shared media tab.
    Shared(ChatId, SharedMediaTab),
}

/// Inclusive UTC dates currently visible in the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CalendarWindow {
    /// Timeline or profile tab.
    pub source: CalendarSource,
    /// Start of the displayed month.
    pub first: HistoryDay,
    /// Last visible day up to today.
    pub last: HistoryDay,
}

/// Availability of the dates in a calendar window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarStatus {
    /// The client is waiting for Telegram.
    Loading,
    /// Cached history remains visible during disconnection.
    Offline,
    /// Telegram did not supply a valid page.
    Failed,
    /// Earlier days are available up to the included day.
    More(HistoryDay),
    /// No earlier days remain in this window.
    Complete,
}

/// Days with messages. A day can have a marker without a thumbnail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarPage {
    /// Identity of the current request.
    pub window: CalendarWindow,
    /// Each entry contains at most one inline thumbnail.
    pub days: BTreeMap<HistoryDay, Option<SharedBytes>>,
    /// Whether the user can retry or request earlier days.
    pub status: CalendarStatus,
}
