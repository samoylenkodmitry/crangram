//! Telegram Business automatic replies, scoped to the active Settings page.
use crangram_client::{QuickReplyStatus, ReplyTiming};
use cranpose::prelude::{
    Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, composable, key, remember,
    rememberMutableStateOf,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use super::business_fields::{Choice, Hint};
use crate::{
    presentation::{BusinessReplyEditor as Editor, ReplyEditorTiming as Timing, SettingsViewModel},
    schedule_picker::{SchedulePicker, delivery_label},
    tab_lens::SegmentedChoice,
    theme::CrangramPalette,
};

#[composable]
pub(super) fn BusinessRepliesPage(vm: Handle<SettingsViewModel>, p: CrangramPalette) {
    super::AccountPage("Automatic replies", "automatic-back", vm, p, move || {
        use crate::presentation::ReplyKind;
        let kind = rememberMutableStateOf(|| ReplyKind::Greeting);
        SegmentedChoice(
            vec!["Greeting".into(), "Away".into()],
            Some(usize::from(kind.get() == ReplyKind::Away)),
            p,
            move |i| {
                kind.set(if i == 1 {
                    ReplyKind::Away
                } else {
                    ReplyKind::Greeting
                });
            },
        );
        let details = vm.get().account_details().collectAsStateWithLifecycle();
        let selected = kind.get();
        let owner = vm
            .get()
            .accounts()
            .collectAsStateWithLifecycle()
            .read(|s| s.active_account);
        // Each tab keeps its draft and scroll position until its saved rule changes.
        for tab in [ReplyKind::Greeting, ReplyKind::Away] {
            let previous = details.read(|s| match tab {
                ReplyKind::Greeting => s.greeting.clone(),
                ReplyKind::Away => s.away.clone(),
            });
            key((owner, tab, previous.clone()), move || {
                let initial = previous.clone();
                ViewModelStoreOwner(move || {
                    let prior = initial.clone();
                    let editor = viewModel("automatic-editor", move |scope| {
                        vm.get().business_reply_editor(scope, tab, prior)
                    });
                    let scroll = remember(|| ScrollState::new(0.)).with(|s| *s);
                    if tab == selected {
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .weight(1.)
                                .vertical_scroll(scroll, false)
                                .test_tag("automatic-list"),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(10.)),
                            move || Contents(vm, editor, p),
                        );
                    }
                });
            });
        }
    });
}

#[composable]
fn Contents(vm: Handle<SettingsViewModel>, editor: Handle<Editor>, p: CrangramPalette) {
    let profile = vm.get().account_details().collectAsStateWithLifecycle();
    let form = editor.get().form().collectAsStateWithLifecycle().get();
    let greeting = matches!(form.timing, Timing::Greeting(_));
    let current = profile.read(|s| {
        if greeting {
            s.greeting.clone()
        } else {
            s.away.clone()
        }
    });
    let shortcuts = profile.read(|s| s.quick_replies.clone());
    if profile.read(|s| s.loading || s.busy) {
        Hint("Updating automatic replies…", p);
        return;
    }
    if let Some(message) = profile.read(|s| s.error.clone().or_else(|| s.status_message.clone())) {
        Hint(message, p);
    }
    if !profile.read(|s| s.loaded)
        || !matches!(
            shortcuts.status,
            QuickReplyStatus::Ready | QuickReplyStatus::Saved
        )
    {
        Hint(
            match shortcuts.status {
                QuickReplyStatus::SubscriptionRequired => {
                    "Telegram requires a Business subscription."
                }
                QuickReplyStatus::Loading => "Loading quick replies…",
                _ => "Refresh your profile and quick replies.",
            },
            p,
        );
        Choice("Refresh".into(), "automatic-retry", false, p, move || {
            vm.get().on_open_business_replies();
        });
        return;
    }
    if current.is_some() {
        let confirm = rememberMutableStateOf(|| false);
        if confirm.get() {
            Choice(
                "Confirm disable".into(),
                "automatic-confirm",
                false,
                p,
                move || editor.get().on_disable(),
            );
            Choice("Cancel".into(), "automatic-cancel", false, p, move || {
                confirm.set(false);
            });
        } else {
            Choice(
                "Disable automatic reply".into(),
                "automatic-disable",
                false,
                p,
                move || confirm.set(true),
            );
        }
    }
    if shortcuts.entries.is_empty() {
        Hint("Create a quick reply before enabling automatic replies.", p);
        Choice(
            "Quick replies".into(),
            "automatic-create",
            false,
            p,
            move || vm.get().on_open_quick_replies(),
        );
        return;
    }
    Hint(
        if greeting {
            "Welcome first-time contacts and people who return after inactivity."
        } else {
            "Send an automatic reply when you are away."
        },
        p,
    );
    let menu = rememberMutableStateOf(|| false);
    let chosen = shortcuts
        .entries
        .iter()
        .find(|r| Some(r.id) == form.shortcut);
    Choice(
        chosen.map_or_else(
            || "Choose quick reply".into(),
            |r| {
                if r.count == 1 {
                    format!("/{} · 1 message", r.name)
                } else {
                    format!("/{} · {} messages", r.name, r.count)
                }
            },
        ),
        "automatic-shortcuts",
        chosen.is_some(),
        p,
        move || menu.set(!menu.get()),
    );
    if menu.get() {
        for entry in shortcuts.entries.iter() {
            let id = entry.id;
            key(id, || {
                Choice(
                    format!("/{}", entry.name),
                    "automatic-shortcut",
                    form.shortcut == Some(id),
                    p,
                    move || {
                        editor.get().edit(|f| f.shortcut = Some(id));
                        menu.set(false);
                    },
                );
            });
        }
    }
    TimingFields(editor, profile.read(|s| s.business_hours_set), p);
    super::business_audience::Audience(vm, super::business_audience::Owner::Reply(editor), p);
    if chosen.is_some()
        && let Some(rule) = form.rule()
        && current.as_ref() != Some(&rule)
    {
        Choice(
            "Save automatic reply".into(),
            "automatic-save",
            true,
            p,
            move || editor.get().on_save(),
        );
    }
    Choice("Refresh".into(), "automatic-retry", false, p, move || {
        vm.get().on_open_business_replies();
    });
}

