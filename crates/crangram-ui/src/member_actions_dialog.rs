//! Liquid Glass group/channel member search, invite picker, privacy-restriction banner,
//! and 2-step member removal modal (`G04`).

use crangram_client::{
    ChatId, ContactSummary, GroupMemberEntry, GroupMemberRole, MemberActionsState,
    MemberSearchFilter,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::MemberActionsViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterChipTone {
    Active,
    Idle,
}

#[derive(Clone, Copy)]
struct MembersModalContext {
    scroll: ScrollState,
    show_invite_picker: cranpose::prelude::MutableState<bool>,
    confirm_remove: cranpose::prelude::MutableState<Option<i64>>,
    vm: Handle<MemberActionsViewModel>,
    palette: CrangramPalette,
}

#[composable]
pub(crate) fn MemberActionsDialog(
    vm: Handle<MemberActionsViewModel>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let Some(chat) = state.chat else {
        return;
    };
    let contacts = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get()
        .contacts;
    let on_close = Callback::new(move || vm.get().on_close());
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let show_invite_picker = rememberMutableStateOf(|| false);
    let confirm_remove = rememberMutableStateOf(|| Option::<i64>::None);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let contacts = std::sync::Arc::clone(&contacts);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = state.clone();
            let contacts = std::sync::Arc::clone(&contacts);
            let close_outer = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 500.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(300.0, 640.0)
                .padding(16.0)
                .test_tag("member-actions-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_hdr = close_outer.clone();
                    let total = state.total_count;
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
                                    VectorIcon(IconKind::Search, palette.accent_text, 18.0);
                                    Text(
                                        if total > 0 {
                                            format!("Members ({total})")
                                        } else {
                                            "Members".to_owned()
                                        },
                                        Modifier::empty(),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                },
                            );
                            let close_btn = close_hdr.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("members-close"),
                                move || close_btn.call(),
                            );
                        },
                    );

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("members-error"),
                            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }
                    if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("members-status"),
                            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    if !state.loaded {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_vertical(20.0)
                                .test_tag("members-loading"),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                if state.loading {
                                    VectorIcon(IconKind::Refresh, palette.accent_text, 16.0);
                                }
                                Text(
                                    if state.loading {
                                        "Loading members…"
                                    } else {
                                        "Members unavailable — retry after reconnecting."
                                    },
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            },
                        );
                    } else {
                        let loaded_state = state.clone();
                        let loaded_contacts = std::sync::Arc::clone(&contacts);
                        let modal_ctx = MembersModalContext {
                            scroll,
                            show_invite_picker,
                            confirm_remove,
                            vm,
                            palette,
                        };
                        key(chat, move || {
                            LoadedMembersBody(
                                chat,
                                loaded_state.clone(),
                                loaded_contacts.as_ref(),
                                modal_ctx,
                            );
                        });
                    }
                },
            );
        });
    });
}

