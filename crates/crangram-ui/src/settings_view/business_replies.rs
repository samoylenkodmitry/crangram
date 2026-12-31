//! Telegram Business automatic replies, scoped to the active Settings page.
use crangram_client::{ChatId, QuickReplyStatus, ReplyTiming};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, Text, TextFieldState,
        composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    presentation::{BusinessReplyEditor as Editor, ReplyEditorTiming as Timing, SettingsViewModel},
    schedule_picker::{SchedulePicker, delivery_label},
    tab_lens::SegmentedChoice,
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, StyledTextField},
};

#[composable]
fn Choice(
    label: String,
    tag: &'static str,
    selected: bool,
    p: CrangramPalette,
    action: impl Fn() + 'static,
) {
    PillButton(
        label,
        if selected { p.accent } else { p.surface },
        if selected {
            p.text_on_accent
        } else {
            p.accent_text
        },
        Modifier::empty().fill_max_width().test_tag(tag),
        action,
    );
}

#[composable]
fn Hint(label: impl Into<String>, p: CrangramPalette) {
    Text(
        label.into(),
        Modifier::empty(),
        text_style(14.0, FontWeight::NORMAL, p.text_secondary),
    );
}

#[composable]
pub(super) fn BusinessRepliesPage(vm: Handle<SettingsViewModel>, p: CrangramPalette) {
    super::AccountPage("Automatic replies", "automatic-back", vm, p, move || {
        use crate::presentation::ReplyKind;
        let kind = rememberMutableStateOf(|| ReplyKind::Greeting);
        SegmentedChoice(
            vec!["Greeting", "Away"],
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
        let previous = details.read(|s| {
            if selected == ReplyKind::Greeting {
                s.greeting.clone()
            } else {
                s.away.clone()
            }
        });
        key((selected, previous.clone()), move || {
            let initial = previous.clone();
            ViewModelStoreOwner(move || {
                let prior = initial.clone();
                let editor = viewModel("automatic-editor", move |scope| {
                    vm.get().business_reply_editor(scope, selected, prior)
                });
                let scroll = remember(|| ScrollState::new(0.)).with(|s| *s);
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .weight(1.)
                        .vertical_scroll(scroll, false)
                        .test_tag("automatic-list"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.)),
                    move || {
                        Contents(vm, editor, p);
                    },
                );
            });
        });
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
    Audience(vm, editor, p);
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
            vec!["7", "14", "21", "28"],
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
    if let Timing::Custom { start, end } = form.timing {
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
                                f.timing = if is_start {
                                    Timing::Custom {
                                        start: Some(value),
                                        end,
                                    }
                                } else {
                                    Timing::Custom {
                                        start,
                                        end: Some(value),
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
            move || {
                editor.get().edit(|f| {
                    f.timing = Timing::Custom {
                        start: None,
                        end: None,
                    }
                });
            },
        );
    }
}

#[composable]
fn Audience(vm: Handle<SettingsViewModel>, editor: Handle<Editor>, p: CrangramPalette) {
    let filter = editor
        .get()
        .form()
        .collectAsStateWithLifecycle()
        .get()
        .audience;
    let expanded = rememberMutableStateOf(|| false);
    let label = if filter.exclude_selected {
        "Everyone except"
    } else {
        "Only selected"
    };
    let count = filter.filter_count();
    let title = match (filter.exclude_selected, count) {
        (true, 0) => "All private chats".into(),
        (false, 0) => "Choose recipients".into(),
        (_, 1) => format!("{label} · 1 filter"),
        _ => format!("{label} · {count} filters"),
    };
    Choice(title, "automatic-audience", false, p, move || {
        expanded.set(!expanded.get());
    });
    if !expanded.get() {
        return;
    }
    SegmentedChoice(
        vec!["Only selected", "All except"],
        Some(usize::from(filter.exclude_selected)),
        p,
        move |i| editor.get().edit(|f| f.audience.exclude_selected = i == 1),
    );
    Choice(
        "New chats".into(),
        "automatic-new",
        filter.new_chats,
        p,
        move || {
            editor
                .get()
                .edit(|f| f.audience.new_chats = !f.audience.new_chats);
        },
    );
    Choice(
        "Existing chats".into(),
        "automatic-existing",
        filter.existing_chats,
        p,
        move || {
            editor
                .get()
                .edit(|f| f.audience.existing_chats = !f.audience.existing_chats);
        },
    );
    Choice(
        "Contacts".into(),
        "automatic-contacts",
        filter.contacts,
        p,
        move || {
            editor
                .get()
                .edit(|f| f.audience.contacts = !f.audience.contacts);
        },
    );
    Choice(
        "Non-contacts".into(),
        "automatic-others",
        filter.non_contacts,
        p,
        move || {
            editor
                .get()
                .edit(|f| f.audience.non_contacts = !f.audience.non_contacts);
        },
    );
    let dialogs = vm
        .get()
        .dialogs()
        .collectAsStateWithLifecycle()
        .read(|s| std::sync::Arc::clone(&s.dialogs));
    let own = vm
        .get()
        .ui_state()
        .collectAsStateWithLifecycle()
        .read(|s| s.profile.as_ref().map(|a| a.user_id));
    let search = remember(|| TextFieldState::new("")).with(|s| *s);
    StyledTextField(
        search,
        InputFieldSpec::single_line("Find a private chat"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("automatic-search"),
        p,
    );
    let query = search.text().to_lowercase();
    for &uid in &filter.users {
        let name = dialogs
            .iter()
            .find(|d| d.id == ChatId::User(uid))
            .map_or("Unavailable chat", |d| d.title.as_str());
        key(uid, || {
            Choice(
                format!("Remove {name}"),
                "automatic-remove",
                true,
                p,
                move || editor.get().on_user(uid),
            );
        });
    }
    if !query.trim().is_empty() {
        for d in dialogs.iter().filter(|d| d.matches_search(query.trim())) {
            if let ChatId::User(uid) = d.id
                && Some(uid) != own
                && !filter.users.contains(&uid)
            {
                key(uid, || {
                    Choice(d.title.clone(), "automatic-add", false, p, move || {
                        editor.get().on_user(uid);
                    });
                });
            }
        }
    }
}
