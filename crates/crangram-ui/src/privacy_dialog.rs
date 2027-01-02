// Privacy rules and per-peer exception editor opened from Settings -> Privacy (`A06`).

use std::{collections::BTreeSet, sync::Arc};

use crangram_client::{
    PrivacyAudience, PrivacyPeerEntry, PrivacyRuleUpdate, PrivacyRuleView, PrivacySettingKind,
    PrivacySettingsState,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, VerticalAlignment, composable, key, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::SettingsViewModel,
    switch_row::ChoiceRow,
    tab_lens::Segment,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CheckPill, CrangramVerticalScrollbar, FocusRef, PillButtonEnabled,
        glass_modal_modifier,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExceptionBucket {
    AlwaysAllow,
    NeverAllow,
}

#[composable]
pub(crate) fn PrivacyDialog(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let privacy = vm
        .get()
        .privacy_settings()
        .collectAsStateWithLifecycle()
        .get();
    let dialogs = vm.get().dialogs_slice().collectAsStateWithLifecycle().get();
    let selected_kind = rememberMutableStateOf(|| None::<PrivacySettingKind>);
    let categories = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let previous = rememberMutableStateOf(|| None::<PrivacySettingKind>);
    let active = selected_kind.get().filter(|kind| privacy.offers(*kind));
    let return_to = previous.get().filter(|kind| privacy.offers(*kind));
    let back = Callback::new(move || {
        if active.is_some() {
            previous.set(active);
            selected_kind.set(None);
        } else {
            vm.get().on_close_privacy();
        }
    });

    // Each page owns its swipe progress. The list retains its scroll position.
    key(active, || {
        crate::list_actions::ActionDialog(back.clone(), move |place| {
            let state = privacy.clone();
            let dialogs_snap = dialogs.clone();
            let back = back.clone();
            let scroll = match active {
                None => categories,
                Some(kind) => key(kind, || remember(|| ScrollState::new(0.0)).with(|s| *s)),
            };
            Box(
                glass_modal_modifier(
                    place
                        .padding(6.0)
                        .test_tag("privacy-sheet")
                        .width_in(0.0, 460.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let state_col = state.clone();
                    let dialogs_col = dialogs_snap.clone();
                    let back = back.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            PrivacyHeader(active, back.clone(), palette, vm);
                            if let Some(err) = state_col.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty()
                                        .test_tag("privacy-error")
                                        .live_region(cranpose::LiveRegionMode::Assertive),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(kind) = active {
                                if let Some(rule) = state_col.rule(kind).filter(|rule| rule.loaded)
                                {
                                    let rule = Arc::new(rule.clone());
                                    let dialogs = dialogs_col.clone();
                                    let saving = state_col.saving;
                                    key((kind, Arc::clone(&rule)), move || {
                                        PrivacyRuleEditor(
                                            kind,
                                            Arc::clone(&rule),
                                            saving,
                                            dialogs.clone(),
                                            palette,
                                            vm,
                                        );
                                    });
                                } else {
                                    Text(
                                        if state_col.loading {
                                            "Loading privacy exceptions…"
                                        } else {
                                            "Refresh to load this setting."
                                        },
                                        Modifier::empty()
                                            .test_tag("privacy-unavailable")
                                            .live_region(cranpose::LiveRegionMode::Polite),
                                        text_style(
                                            13.0,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                    );
                                }
                            } else {
                                PrivacyCategoryList(
                                    state_col.clone(),
                                    selected_kind,
                                    return_to,
                                    palette,
                                );
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        })
    });
}

#[composable]
fn PrivacyHeader(
    active: Option<PrivacySettingKind>,
    back: Callback,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let back = back.clone();
            VectorIconButtonWithModifier(
                IconKind::Back,
                IconButtonSpec::round(palette.surface, palette.text_primary, 36.0),
                Modifier::empty().test_tag("privacy-back"),
                move || back.call(),
            );
            let focus = remember(FocusRef::new).with(Clone::clone);
            Text(
                active.map_or("Privacy", PrivacySettingKind::label),
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("privacy-title")
                    .heading()
                    .focus_requester(focus.as_requester())
                    .focusable(),
                text_style(16.5, FontWeight::BOLD, palette.text_primary),
            );
            if active.is_some() {
                LaunchedEffect((), async move |_| focus.request_focus());
            }
            VectorIconButtonWithModifier(
                IconKind::Refresh,
                IconButtonSpec::round(palette.surface, palette.accent_text, 36.0),
                Modifier::empty().test_tag("privacy-refresh"),
                move || {
                    if let Some(kind) = active {
                        vm.get().on_load_privacy_setting(kind);
                    } else {
                        vm.get().on_load_privacy_settings();
                    }
                },
            );
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 36.0),
                Modifier::empty().test_tag("privacy-close"),
                move || vm.get().on_close_privacy(),
            );
        },
    );
}

#[composable]
fn PrivacyCategoryList(
    state: PrivacySettingsState,
    selected_kind: cranpose::MutableState<Option<PrivacySettingKind>>,
    return_to: Option<PrivacySettingKind>,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("privacy-category-list"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let focus = remember(FocusRef::new).with(Clone::clone);
            for (kind, rule) in &state.entries {
                let kind = *kind;
                if !state.offers(kind) {
                    continue;
                }
                let allow_n = rule.always_allow_users.len() + rule.always_allow_chats.len();
                let never_n = rule.never_allow_users.len() + rule.never_allow_chats.len();
                let summary = match (allow_n, never_n) {
                    _ if !rule.loaded && state.loading => "Loading…".into(),
                    _ if !rule.loaded => "Unavailable".into(),
                    (count, _) if kind == PrivacySettingKind::FreeMessages => {
                        format!("Extra exceptions: {count}")
                    }
                    (0, 0) => rule.audience.label().to_owned(),
                    (a, 0) => format!("{} (+{a})", rule.audience.label()),
                    (0, n) => format!("{} (-{n})", rule.audience.label()),
                    (a, n) => format!("{} (+{a}, -{n})", rule.audience.label()),
                };
                let state_label = if rule.loaded
                    && kind != PrivacySettingKind::FreeMessages
                    && (allow_n > 0 || never_n > 0)
                {
                    format!(
                        "{}, always allow {allow_n}, never allow {never_n}",
                        rule.audience.label()
                    )
                } else {
                    summary.clone()
                };
                let row = if return_to == Some(kind) {
                    Modifier::empty().focus_requester(focus.as_requester())
                } else {
                    Modifier::empty()
                };
                Column(
                    crate::glass::card(row.fill_max_width(), 12.0, palette)
                        .content_description(kind.label())
                        .semantics(move |config| {
                            config.role = Some(cranpose::SemanticsWidgetRole::Button);
                            config.state_description = Some(state_label.clone());
                        })
                        .clickable(move |_| selected_kind.set(Some(kind)))
                        .padding(12.0)
                        .test_tag(format!("privacy-kind-{}", kind.slug())),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                    move || {
                        Text(
                            kind.label(),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                        Text(
                            summary.clone(),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                        );
                    },
                );
            }
            if return_to.is_some() {
                LaunchedEffect(return_to, async move |_| focus.request_focus());
            }
        },
    );
}

#[composable]
fn PrivacyRuleEditor(
    kind: PrivacySettingKind,
    rule: Arc<PrivacyRuleView>,
    saving: bool,
    dialogs: crate::data::DialogsSlice,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
    let audience = rememberMutableStateOf(|| rule.audience);
    let always_users = rememberMutableStateOf(|| {
        rule.always_allow_users
            .iter()
            .map(|e| e.id)
            .collect::<BTreeSet<i64>>()
    });
    let never_users = rememberMutableStateOf(|| {
        rule.never_allow_users
            .iter()
            .map(|e| e.id)
            .collect::<BTreeSet<i64>>()
    });
    let always_chats = rememberMutableStateOf(|| {
        rule.always_allow_chats
            .iter()
            .map(|e| e.id)
            .collect::<BTreeSet<i64>>()
    });
    let never_chats = rememberMutableStateOf(|| {
        rule.never_allow_chats
            .iter()
            .map(|e| e.id)
            .collect::<BTreeSet<i64>>()
    });
    let picker_bucket = rememberMutableStateOf(|| None::<ExceptionBucket>);

    let free_messages = kind == PrivacySettingKind::FreeMessages;
    let current_audience = if free_messages {
        PrivacyAudience::MyContacts
    } else {
        audience.get()
    };
    let allow_u = always_users.get();
    let never_u = never_users.get();
    let allow_c = always_chats.get();
    let never_c = never_chats.get();

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("privacy-editor"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                match kind {
                    PrivacySettingKind::PhoneNumber => "Who can see my phone number?",
                    PrivacySettingKind::PhoneDiscovery => "Who can find me by my number?",
                    PrivacySettingKind::LastSeen => "Who can see when I was last online?",
                    PrivacySettingKind::Calls => "Who can call me?",
                    PrivacySettingKind::Invites => "Who can add me to groups or channels?",
                    PrivacySettingKind::ProfilePhotos => "Who can see my profile photos?",
                    PrivacySettingKind::Forwards => {
                        "Who can link to my profile in forwarded messages?"
                    }
                    PrivacySettingKind::VoiceMessages => "Who can send me voice or video messages?",
                    PrivacySettingKind::CallPeerToPeer => {
                        "Who can connect directly to me during calls?"
                    }
                    PrivacySettingKind::Bio => "Who can see my bio?",
                    PrivacySettingKind::Birthday => "Who can see my birthday?",
                    PrivacySettingKind::ProfileMusic => "Who can see the songs on my profile?",
                    PrivacySettingKind::GiftDisplay => {
                        "Whose gifts should appear automatically on my profile?"
                    }
                    PrivacySettingKind::FreeMessages => "Who else can message me for free?",
                },
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            if free_messages {
                Text(
                    "When paid messages are on, contacts and people you messaged first can already write for free. Add other people or groups here. Group exceptions apply to first contact through your posts.",
                    Modifier::empty().test_tag("privacy-fee-info"),
                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                );
            } else {
                let audiences = [
                    (PrivacyAudience::Everybody, "privacy-audience-everybody"),
                    (PrivacyAudience::MyContacts, "privacy-audience-contacts"),
                    (PrivacyAudience::Nobody, "privacy-audience-nobody"),
                ]
                .into_iter()
                .filter(|(choice, _)| {
                    kind != PrivacySettingKind::PhoneDiscovery || *choice != PrivacyAudience::Nobody
                })
                .map(|(choice, tag)| (choice, Segment::tagged(choice.label(), tag)));
                ChoiceRow(
                    audiences.collect(),
                    current_audience,
                    palette,
                    move |choice| {
                        audience.set(choice);
                    },
                );
            }
            if kind != PrivacySettingKind::PhoneDiscovery {
                ExceptionSection(
                    if free_messages {
                        "No fee"
                    } else {
                        "Always Allow"
                    },
                    "privacy-add-always",
                    allow_u.len() + allow_c.len(),
                    ExceptionBucket::AlwaysAllow,
                    picker_bucket,
                    palette,
                );
            }
            if !free_messages && kind != PrivacySettingKind::PhoneDiscovery {
                ExceptionSection(
                    "Never Allow",
                    "privacy-add-never",
                    never_u.len() + never_c.len(),
                    ExceptionBucket::NeverAllow,
                    picker_bucket,
                    palette,
                );
            }
            if let Some(bucket) = picker_bucket.get() {
                let target_users = match bucket {
                    ExceptionBucket::AlwaysAllow => always_users,
                    ExceptionBucket::NeverAllow => never_users,
                };
                let opposite_users = match bucket {
                    ExceptionBucket::AlwaysAllow => never_users,
                    ExceptionBucket::NeverAllow => always_users,
                };
                let target_chats = match bucket {
                    ExceptionBucket::AlwaysAllow => always_chats,
                    ExceptionBucket::NeverAllow => never_chats,
                };
                let opposite_chats = match bucket {
                    ExceptionBucket::AlwaysAllow => never_chats,
                    ExceptionBucket::NeverAllow => always_chats,
                };
                PeerExceptionPicker(
                    bucket,
                    SettingsViewModel::privacy_choices(&rule, &dialogs),
                    target_users,
                    opposite_users,
                    target_chats,
                    opposite_chats,
                    palette,
                );
            }

            let original = Arc::clone(&rule);
            let save_allow_u: Vec<i64> = allow_u.iter().copied().collect();
            let save_never_u: Vec<i64> = never_u.iter().copied().collect();
            let save_allow_c: Vec<i64> = allow_c.iter().copied().collect();
            let save_never_c: Vec<i64> = never_c.iter().copied().collect();
            let action = if saving { "Saving…" } else { "Save Privacy" };
            PillButtonEnabled(
                action.to_owned(),
                palette.accent,
                palette.text_on_accent,
                !saving,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("privacy-save")
                    .content_description(action),
                move || {
                    if !saving {
                        vm.get().on_set_privacy_setting(PrivacyRuleUpdate {
                            original: Arc::clone(&original),
                            kind,
                            audience: current_audience,
                            always_allow_users: save_allow_u.clone(),
                            never_allow_users: save_never_u.clone(),
                            always_allow_chats: save_allow_c.clone(),
                            never_allow_chats: save_never_c.clone(),
                        });
                    }
                },
            );
        },
    );
}

#[composable]
fn ExceptionSection(
    title: &'static str,
    tag: &'static str,
    count: usize,
    bucket: ExceptionBucket,
    picker_bucket: cranpose::MutableState<Option<ExceptionBucket>>,
    palette: CrangramPalette,
) {
    let open = picker_bucket.get() == Some(bucket);
    let status = if open { "Expanded" } else { "Collapsed" };
    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
            .content_description(title)
            .semantics(move |config| {
                config.role = Some(cranpose::SemanticsWidgetRole::Button);
                config.state_description = Some(format!("{status}, {count} selected"));
            })
            .clickable(move |_| picker_bucket.set(if open { None } else { Some(bucket) }))
            .padding(10.0)
            .test_tag(tag),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
        move || {
            Text(
                title,
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                if count == 0 {
                    "Add people or groups".to_owned()
                } else {
                    format!("{count} selected")
                },
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
            );
        },
    );
}