#[composable]
fn LoadedMembersBody(
    chat: ChatId,
    state: MemberActionsState,
    contacts: &[ContactSummary],
    ctx: MembersModalContext,
) {
    let MembersModalContext {
        scroll,
        show_invite_picker,
        confirm_remove,
        vm,
        palette,
    } = ctx;
    let initial_query = state.query.clone();
    let query_field = remember(|| TextFieldState::new(initial_query)).with(|s| *s);
    let query_now = query_field.text();
    let filter = state.filter;
    let invite_open = show_invite_picker.get();

    let invitable: Vec<ContactSummary> = contacts
        .iter()
        .filter(|ct| !state.members.iter().any(|m| m.user_id == ct.user_id))
        .cloned()
        .collect();

    Column(
        Modifier::empty()
            .fill_max_width()
            .weight(1.0)
            .vertical_scroll(scroll, false),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let state = state.clone();
            let q_all = query_now.clone();
            let q_adm = query_now.clone();
            let q_submit = query_now.clone();
            let invitable_list = invitable.clone();

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let q1 = q_all.clone();
                    let q2 = q_adm.clone();
                    FilterChip(
                        "All Members",
                        if filter == MemberSearchFilter::AllMembers {
                            FilterChipTone::Active
                        } else {
                            FilterChipTone::Idle
                        },
                        "members-filter-all",
                        palette,
                        Callback::new(move || {
                            vm.get()
                                .on_search(chat, MemberSearchFilter::AllMembers, q1.clone());
                        }),
                    );
                    FilterChip(
                        "Admins",
                        if filter == MemberSearchFilter::Administrators {
                            FilterChipTone::Active
                        } else {
                            FilterChipTone::Idle
                        },
                        "members-filter-admins",
                        palette,
                        Callback::new(move || {
                            vm.get().on_search(
                                chat,
                                MemberSearchFilter::Administrators,
                                q2.clone(),
                            );
                        }),
                    );
                },
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let q_go = q_submit.clone();
                    StyledTextField(
                        query_field,
                        InputFieldSpec::single_line("Search by name or @username"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("members-search-input"),
                        palette,
                    );
                    PillButtonEnabled(
                        "Search".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !state.loading,
                        Modifier::empty().test_tag("members-search-submit"),
                        move || vm.get().on_search(chat, filter, q_go.clone()),
                    );
                },
            );

            if !state.can_invite_members && !state.can_remove_members {
                Text(
                    "Read-only view: you do not have permission to invite or remove members.",
                    Modifier::empty().test_tag("members-readonly-notice"),
                    text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                );
            }

            if state.can_invite_members {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        PillButtonEnabled(
                            if invite_open {
                                "Hide Invite Picker"
                            } else {
                                "Invite from Contacts"
                            }
                            .to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            !state.busy,
                            Modifier::empty().test_tag("members-invite-toggle"),
                            move || show_invite_picker.set(!invite_open),
                        );
                    },
                );

                if invite_open {
                    InvitePickerCard(chat, &invitable_list, state.busy, vm, palette);
                }
            }

            if !state.privacy_restrictions.is_empty() {
                let restrictions = state.privacy_restrictions.clone();
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface_elevated)
                        .rounded_corners(12.0)
                        .padding(10.0)
                        .test_tag("members-privacy-notice"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        Text(
                            "Invite Privacy Restrictions",
                            Modifier::empty(),
                            text_style(12.5, FontWeight::SEMI_BOLD, palette.danger_red),
                        );
                        for item in restrictions.iter().cloned() {
                            let line = if item.premium_would_allow_invite {
                                format!("{} — {} (Premium or invite link)", item.name, item.reason)
                            } else {
                                format!("{} — {}", item.name, item.reason)
                            };
                            Text(
                                line,
                                Modifier::empty()
                                    .test_tag(format!("members-privacy-item-{}", item.user_id)),
                                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                            );
                        }
                    },
                );
            }

            if state.members.is_empty() {
                Text(
                    "No matching members found.",
                    Modifier::empty().test_tag("members-empty"),
                    text_style(13.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                let can_remove_any = state.can_remove_members;
                for entry in state.members.iter().cloned() {
                    key(entry.user_id, move || {
                        MemberRow(
                            chat,
                            entry.clone(),
                            RowRemovalAccess {
                                can_remove: can_remove_any && entry.removable,
                                busy: state.busy,
                            },
                            confirm_remove,
                            vm,
                            palette,
                        );
                    });
                }
            }

            if state.has_more {
                let loading_more = state.loading_more;
                PillButtonEnabled(
                    if loading_more {
                        "Loading more…"
                    } else {
                        "Load more members"
                    }
                    .to_owned(),
                    palette.surface,
                    palette.accent_text,
                    !loading_more,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("members-load-more"),
                    move || vm.get().on_load_more(chat),
                );
            }
        },
    );
}

