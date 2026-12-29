//! Loads the days in a calendar without replacing the timeline or starting media downloads.
use std::sync::Arc;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, jump_date, sync::INITIAL_HISTORY_LIMIT, tracked_rpc};
use crate::{
    CalendarPage, CalendarSource, CalendarStatus, CalendarWindow, ChatId, DirtySlices, HistoryDay,
    SearchKind, SharedBytes,
    updates::{inline_photo_preview, message_date},
};

impl CalendarSource {
    fn chat(self) -> ChatId {
        match self {
            Self::History(chat, _) | Self::Shared(chat, _) => chat,
        }
    }

    fn current(self, c: &TelegramClient) -> bool {
        match self {
            Self::History(chat, topic) => c.active_chat == Some(chat) && c.topic_id() == topic,
            Self::Shared(chat, tab) => c
                .chat_info
                .as_ref()
                .is_some_and(|info| info.chat == chat && info.active_tab == tab),
        }
    }
}

pub(super) fn clear(c: &mut TelegramClient) {
    if c.calendar.take().is_some() {
        c.pending_rpcs
            .retain(|_, rpc| !matches!(rpc, PendingRpc::Calendar { .. }));
        c.mark_dirty_slices(DirtySlices::CALENDAR);
    }
}

pub(super) fn close_profile(c: &mut TelegramClient) {
    if c.calendar
        .as_ref()
        .is_some_and(|p| matches!(p.window.source, CalendarSource::Shared(..)))
    {
        clear(c);
    }
}

pub(super) fn close(c: &mut TelegramClient, source: CalendarSource) {
    if c.calendar
        .as_ref()
        .is_some_and(|p| p.window.source == source)
    {
        clear(c);
    }
}

pub(super) fn open(c: &mut TelegramClient, window: CalendarWindow) {
    if window.first > window.last || !window.source.current(c) {
        return;
    }
    clear(c);
    let chat = window.source.chat();
    let mut page = CalendarPage {
        window,
        days: Default::default(),
        status: CalendarStatus::Complete,
    };
    let rows = match chat {
        ChatId::Secret(id) => c.secret_messages.get(&id),
        _ => c.messages.get(&chat.stable_key()),
    };
    for message in rows.into_iter().flatten() {
        let visible = match window.source {
            CalendarSource::History(..) => c
                .active_topic
                .as_ref()
                .is_none_or(|t| t.contains(message.id)),
            CalendarSource::Shared(_, tab) => SearchKind::from(tab).matches(message),
        };
        if visible && let Some(day) = day_in(window, message.date) {
            page.days.insert(day, None);
        }
    }
    c.calendar = Some(Arc::new(page));
    c.mark_dirty_slices(DirtySlices::CALENDAR);
    if !chat.is_secret() {
        request(c, window, window.last);
    }
}

pub(super) fn more(c: &mut TelegramClient, window: CalendarWindow) {
    if let Some(page) = &c.calendar
        && page.window == window
        && let CalendarStatus::More(through) = page.status
        && window.source.current(c)
    {
        request(c, window, through);
    }
}

fn request(c: &mut TelegramClient, window: CalendarWindow, through: HistoryDay) {
    if !c.link.is_ready() {
        set_status(c, CalendarStatus::Offline);
        return;
    }
    let Some(peer) = c.input_peer_for(window.source.chat()) else {
        failed(c);
        return;
    };
    let pending = PendingRpc::Calendar { window, through };
    // Telegram rejects the empty calendar filter. History also needs a topic root.
    let result = match window.source {
        CalendarSource::History(_, topic) => {
            jump_date::request(c, peer, topic, through, INITIAL_HISTORY_LIMIT, pending)
        }
        CalendarSource::Shared(_, tab) => {
            let req = functions::messages::GetSearchResultsCalendar {
                peer,
                saved_peer_id: None,
                filter: SearchKind::from(tab).telegram(),
                offset_date: through.before(),
                offset_id: 0,
            };
            tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending)
        }
    };
    if result.is_ok() {
        set_status(c, CalendarStatus::Loading);
    } else {
        failed(c);
    }
}