#[composable]
fn TimingFields(editor: Handle<Editor>, hours: bool, p: CrangramPalette) {
    let form = editor.get().form().collectAsStateWithLifecycle().get();
    if let Timing::Greeting(days) = form.timing {
        Hint("Days of inactivity before another greeting", p);
        let options = ReplyTiming::GREETING_DAYS;
        SegmentedChoice(
            ["7", "14", "21", "28"].map(Into::into).to_vec(),
            options.iter().position(|&n| n == days),
            p,
            move |i| {
                editor
                    .get()
                    .edit(|f| f.timing = Timing::Greeting(options[i]));
            },
        );
        return;
    }
    Choice(
        if form.offline_only {
            "Only when offline"
        } else {
            "Even when online"
        }
        .into(),
        "automatic-offline",
        form.offline_only,
        p,
        move || editor.get().edit(|f| f.offline_only = !f.offline_only),
    );
    Choice(
        "Always".into(),
        "automatic-always",
        form.timing == Timing::Always,
        p,
        move || editor.get().edit(|f| f.timing = Timing::Always),
    );
    if hours || form.timing == Timing::OutsideHours {
        Choice(
            "Outside opening hours".into(),
            "automatic-hours",
            form.timing == Timing::OutsideHours,
            p,
            move || editor.get().edit(|f| f.timing = Timing::OutsideHours),
        );
    } else {
        Hint("Outside hours requires opening hours on your profile.", p);
    }
    if form.timing == Timing::Custom {
        let (start, end) = (form.custom_start, form.custom_end);
        for (is_start, initial, title, tag) in [
            (true, start, "Start", "automatic-start"),
            (false, end, "End", "automatic-end"),
        ] {
            key(is_start, || {
                let picker = rememberMutableStateOf(|| false);
                Choice(
                    initial.map_or_else(
                        || title.into(),
                        |at| format!("{title} · {}", delivery_label(at)),
                    ),
                    tag,
                    false,
                    p,
                    move || picker.set(true),
                );
                if picker.get() {
                    SchedulePicker(
                        initial,
                        p,
                        move || picker.set(false),
                        move |value| {
                            editor.get().edit(|f| {
                                if f.timing == Timing::Custom {
                                    if is_start {
                                        f.custom_start = Some(value);
                                    } else {
                                        f.custom_end = Some(value);
                                    }
                                }
                            });
                            picker.set(false);
                        },
                    );
                }
            });
        }
        if !matches!((start,end),(Some(a),Some(b)) if a<b) {
            Hint("Choose a start and a later end in local time.", p);
        }
    } else {
        Choice(
            "Custom dates".into(),
            "automatic-custom",
            false,
            p,
            move || editor.get().edit(|f| f.timing = Timing::Custom),
        );
    }
}
