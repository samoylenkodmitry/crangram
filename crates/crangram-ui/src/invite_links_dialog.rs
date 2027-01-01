// Group/channel invite link management and pending join request review modal (`G06`).

use crangram_client::{
    ChatId, ChatInviteLinkView, ChatInvitesState, CreateInviteLinkSpec, EditInviteLinkSpec,
    JoinRequestDecision, PendingJoinRequestView,
};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, ImeAction, LinearArrangement, Modifier, Row,
        RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        remember, rememberKeyed, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{CollectFlow, Handle, snapshotFlow};
use cranpose_services::unix_time_secs;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{ChatInvitesViewModel, search_queries},
    switch_row::{ChoiceRow, SwitchLabel, SwitchRow},
    tab_lens::Segment,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, ConfirmActionRow, CrangramVerticalScrollbar, InputFieldSpec, PillButton,
        SearchInput, StyledSearchField, StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum InvitesTab {
    Links,
    Requests,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpiryChoice {
    Never,
    OneHour,
    OneDay,
    OneWeek,
}

impl ExpiryChoice {
    const ALL: [Self; 4] = [Self::Never, Self::OneHour, Self::OneDay, Self::OneWeek];

    const fn label(self) -> &'static str {
        match self {
            Self::Never => "No expiry",
            Self::OneHour => "1 hour",
            Self::OneDay => "1 day",
            Self::OneWeek => "7 days",
        }
    }

    const fn tag(self) -> &'static str {
        match self {
            Self::Never => "invites-expire-never",
            Self::OneHour => "invites-expire-1h",
            Self::OneDay => "invites-expire-1d",
            Self::OneWeek => "invites-expire-7d",
        }
    }

    fn to_timestamp(self) -> Option<i32> {
        let now = unix_time_secs() as i32;
        match self {
            Self::Never => None,
            Self::OneHour => Some(now.saturating_add(3_600)),
            Self::OneDay => Some(now.saturating_add(86_400)),
            Self::OneWeek => Some(now.saturating_add(604_800)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LimitChoice {
    Unlimited,
    One,
    Ten,
    Hundred,
}

impl LimitChoice {
    const ALL: [Self; 4] = [Self::Unlimited, Self::One, Self::Ten, Self::Hundred];

    const fn label(self) -> &'static str {
        match self {
            Self::Unlimited => "No limit",
            Self::One => "1 user",
            Self::Ten => "10 users",
            Self::Hundred => "100 users",
        }
    }

    const fn tag(self) -> &'static str {
        match self {
            Self::Unlimited => "invites-limit-none",
            Self::One => "invites-limit-1",
            Self::Ten => "invites-limit-10",
            Self::Hundred => "invites-limit-100",
        }
    }

    const fn value(self) -> Option<i32> {
        match self {
            Self::Unlimited => None,
            Self::One => Some(1),
            Self::Ten => Some(10),
            Self::Hundred => Some(100),
        }
    }
}

#[composable]
pub(crate) fn ChatInvitesDialog(
    state: ChatInvitesState,
    vm: Handle<ChatInvitesViewModel>,
    palette: CrangramPalette,
) {
    let tab = rememberMutableStateOf(|| InvitesTab::Links);
    let show_create = rememberMutableStateOf(|| false);
    let title_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let expiry = rememberMutableStateOf(|| ExpiryChoice::Never);
    let limit = rememberMutableStateOf(|| LimitChoice::Unlimited);
    let request_needed = rememberMutableStateOf(|| false);
    let confirm_revoke = rememberMutableStateOf(|| None::<String>);
    let confirm_delete = rememberMutableStateOf(|| None::<String>);
    let search = rememberKeyed((state.chat, state.request_link.is_some()), |_| {
        SearchInput::new(&state.request_query)
    });
    let scroll = rememberKeyed(
        (state.chat, tab.get(), state.request_link.is_some()),
        |_| ScrollState::new(0.0),
    );

    let chat = state.chat;
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close(),
        move || {
            let snap = state.clone();
            let active_tab = tab.get();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("chat-invites-sheet")
                        .width_in(310.0, 460.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let s = snap.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Invite Links & Requests",
                                        Modifier::empty().weight(1.0),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                6.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            PillButton(
                                                if s.loading { "Loading…" } else { "Refresh" }
                                                    .to_owned(),
                                                palette.surface,
                                                palette.accent_text,
                                                Modifier::empty().test_tag("invites-refresh"),
                                                move || vm.get().on_open(chat),
                                            );
                                            VectorIconButton(
                                                IconKind::Close,
                                                IconButtonSpec::round(
                                                    palette.surface,
                                                    palette.text_secondary,
                                                    32.0,
                                                ),
                                                move || vm.get().on_close(),
                                            );
                                        },
                                    );
                                },
                            );

                            let active_count = s.active_links.len();
                            let req_count = s
                                .pending_requests_total
                                .max(s.pending_requests.len() as i32);
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    PillButton(
                                        format!("Links ({active_count})"),
                                        if active_tab == InvitesTab::Links {
                                            palette.accent
                                        } else {
                                            palette.surface
                                        },
                                        if active_tab == InvitesTab::Links {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_primary
                                        },
                                        Modifier::empty().weight(1.0).test_tag("invites-tab-links"),
                                        move || tab.set(InvitesTab::Links),
                                    );
                                    PillButton(
                                        format!("Requests ({req_count})"),
                                        if active_tab == InvitesTab::Requests {
                                            palette.accent
                                        } else {
                                            palette.surface
                                        },
                                        if active_tab == InvitesTab::Requests {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_primary
                                        },
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("invites-tab-requests"),
                                        move || tab.set(InvitesTab::Requests),
                                    );
                                },
                            );

                            if let Some(err) = s.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("invites-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            } else if let Some(msg) = s.status_message.clone() {
                                Text(
                                    msg,
                                    Modifier::empty().test_tag("invites-status"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            match active_tab {
                                InvitesTab::Links => {
                                    CreateInviteSection(
                                        chat,
                                        s.busy,
                                        show_create,
                                        title_state,
                                        expiry,
                                        limit,
                                        request_needed,
                                        vm,
                                        palette,
                                    );
                                    InviteLinksSection(
                                        chat,
                                        &s,
                                        tab,
                                        confirm_revoke,
                                        confirm_delete,
                                        vm,
                                        palette,
                                    );
                                }
                                InvitesTab::Requests => {
                                    JoinRequestsSection(chat, &s, search, vm, palette);
                                }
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
#[expect(
    clippy::too_many_arguments,
    reason = "form state bindings for invite creation"
)]
fn CreateInviteSection(
    chat: ChatId,
    busy: bool,
    show_create: cranpose::MutableState<bool>,
    title_state: TextFieldState,
    expiry: cranpose::MutableState<ExpiryChoice>,
    limit: cranpose::MutableState<LimitChoice>,
    request_needed: cranpose::MutableState<bool>,
    vm: Handle<ChatInvitesViewModel>,
    palette: CrangramPalette,
) {
    let open = show_create.get();
    PillButton(
        if open {
            "Hide New Invite Form"
        } else {
            "+ Create New Invite Link"
        }
        .to_owned(),
        palette.accent_soft,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("invites-create-toggle"),
        move || show_create.set(!open),
    );
    if !open {
        return;
    }
    let approval = request_needed.get();
    let cur_expiry = expiry.get();
    let cur_limit = limit.get();
    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
            .padding(12.0)
            .test_tag("invites-create-form"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            StyledTextField(
                title_state,
                InputFieldSpec::single_line("Link name (optional)")
                    .with_ime_action(ImeAction::Done),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("invites-title-input"),
                palette,
            );
            SwitchRow(
                SwitchLabel::new("Admin approval", "invites-approval-toggle"),
                approval,
                palette,
                move |is_needed| {
                    request_needed.set(is_needed);
                    if is_needed {
                        limit.set(LimitChoice::Unlimited);
                    }
                },
            );
            Text(
                "Expiration",
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            let choices = ExpiryChoice::ALL
                .map(|choice| (choice, Segment::tagged(choice.label(), choice.tag())));
            ChoiceRow(choices.to_vec(), cur_expiry, palette, move |choice| {
                expiry.set(choice)
            });
            if !approval {
                Text(
                    "Usage Limit",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                );
                let choices = LimitChoice::ALL
                    .map(|choice| (choice, Segment::tagged(choice.label(), choice.tag())));
                ChoiceRow(choices.to_vec(), cur_limit, palette, move |choice| {
                    limit.set(choice)
                });
            }
            PillButton(
                if busy { "Creating…" } else { "Create Link" }.to_owned(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("invites-create-submit"),
                move || {
                    if !busy {
                        let title = title_state.text();
                        vm.get().on_create(CreateInviteLinkSpec {
                            chat,
                            title: (!title.trim().is_empty()).then_some(title),
                            expire_date: cur_expiry.to_timestamp(),
                            usage_limit: if approval { None } else { cur_limit.value() },
                            request_needed: approval,
                        });
                        show_create.set(false);
                    }
                },
            );
        },
    );
}

#[composable]
fn InviteLinksSection(
    chat: ChatId,
    state: &ChatInvitesState,
    tab: cranpose::MutableState<InvitesTab>,
    confirm_revoke: cranpose::MutableState<Option<String>>,
    confirm_delete: cranpose::MutableState<Option<String>>,
    vm: Handle<ChatInvitesViewModel>,
    palette: CrangramPalette,
) {
    let busy = state.busy;
    let loading_more = state.loading_more;
    if state.active_links.is_empty() && state.revoked_links.is_empty() {
        Text(
            "No invite links loaded yet.",
            Modifier::empty().padding_vertical(8.0),
            text_style(13.0, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }
    if !state.active_links.is_empty() {
        Text(
            "Active Links",
            Modifier::empty(),
            text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
        );
        for (idx, item) in state.active_links.iter().cloned().enumerate() {
            let review = (item.request_needed || item.requested > 0).then(|| item.link.clone());
            InviteLinkRow(
                chat,
                idx,
                item,
                busy,
                confirm_revoke,
                confirm_delete,
                vm,
                palette,
            );
            if let Some(link) = review {
                PillButton(
                    "Review requests for this link".into(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("invite-review-{idx}")),
                    move || {
                        if !busy {
                            vm.get().on_review_invite(chat, Some(link.clone()));
                            tab.set(InvitesTab::Requests);
                        }
                    },
                );
            }
        }
        if state.has_more_active {
            PillButton(
                if loading_more {
                    "Loading more…"
                } else {
                    "Load more active links"
                }
                .to_owned(),
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("invites-load-more-active"),
                move || {
                    if !loading_more {
                        vm.get().on_load_more_active_links(chat);
                    }
                },
            );
        }
    }
    if !state.revoked_links.is_empty() {
        Text(
            "Revoked Links",
            Modifier::empty().padding_each(0.0, 4.0, 0.0, 0.0),
            text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
        );
        for (idx, item) in state.revoked_links.iter().cloned().enumerate() {
            InviteLinkRow(
                chat,
                idx,
                item,
                busy,
                confirm_revoke,
                confirm_delete,
                vm,
                palette,
            );
        }
        if state.has_more_revoked {
            PillButton(
                if loading_more {
                    "Loading more…"
                } else {
                    "Load more revoked links"
                }
                .to_owned(),
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("invites-load-more-revoked"),
                move || {
                    if !loading_more {
                        vm.get().on_load_more_revoked_links(chat);
                    }
                },
            );
        }
    }
}

#[composable]
#[expect(
    clippy::too_many_arguments,
    reason = "row actions and keyed confirmations"
)]
fn InviteLinkRow(
    chat: ChatId,
    idx: usize,
    item: ChatInviteLinkView,
    busy: bool,
    confirm_revoke: cranpose::MutableState<Option<String>>,
    confirm_delete: cranpose::MutableState<Option<String>>,
    vm: Handle<ChatInvitesViewModel>,
    palette: CrangramPalette,
) {
    let link_url = item.link.clone();
    let title = item.title.clone().unwrap_or_else(|| {
        if item.permanent {
            "Primary Invite Link".to_owned()
        } else {
            format!("Invite Link #{}", idx + 1)
        }
    });
    let mut badges = Vec::new();
    if item.request_needed {
        badges.push("Approval".to_owned());
    }
    if let Some(limit) = item.usage_limit {
        badges.push(format!("{}/{limit} used", item.usage));
    } else if item.usage > 0 {
        badges.push(format!("{} joined", item.usage));
    }
    if item.requested > 0 {
        badges.push(format!("{} pending", item.requested));
    }
    if item.expire_date.is_some() {
        badges.push("Expires".to_owned());
    }
    let meta = if badges.is_empty() {
        "Unlimited".to_owned()
    } else {
        badges.join(" · ")
    };

    let revoked = item.revoked;
    let is_confirming_revoke = confirm_revoke.get().as_deref() == Some(link_url.as_str());
    let is_confirming_delete = confirm_delete.get().as_deref() == Some(link_url.as_str());
    let tag_prefix = if revoked { "revoked" } else { "active" };

    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
            .padding(10.0)
            .test_tag(format!("invite-{tag_prefix}-{idx}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let t = title.clone();
            let u = link_url.clone();
            let m = meta.clone();
            TextWithOptions(
                t,
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            TextWithOptions(
                u,
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.accent_text),
                single_line_options(),
            );
            Text(
                m,
                Modifier::empty(),
                text_style(11.5, FontWeight::MEDIUM, palette.text_muted),
            );
            if revoked {
                if is_confirming_delete {
                    let del_link = link_url.clone();
                    ConfirmActionRow(
                        "Delete revoked link permanently?",
                        "Confirm Delete Link",
                        palette,
                        move || {
                            vm.get().on_delete_revoked(chat, del_link.clone());
                            confirm_delete.set(None);
                        },
                        move || confirm_delete.set(None),
                    );
                } else {
                    let target = link_url.clone();
                    PillButton(
                        "Delete".to_owned(),
                        palette.surface,
                        palette.danger_red,
                        Modifier::empty().test_tag(format!("invite-delete-{idx}")),
                        move || {
                            if !busy {
                                confirm_delete.set(Some(target.clone()));
                            }
                        },
                    );
                }
            } else if is_confirming_revoke {
                let rev_link = link_url.clone();
                let orig_title = item.title.clone();
                let orig_exp = item.expire_date;
                let orig_lim = item.usage_limit;
                let orig_req = item.request_needed;
                ConfirmActionRow(
                    "Revoke this invite link?",
                    "Confirm Revoke",
                    palette,
                    move || {
                        vm.get().on_edit(EditInviteLinkSpec {
                            chat,
                            link: rev_link.clone(),
                            title: orig_title.clone(),
                            expire_date: orig_exp,
                            usage_limit: orig_lim,
                            request_needed: orig_req,
                            revoke: true,
                        });
                        confirm_revoke.set(None);
                    },
                    move || confirm_revoke.set(None),
                );
            } else {
                let copy_link = link_url.clone();
                let rev_target = link_url.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        let c_url = copy_link.clone();
                        PillButton(
                            "Copy".to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag(format!("invite-copy-{idx}")),
                            move || {
                                clipboard_write_text(&c_url);
                            },
                        );
                        let r_url = rev_target.clone();
                        PillButton(
                            "Revoke".to_owned(),
                            palette.surface,
                            palette.danger_red,
                            Modifier::empty().test_tag(format!("invite-revoke-{idx}")),
                            move || {
                                if !busy {
                                    confirm_revoke.set(Some(r_url.clone()));
                                }
                            },
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn JoinRequestsSection(
    chat: ChatId,
    state: &ChatInvitesState,
    search: SearchInput,
    vm: Handle<ChatInvitesViewModel>,
    palette: CrangramPalette,
) {
    let busy = !state.can_review_requests();
    let loading_more = state.loading_more || state.loading || state.busy;
    if let Some(link) = &state.request_link {
        let title = state
            .active_links
            .iter()
            .find(|row| row.link == *link)
            .and_then(|row| row.title.as_deref());
        Text(
            title.map_or_else(|| link.clone(), |name| format!("{name} · {link}")),
            Modifier::empty()
                .fill_max_width()
                .test_tag("join-request-invite"),
            text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
        );
        let changing = state.busy;
        PillButton(
            "Show all requests".into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("join-request-clear-invite"),
            move || {
                if !changing {
                    vm.get().on_review_invite(chat, None);
                }
            },
        );
    } else {
        CollectFlow(
            chat,
            search_queries(snapshotFlow(move || search.query())),
            move |query| vm.get().on_search_requests(chat, query),
        );
        StyledSearchField(
            search,
            "Search requests".into(),
            None,
            Modifier::empty()
                .fill_max_width()
                .test_tag("join-request-search"),
            palette,
            Some(Callback::new(move || {
                search.field.set_text("");
            })),
            Some(Callback::new(move || {
                vm.get().on_search_requests(chat, search.field.text());
            })),
        );
    }
    let waiting = state.request_link.is_none()
        && search
            .field
            .with_text(|text| text.trim() != state.request_query);
    let filtered = !state.request_query.is_empty();
    if waiting || state.pending_requests.is_empty() {
        let message = if waiting || state.loading {
            "Loading requests…"
        } else if state.error.is_some() {
            return;
        } else if filtered {
            "No matching requests."
        } else {
            "No pending join requests."
        };
        Text(
            message,
            Modifier::empty()
                .padding_vertical(12.0)
                .test_tag("join-requests-empty"),
            text_style(13.0, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }

    if !filtered && !busy {
        BulkJoinActions(
            chat,
            state.request_link.clone(),
            state.request_review(),
            vm,
            palette,
        );
    }

    for req in state.pending_requests.iter().cloned() {
        JoinRequestRow(chat, req, busy, vm, palette);
    }

    if state.has_more_requests {
        PillButton(
            if loading_more {
                "Loading more…"
            } else {
                "Load more requests"
            }
            .to_owned(),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("invites-load-more-requests"),
            move || {
                if !loading_more {
                    vm.get().on_load_more_requests(chat);
                }
            },
        );
    }
}

#[composable]
fn BulkJoinActions(
    chat: ChatId,
    link: Option<String>,
    review: crangram_client::JoinRequestReview,
    vm: Handle<ChatInvitesViewModel>,
    palette: CrangramPalette,
) {
    let confirm_bulk = rememberKeyed((chat, link.clone(), review), |_| {
        cranpose::prelude::mutableStateOf(None::<JoinRequestDecision>)
    });
    if let Some(decision) = confirm_bulk.get() {
        let (action, button, fill, foreground) = match decision {
            JoinRequestDecision::Approve => (
                "Approve",
                "Confirm Approve All",
                palette.accent,
                palette.text_on_accent,
            ),
            JoinRequestDecision::Decline => (
                "Decline",
                "Confirm Decline All",
                palette.danger_red,
                palette.text_on_accent,
            ),
        };
        let scope = if link.is_some() {
            "for this link"
        } else {
            "for this chat"
        };
        let total = review.total;
        let mut prompt = if total == 1 {
            format!("{action} the pending request {scope}?")
        } else {
            format!("{action} all {total} pending requests {scope}?")
        };
        if review.loaded < total {
            use std::fmt::Write;
            let _ = write!(
                prompt,
                " You loaded {} of {total}. This includes all pages.",
                review.loaded
            );
        }
        Text(
            prompt,
            Modifier::empty()
                .fill_max_width()
                .test_tag("join-requests-review-scope")
                .live_region(cranpose::LiveRegionMode::Polite),
            text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
        );
        FlowRow(
            Modifier::empty().fill_max_width(),
            FlowSpec::new()
                .main_axis_spacing(8.0)
                .cross_axis_spacing(6.0),
            move || {
                PillButton(
                    "Cancel".to_owned(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().test_tag("join-requests-cancel"),
                    move || confirm_bulk.set(None),
                );
                let link = link.clone();
                PillButton(
                    button.to_owned(),
                    fill,
                    foreground,
                    Modifier::empty().test_tag("join-requests-confirm"),
                    move || {
                        vm.get()
                            .on_decide_all_requests(chat, link.clone(), decision, review);
                        confirm_bulk.set(None);
                    },
                );
            },
        );
    } else {
        Row(
            Modifier::empty().fill_max_width(),
            RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
            move || {
                PillButton(
                    "Approve All".to_owned(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty()
                        .weight(1.0)
                        .test_tag("join-requests-approve-all"),
                    move || {
                        confirm_bulk.set(Some(JoinRequestDecision::Approve));
                    },
                );
                PillButton(
                    "Decline All".to_owned(),
                    palette.surface,
                    palette.danger_red,
                    Modifier::empty()
                        .weight(1.0)
                        .test_tag("join-requests-decline-all"),
                    move || {
                        confirm_bulk.set(Some(JoinRequestDecision::Decline));
                    },
                );
            },
        );
    }
}

#[composable]
fn JoinRequestRow(
    chat: ChatId,
    req: PendingJoinRequestView,
    busy: bool,
    vm: Handle<ChatInvitesViewModel>,
    palette: CrangramPalette,
) {
    let uid = req.user_id;
    let name = req.name.clone();
    let detail = req
        .username
        .as_deref()
        .map(|u| format!("@{u}"))
        .or_else(|| req.about.clone())
        .unwrap_or_else(|| format!("User {uid}"));
    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
            .padding(10.0)
            .test_tag(format!("join-request-{uid}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            TextWithOptions(
                name.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            TextWithOptions(
                detail.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                single_line_options(),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButton(
                        "Approve".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("join-request-approve-{uid}")),
                        move || {
                            if !busy {
                                vm.get()
                                    .on_decide_request(chat, uid, JoinRequestDecision::Approve);
                            }
                        },
                    );
                    PillButton(
                        "Decline".to_owned(),
                        palette.surface,
                        palette.danger_red,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("join-request-decline-{uid}")),
                        move || {
                            if !busy {
                                vm.get()
                                    .on_decide_request(chat, uid, JoinRequestDecision::Decline);
                            }
                        },
                    );
                },
            );
        },
    );
}