fn day_in(window: CalendarWindow, date: i32) -> Option<HistoryDay> {
    HistoryDay::from_unix_seconds(i64::from(date))
        .filter(|day| (window.first..=window.last).contains(day))
}

fn thumbnail(message: &enums::Message) -> Option<SharedBytes> {
    let enums::Message::Message(m) = message else {
        return None;
    };
    if m.noforwards || m.ttl_period.is_some() {
        return None;
    }
    let sizes = match m.media.as_ref()? {
        enums::MessageMedia::Photo(p) if !p.spoiler && p.ttl_seconds.is_none() => {
            let enums::Photo::Photo(photo) = p.photo.as_ref()? else {
                return None;
            };
            &photo.sizes
        }
        enums::MessageMedia::Document(d) if !d.spoiler && d.ttl_seconds.is_none() => {
            let enums::Document::Document(doc) = d.document.as_ref()? else {
                return None;
            };
            doc.thumbs.as_ref()?
        }
        _ => return None,
    };
    inline_photo_preview(sizes)
}

pub(super) fn receive(
    c: &mut TelegramClient,
    window: CalendarWindow,
    through: HistoryDay,
    body: &[u8],
) {
    if !window.source.current(c) || !c.calendar.as_ref().is_some_and(|p| p.window == window) {
        return;
    }
    let Some(page) = c.calendar.as_mut().map(Arc::make_mut) else {
        return;
    };
    let (messages, periods, has_more) = match window.source {
        CalendarSource::History(..) => {
            let Some(rows) = jump_date::messages(body) else {
                failed(c);
                return;
            };
            let full = rows.len() >= INITIAL_HISTORY_LIMIT as usize;
            (rows, Vec::new(), full)
        }
        CalendarSource::Shared(..) => {
            let Ok(result) = types::messages::SearchResultsCalendar::from_bytes(body) else {
                failed(c);
                return;
            };
            let more = result.inexact
                || usize::try_from(result.count).is_ok_and(|count| count > result.messages.len());
            (result.messages, result.periods, more)
        }
    };
    let mut oldest = None;
    let mut record = |timestamp, message: Option<&enums::Message>| {
        let Some(day) = day_in(
            CalendarWindow {
                last: through,
                ..window
            },
            timestamp,
        ) else {
            return;
        };
        oldest = Some(oldest.map_or(day, |d: HistoryDay| d.min(day)));
        let preview = page.days.entry(day).or_default();
        if preview.is_none() {
            *preview = message.and_then(thumbnail);
        }
    };
    for period in periods {
        if period.count > 0 {
            record(period.date, None);
        }
    }
    for row in &messages {
        if let Some((peer, id, date)) = message_date(row)
            && peer == window.source.chat()
            && id > 0
        {
            record(date, Some(row));
        }
    }
    // Skip the rest of a busy day. Its marker is already present.
    let earlier = oldest
        .filter(|day| has_more && *day > window.first)
        .and_then(|day| HistoryDay::from_unix_days(day.unix_days() - 1));
    page.status = earlier.map_or(CalendarStatus::Complete, CalendarStatus::More);
    c.mark_dirty_slices(DirtySlices::CALENDAR);
}

fn set_status(c: &mut TelegramClient, status: CalendarStatus) {
    if let Some(page) = &mut c.calendar {
        Arc::make_mut(page).status = status;
        c.mark_dirty_slices(DirtySlices::CALENDAR);
    }
}

pub(super) fn failed(c: &mut TelegramClient) {
    set_status(c, CalendarStatus::Failed);
}

pub(super) fn disconnect(c: &mut TelegramClient) {
    if c.calendar
        .as_ref()
        .is_some_and(|p| p.status == CalendarStatus::Loading)
    {
        set_status(c, CalendarStatus::Offline);
    }
}
