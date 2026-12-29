// Privacy rules and per-peer exception editor opened from Settings -> Privacy (`A06`).

use std::collections::BTreeSet;

use crangram_client::{
    ChatId, PrivacyAudience, PrivacyRuleUpdate, PrivacyRuleView, PrivacySettingKind,
    PrivacySettingsState,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, VerticalAlignment, composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{CrangramVerticalScrollbar, PillButton, glass_modal_modifier},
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
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close_privacy(),
        move || {
            let state = privacy.clone();
            let dialogs_snap = dialogs.clone();
            let active = selected_kind.get();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("privacy-sheet")
                        .width_in(300.0, 460.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let state_col = state.clone();
                    let dialogs_col = dialogs_snap.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            PrivacyHeader(active, state_col.loading, selected_kind, palette, vm);
                            if let Some(err) = state_col.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("privacy-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(kind) = active {
                                let rule = state_col.rule(kind).cloned().unwrap_or_default();
                                PrivacyRuleEditor(
                                    kind,
                                    rule,
                                    state_col.saving,
                                    dialogs_col.clone(),
                                    palette,
                                    vm,
                                );
                            } else {
                                PrivacyCategoryList(state_col.clone(), selected_kind, palette);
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
        },
    );
}

#[composable]
fn PrivacyHeader(
    active: Option<PrivacySettingKind>,
    loading: bool,
    selected_kind: cranpose::MutableState<Option<PrivacySettingKind>>,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        if active.is_some() {
                            "← Categories"
                        } else {
                            "← Settings"
                        },
                        Modifier::empty()
                            .clickable(move |_| {
                                if active.is_some() {
                                    selected_kind.set(None);
                                } else {
                                    vm.get().on_close_privacy();
                                }
                            })
                            .test_tag("privacy-back"),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                    Text(
                        active.map_or("Privacy", PrivacySettingKind::label),
                        Modifier::empty(),
                        text_style(16.5, FontWeight::BOLD, palette.text_primary),
                    );
                },
            );
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PillButton(
                        if loading { "Loading…" } else { "Refresh" }.to_owned(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().test_tag("privacy-refresh"),
                        move || {
                            if let Some(kind) = active {
                                vm.get().on_load_privacy_setting(kind);
                            } else {
                                vm.get().on_load_privacy_settings();
                            }
                        },
                    );
                    VectorIconButton(
                        IconKind::Close,
                        IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                        move || vm.get().on_close_privacy(),
                    );
                },
            );
        },
    );
}

#[composable]
fn PrivacyCategoryList(
    state: PrivacySettingsState,
    selected_kind: cranpose::MutableState<Option<PrivacySettingKind>>,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("privacy-category-list"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            for (kind, rule) in state.entries.clone() {
                let allow_n = rule.always_allow_users.len() + rule.always_allow_chats.len();
                let never_n = rule.never_allow_users.len() + rule.never_allow_chats.len();
                let summary = match (allow_n, never_n) {
                    (0, 0) => rule.audience.label().to_owned(),
                    (a, 0) => format!("{} (+{a})", rule.audience.label()),
                    (0, n) => format!("{} (-{n})", rule.audience.label()),
                    (a, n) => format!("{} (+{a}, -{n})", rule.audience.label()),
                };
                Row(
                    crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
                        .clickable(move |_| selected_kind.set(Some(kind)))
                        .padding(12.0)
                        .test_tag(format!("privacy-kind-{}", kind.slug())),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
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
        },
    );
}

#[composable]
fn PrivacyRuleEditor(
    kind: PrivacySettingKind,
    rule: PrivacyRuleView,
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

    let current_audience = audience.get();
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
                "Who can access this setting?",
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(8.0),
                move || {
                    for (choice, tag) in [
                        (PrivacyAudience::Everybody, "privacy-audience-everybody"),
                        (PrivacyAudience::MyContacts, "privacy-audience-contacts"),
                        (PrivacyAudience::Nobody, "privacy-audience-nobody"),
                    ] {
                        let active = current_audience == choice;
                        PillButton(
                            choice.label().to_owned(),
                            if active {
                                palette.accent
                            } else {
                                palette.surface
                            },
                            if active {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().test_tag(tag),
                            move || audience.set(choice),
                        );
                    }
                },
            );

            ExceptionSection(
                "Always Allow",
                "privacy-add-always",
                allow_u.len() + allow_c.len(),
                ExceptionBucket::AlwaysAllow,
                picker_bucket,
                palette,
            );
            ExceptionSection(
                "Never Allow",
                "privacy-add-never",
                never_u.len() + never_c.len(),
                ExceptionBucket::NeverAllow,
                picker_bucket,
                palette,
            );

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
                    dialogs.clone(),
                    target_users,
                    opposite_users,
                    target_chats,
                    opposite_chats,
                    palette,
                );
            }

            let save_allow_u: Vec<i64> = allow_u.iter().copied().collect();
            let save_never_u: Vec<i64> = never_u.iter().copied().collect();
            let save_allow_c: Vec<i64> = allow_c.iter().copied().collect();
            let save_never_c: Vec<i64> = never_c.iter().copied().collect();
            PillButton(
                if saving { "Saving…" } else { "Save Privacy" }.to_owned(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().fill_max_width().test_tag("privacy-save"),
                move || {
                    if !saving {
                        vm.get().on_set_privacy_setting(PrivacyRuleUpdate {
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
    Row(
        crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
            .clickable(move |_| picker_bucket.set(if open { None } else { Some(bucket) }))
            .padding(10.0)
            .test_tag(tag),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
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
    dialogs: crate::data::DialogsSlice,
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

    let mut users: Vec<(i64, String)> = dialogs
        .contacts
        .iter()
        .map(|c| (c.user_id, c.name.clone()))
        .collect();
    for d in dialogs.dialogs.iter() {
        if let ChatId::User(uid) = d.id
            && !users.iter().any(|(id, _)| *id == uid)
        {
            users.push((uid, d.title.clone()));
        }
    }
    let chats: Vec<(i64, String)> = dialogs
        .dialogs
        .iter()
        .filter_map(|d| match d.id {
            ChatId::Group(id) | ChatId::Channel(id) => Some((id, d.title.clone())),
            _ => None,
        })
        .collect();

    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
            .padding(10.0)
            .test_tag(format!("privacy-picker-{prefix}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for (uid, name) in users.clone() {
                let checked = selected_u.contains(&uid);
                let label = if checked { format!("✓ {name}") } else { name };
                PillButton(
                    label,
                    if checked {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if checked {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("privacy-{prefix}-user-{uid}")),
                    move || {
                        let mut next = target_users.get();
                        if !next.remove(&uid) {
                            next.insert(uid);
                            let mut opp = opposite_users.get();
                            if opp.remove(&uid) {
                                opposite_users.set(opp);
                            }
                        }
                        target_users.set(next);
                    },
                );
            }
            for (cid, title) in chats.clone() {
                let checked = selected_c.contains(&cid);
                let label = if checked {
                    format!("✓ Group: {title}")
                } else {
                    format!("Group: {title}")
                };
                PillButton(
                    label,
                    if checked {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if checked {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("privacy-{prefix}-chat-{cid}")),
                    move || {
                        let mut next = target_chats.get();
                        if !next.remove(&cid) {
                            next.insert(cid);
                            let mut opp = opposite_chats.get();
                            if opp.remove(&cid) {
                                opposite_chats.set(opp);
                            }
                        }
                        target_chats.set(next);
                    },
                );
            }
        },
    );
}
