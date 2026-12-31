//! Owner-only weekly hours, searchable server zones and a public profile preview.
use crangram_client::{BusinessSchedule, BusinessTimezones};
use cranpose::prelude::{
    Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope, LinearArrangement,
    Modifier, ScrollState, TextFieldState, composable, key, remember, rememberLazyListState,
};
use cranpose_coroflow::{
    CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, snapshotFlow, viewModel,
};

use super::business_fields::{Choice, Hint};
use crate::{
    business_profile::WEEKDAYS,
    presentation::{BusinessHoursEditor as Editor, HoursReview, SettingsViewModel},
    theme::CrangramPalette,
    widgets::{InputFieldSpec, StyledTextField},
};

#[composable]
pub(super) fn BusinessHoursPage(vm: Handle<SettingsViewModel>, p: CrangramPalette) {
    super::AccountPage("Business hours", "business-hours-back", vm, p, move || {
        let profile = vm.get().account_details().collectAsStateWithLifecycle();
        let old = profile.read(|s| s.business_schedule.clone());
        key(old.clone(), move || {
            let initial = old.clone();
            ViewModelStoreOwner(move || {
                let previous = initial.clone();
                let editor = viewModel("business-hours-editor", move |scope| {
                    vm.get().business_hours_editor(scope, previous)
                });
                Contents(vm, editor, p);
            });
        });
    });
}

#[composable]
fn Contents(vm: Handle<SettingsViewModel>, editor: Handle<Editor>, p: CrangramPalette) {
    let profile = vm.get().account_details().collectAsStateWithLifecycle();
    let fields = remember(|| {
        editor
            .get()
            .previous()
            .map_or_else(Default::default, BusinessSchedule::daily_ranges)
            .map(TextFieldState::new)
    })
    .with(|s| *s);
    let review = editor.get().review().collectAsStateWithLifecycle().get();
    if profile
        .read(|s| s.loading || s.busy || matches!(s.business_timezones, BusinessTimezones::Loading))
    {
        Hint("Updating business hours…", p);
        return;
    }
    if let Some(message) = profile.read(|s| s.error.clone().or_else(|| s.status_message.clone())) {
        Hint(message, p);
    }
    if profile.read(|s| {
        !s.loaded
            || s.business_hours_set != s.business_schedule.is_some()
            || !matches!(s.business_timezones, BusinessTimezones::Ready(_))
    }) {
        Hint("The schedule or time zone list is unavailable.", p);
        Choice(
            "Retry".into(),
            "business-hours-retry",
            false,
            p,
            move || vm.get().on_open_business_hours(),
        );
        return;
    }
    if review == HoursReview::ChooseZone {
        ZonePicker(editor, p);
        return;
    }
    let confirming = matches!(review, HoursReview::Publish(_) | HoursReview::Remove);
    key(confirming, move || {
        let scroll = remember(|| ScrollState::new(0.)).with(|s| *s);
        let step = review.clone();
        Column(
            Modifier::empty()
                .fill_max_width()
                .weight(1.)
                .vertical_scroll(scroll, false)
                .test_tag("business-hours-list"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.)),
            move || {
                match &step {
                    HoursReview::Publish(week) => {
                        Hint(format!("Publish these hours in {}?", week.timezone()), p);
                        for (day, text) in WEEKDAYS.into_iter().zip(week.daily_ranges()) {
                            let value = if text.is_empty() { "Closed" } else { &text };
                            Hint(format!("{day}  {value}"), p);
                        }
                    }
                    HoursReview::Remove => {
                        Hint("Remove opening hours from your public profile?", p);
                    }
                    HoursReview::Edit | HoursReview::Invalid(_) => {
                        WeekFields(editor, fields, p);
                        if let HoursReview::Invalid(message) = &step {
                            Hint(*message, p);
                        }
                        Choice(
                            "Review changes".into(),
                            "business-hours-review",
                            true,
                            p,
                            move || editor.get().on_review(fields.map(|field| field.text())),
                        );
                        if editor.get().previous().is_some() {
                            Choice(
                                "Remove hours".into(),
                                "business-hours-remove",
                                false,
                                p,
                                move || editor.get().on_remove(),
                            );
                        }
                        return;
                    }
                    HoursReview::ChooseZone => return,
                }
                let label = if matches!(step, HoursReview::Remove) {
                    "Confirm removal"
                } else {
                    "Publish hours"
                };
                Choice(label.into(), "business-hours-confirm", true, p, move || {
                    editor.get().on_confirm();
                });
                Choice(
                    "Cancel".into(),
                    "business-hours-cancel",
                    false,
                    p,
                    move || editor.get().on_cancel(),
                );
            },
        );
    });
}

#[composable]
fn WeekFields(editor: Handle<Editor>, fields: [TextFieldState; 7], p: CrangramPalette) {
    let zone = editor.get().zone().collectAsStateWithLifecycle().get();
    Choice(
        if zone.is_empty() {
            "Choose time zone".into()
        } else {
            zone
        },
        "business-hours-zone",
        false,
        p,
        move || editor.get().on_choose(),
    );
    Hint(
        "Leave closed days blank. Separate shifts with commas. An earlier closing time ends the next day.",
        p,
    );
    let tags = [
        "hours-mon",
        "hours-tue",
        "hours-wed",
        "hours-thu",
        "hours-fri",
        "hours-sat",
        "hours-sun",
    ];
    for ((name, tag), field) in WEEKDAYS.into_iter().zip(tags).zip(fields) {
        Hint(name, p);
        StyledTextField(
            field,
            InputFieldSpec::single_line("HH:MM-HH:MM"),
            Modifier::empty().fill_max_width().test_tag(tag),
            p,
        );
    }
}

#[composable]
fn ZonePicker(editor: Handle<Editor>, p: CrangramPalette) {
    let query = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = rememberLazyListState();
    let matches = editor.get().matches().collectAsStateWithLifecycle().get();
    CollectFlow((), snapshotFlow(move || query.text()), move |text| {
        editor.get().on_search(text);
    });
    StyledTextField(
        query,
        InputFieldSpec::single_line("Find a time zone"),
        Modifier::empty().fill_max_width().test_tag("hours-search"),
        p,
    );
    Choice(
        "Cancel".into(),
        "hours-search-cancel",
        false,
        p,
        move || editor.get().on_cancel(),
    );
    if matches.is_empty() {
        Hint("No matching time zones", p);
        return;
    }
    LazyColumn(
        Modifier::empty().weight(1.).fill_max_width(),
        scroll,
        LazyColumnSpec::new(),
        move |scope| {
            let ids = std::sync::Arc::clone(&matches);
            scope.items(LazyItems::new(ids.len()), move |i| {
                let id = ids[i].clone();
                Choice(id.clone(), "hours-zone-choice", false, p, move || {
                    editor.get().on_zone(&id);
                });
            });
        },
    );
}
