//! A shared history picker for a conversation, a date filter or a profile.
use crangram_client::{
    CalendarStatus, CalendarWindow, ChatId, HistoryDay, SharedBytes, SharedMediaTab,
};
use cranpose::{
    AsyncImage, DisposableEffect,
    liquid::{CalendarDate, LiquidDatePickerState, LiquidDatePickerWithDayContent, days_in_month},
    prelude::{Alignment, Box, BoxSpec, ContentScale, Modifier, Text, composable},
    text::FontWeight,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, snapshotFlow, viewModel};
use cranpose_services::ImageRequest;

use crate::{
    presentation::{CalendarViewModel, ChatViewModel, SharedMediaViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, content_image_key},
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CalendarOwner {
    Chat(ChatId, Handle<ChatViewModel>),
    Shared(SharedMediaTab, Handle<SharedMediaViewModel>),
}

#[composable]
pub(crate) fn CalendarDays(
    owner: CalendarOwner,
    calendar: LiquidDatePickerState,
    today: CalendarDate,
    palette: CrangramPalette,
) {
    let vm = viewModel((), move |scope| match owner {
        CalendarOwner::Chat(chat, parent) => parent.get().calendar(scope, chat),
        CalendarOwner::Shared(tab, parent) => parent.get().calendar(scope, tab),
    });
    let displayed = move || {
        let (year, month) = calendar.displayed_month();
        let first = CalendarDate::new(year, month, 1)?.unix_days();
        let end = CalendarDate::new(year, month, days_in_month(year, month))?.unix_days();
        vm.get().window(first, end.min(today.unix_days()))
    };
    CollectFlow((), snapshotFlow(displayed), move |window| {
        vm.get().on_month(window);
    });
    DisposableEffect((), move |scope| {
        scope.on_dispose(move || vm.get().on_close())
    });
    let window = displayed();
    let page = vm
        .get()
        .page()
        .collectAsStateWithLifecycle()
        .get()
        .filter(|p| Some(p.window) == window);
    let status = page.as_ref().map(|p| (p.window, p.status));
    LiquidDatePickerWithDayContent(
        calendar,
        today,
        Modifier::empty().fill_max_width(),
        move |date, selected| {
            if let Some(page) = &page
                && let Some(day) = HistoryDay::from_unix_days(date.unix_days())
                && let Some(thumbnail) = page.days.get(&day)
            {
                Marker(day, thumbnail.as_ref(), selected, palette);
            }
        },
    );
    if let Some((window, status)) = status {
        CalendarFooter(vm, window, status, palette);
    }
}

#[composable]
fn Marker(
    day: HistoryDay,
    thumbnail: Option<&SharedBytes>,
    selected: bool,
    palette: CrangramPalette,
) {
    if let Some(raw) = thumbnail.filter(|_| !selected) {
        let key = content_image_key("calendar", raw);
        let image = ImageRequest::bytes(key, raw.to_arc());
        Box(
            Modifier::empty()
                .size_points(32.0, 32.0)
                .rounded_corners(16.0)
                .clip_to_bounds()
                .test_tag(format!("calendar-preview-{}", day.unix_days()))
                .hide_from_accessibility(),
            BoxSpec::default(),
            move || {
                AsyncImage(
                    image.clone(),
                    None,
                    Modifier::empty().fill_max_size(),
                    ContentScale::Crop,
                    || {},
                    |_| {},
                );
                Box(
                    Modifier::empty()
                        .fill_max_size()
                        .background(palette.window_bg.with_alpha(0.54)),
                    BoxSpec::default(),
                    || {},
                );
            },
        );
    }
    Box(
        Modifier::empty()
            .align(Alignment::BOTTOM_CENTER)
            .size_points(5.0, 5.0)
            .rounded_corners(2.5)
            .background(palette.accent_text)
            .test_tag(format!("calendar-day-{}", day.unix_days()))
            .hide_from_accessibility(),
        BoxSpec::default(),
        || {},
    );
}

#[composable]
fn CalendarFooter(
    vm: Handle<CalendarViewModel>,
    window: CalendarWindow,
    status: CalendarStatus,
    palette: CrangramPalette,
) {
    let label = match status {
        CalendarStatus::More(_) => "More days",
        CalendarStatus::Offline => "Offline · Retry",
        CalendarStatus::Failed => "Retry loading days",
        CalendarStatus::Complete => return,
        CalendarStatus::Loading => {
            Text(
                "Loading days…",
                Modifier::empty(),
                text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
            );
            return;
        }
    };
    PillButton(
        label.into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty().test_tag("calendar-continue"),
        move || vm.get().on_continue(window),
    );
}