#[composable]
fn InvitePickerCard(
    chat: ChatId,
    invitable: &[ContactSummary],
    busy: bool,
    vm: Handle<MemberActionsViewModel>,
    palette: CrangramPalette,
) {
    let items: Vec<ContactSummary> = invitable.to_vec();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("members-invite-picker"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if items.is_empty() {
                Text(
                    "No additional contacts available to invite.",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::NORMAL, palette.text_muted),
                );
                return;
            }
            for ct in items.iter().cloned() {
                let uid = ct.user_id;
                let name = ct.name;
                key(uid, move || {
                    let row_name = name.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            TextWithOptions(
                                row_name.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                                single_line_options(),
                            );
                            PillButtonEnabled(
                                "Invite".to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                !busy,
                                Modifier::empty().test_tag(format!("members-invite-pick-{uid}")),
                                move || vm.get().on_invite(chat, vec![uid]),
                            );
                        },
                    );
                });
            }
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RowRemovalAccess {
    can_remove: bool,
    busy: bool,
}

#[composable]
fn MemberRow(
    chat: ChatId,
    entry: GroupMemberEntry,
    access: RowRemovalAccess,
    confirm_remove: cranpose::prelude::MutableState<Option<i64>>,
    vm: Handle<MemberActionsViewModel>,
    palette: CrangramPalette,
) {
    let uid = entry.user_id;
    let confirming = confirm_remove.get() == Some(uid);
    let is_basic_group = matches!(chat, ChatId::Group(_));
    let badge = if !entry.rank.is_empty() {
        entry.rank.clone()
    } else {
        match entry.role {
            GroupMemberRole::Creator => "Owner".to_owned(),
            GroupMemberRole::Admin => "Admin".to_owned(),
            GroupMemberRole::Member => String::new(),
        }
    };
    let subtitle = entry
        .username
        .as_deref()
        .map(|u| format!("@{u}"))
        .unwrap_or_default();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("members-row-{uid}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let name_txt = entry.name.clone();
            let sub_txt = subtitle.clone();
            let badge_txt = badge.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let n = name_txt.clone();
                    let s = sub_txt.clone();
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            TextWithOptions(
                                n.clone(),
                                Modifier::empty(),
                                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            if !s.is_empty() {
                                TextWithOptions(
                                    s.clone(),
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                                    single_line_options(),
                                );
                            }
                        },
                    );
                    if !badge_txt.is_empty() {
                        Text(
                            badge_txt.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                    }
                },
            );

            if access.can_remove {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        if confirming {
                            PillButton(
                                "Confirm Remove".to_owned(),
                                palette.danger_red,
                                palette.text_on_accent,
                                Modifier::empty().test_tag(format!("members-remove-confirm-{uid}")),
                                move || {
                                    confirm_remove.set(None);
                                    vm.get().on_remove_keep_history(chat, uid);
                                },
                            );
                            if is_basic_group {
                                PillButton(
                                    "Remove & Clear".to_owned(),
                                    palette.danger_red,
                                    palette.text_on_accent,
                                    Modifier::empty()
                                        .test_tag(format!("members-remove-revoke-{uid}")),
                                    move || {
                                        confirm_remove.set(None);
                                        vm.get().on_remove_revoke_history(chat, uid);
                                    },
                                );
                            }
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag(format!("members-remove-cancel-{uid}")),
                                move || confirm_remove.set(None),
                            );
                        } else {
                            PillButtonEnabled(
                                "Remove".to_owned(),
                                palette.surface,
                                palette.danger_red,
                                !access.busy,
                                Modifier::empty().test_tag(format!("members-remove-{uid}")),
                                move || confirm_remove.set(Some(uid)),
                            );
                        }
                    },
                );
            }
        },
    );
}

#[composable]
fn FilterChip(
    label: &str,
    tone: FilterChipTone,
    tag: &'static str,
    palette: CrangramPalette,
    on_click: Callback,
) {
    let bg = match tone {
        FilterChipTone::Active => palette.accent,
        FilterChipTone::Idle => palette.surface_elevated,
    };
    let fg = match tone {
        FilterChipTone::Active => palette.text_on_accent,
        FilterChipTone::Idle => palette.text_primary,
    };
    let text_owned = label.to_owned();
    Box(
        crate::glass::pill(
            Modifier::empty()
                .test_tag(tag)
                .clickable(move |_: Point| on_click.call())
                .padding_symmetric(12.0, 6.0),
            bg,
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                text_owned.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, fg),
            );
        },
    );
}