#[composable]
fn PeerExceptionPicker(
    bucket: ExceptionBucket,
    choices: Vec<PrivacyPeerEntry>,
    target_users: cranpose::MutableState<BTreeSet<i64>>,
    opposite_users: cranpose::MutableState<BTreeSet<i64>>,
    target_chats: cranpose::MutableState<BTreeSet<i64>>,
    opposite_chats: cranpose::MutableState<BTreeSet<i64>>,
    palette: CrangramPalette,
) {
    let prefix = match bucket {
        ExceptionBucket::AlwaysAllow => "always",
        ExceptionBucket::NeverAllow => "never",
    };
    let selected_u = target_users.get();
    let selected_c = target_chats.get();

    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
            .padding(10.0)
            .test_tag(format!("privacy-picker-{prefix}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for peer in &choices {
                let id = peer.id;
                let (kind, checked, target, opposite) = if peer.is_chat {
                    (
                        "chat",
                        selected_c.contains(&id),
                        target_chats,
                        opposite_chats,
                    )
                } else {
                    (
                        "user",
                        selected_u.contains(&id),
                        target_users,
                        opposite_users,
                    )
                };
                let group = if peer.is_chat { "Group · " } else { "" };
                let label = format!("{group}{}", peer.name);
                let ink = if checked {
                    palette.accent_text
                } else {
                    palette.text_primary
                };
                key((prefix, kind, id), || {
                    CheckPill(
                        label,
                        checked,
                        if checked {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        ink,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("privacy-{prefix}-{kind}-{id}")),
                        move || {
                            if checked {
                                target.update(|peers| {
                                    peers.remove(&id);
                                });
                            } else {
                                opposite.update(|peers| {
                                    peers.remove(&id);
                                });
                                target.update(|peers| {
                                    peers.insert(id);
                                });
                            }
                        },
                    )
                });
            }
        },
    );
}
