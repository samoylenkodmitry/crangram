// Liquid Glass similar channel recommendations, community membership, and linked community navigation (G11).

use std::sync::Arc;

use crangram_client::{
    ChannelMembershipAction, ChatId, CommunityCollapseState, CommunityDetailView,
    CommunityDiscoveryState, CommunityDiscoveryTab, CommunityLinkedPeer, CommunitySummary,
    RecommendedChannelSummary,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Column, ColumnSpec, LinearArrangement, Modifier,
        RoundedCornerShape, Row, RowSpec, ScrollState, Text, TextWithOptions, VerticalAlignment,
        composable, key, remember,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::CommunityDiscoveryViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, PillButton, PillButtonEnabled,
        glass_modal_modifier, single_line_options,
    },
};

#[composable]
pub(crate) fn CommunityDiscoverySlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let state = services
        .get()
        .telegram
        .community_discovery()
        .collectAsStateWithLifecycle()
        .get();
    if !state.open {
        return;
    }
    ViewModelStoreOwner(move || {
        let vm = viewModel((), move |scope| {
            CommunityDiscoveryViewModel::new(scope, services.get().telegram.clone())
        });
        CommunityDiscoveryDialog(vm, palette);
    });
}

#[composable]
fn CommunityDiscoveryDialog(vm: Handle<CommunityDiscoveryViewModel>, palette: CrangramPalette) {
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    if !state.open {
        return;
    }
    let on_close = Callback::new(move || vm.get().on_close());
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let close_outer = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 560.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(320.0, 680.0)
                .padding(16.0)
                .test_tag("community-discovery-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    DiscoveryHeader(&state, close_outer.clone(), palette);
                    DiscoveryTabs(&state, vm, palette);
                    GlassHairline(palette, 0.0, 0.0);

                    if let Some(status) = state.status_message.clone() {
                        Text(
                            status,
                            Modifier::empty().test_tag("discovery-status"),
                            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    let body_state = Arc::clone(&state);
                    Box(
                        Modifier::empty().fill_max_width().weight(1.0),
                        BoxSpec::new(),
                        move || {
                            let inner = Arc::clone(&body_state);
                            Column(
                                Modifier::empty()
                                    .fill_max_size()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 2.0, 10.0, 8.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                                move || {
                                    if let Some(detail) = inner.active_community.clone() {
                                        CommunityDetailPanel(
                                            detail,
                                            inner.busy_target_id,
                                            vm,
                                            palette,
                                        );
                                        return;
                                    }
                                    match inner.active_tab {
                                        CommunityDiscoveryTab::SimilarChannels => {
                                            SimilarChannelsBody(&inner, vm, palette);
                                        }
                                        CommunityDiscoveryTab::Communities => {
                                            CommunitiesListBody(&inner, vm, palette);
                                        }
                                    }
                                },
                            );
                            CrangramVerticalScrollbar(
                                scroll,
                                palette,
                                Modifier::empty()
                                    .align(Alignment::CENTER_END)
                                    .fill_max_height(),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn DiscoveryHeader(state: &CommunityDiscoveryState, on_close: Callback, palette: CrangramPalette) {
    let title = if let Some(detail) = &state.active_community {
        detail.community.title.clone()
    } else if state.active_tab == CommunityDiscoveryTab::Communities {
        "Communities".to_owned()
    } else if state.source_title.is_empty() {
        "Similar Channels".to_owned()
    } else {
        format!("Similar to {}", state.source_title)
    };
    let subtitle = if state.active_community.is_some() {
        Some("Linked channels & groups".to_owned())
    } else if state.active_tab == CommunityDiscoveryTab::SimilarChannels {
        state
            .recommendations_total
            .map(|n| format!("{n} recommendations"))
    } else {
        Some(format!("{} joined", state.joined_communities.len()))
    };

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let title_inner = title.clone();
            let sub_inner = subtitle.clone();
            let close_btn = on_close.clone();
            Row(
                Modifier::empty().weight(1.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let t = title_inner.clone();
                    let s = sub_inner.clone();
                    VectorIcon(IconKind::Search, palette.accent_text, 18.0);
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            TextWithOptions(
                                t.clone(),
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            if let Some(sub) = s.clone() {
                                TextWithOptions(
                                    sub,
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                                    single_line_options(),
                                );
                            }
                        },
                    );
                },
            );
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                Modifier::empty().test_tag("discovery-close"),
                move || close_btn.call(),
            );
        },
    );
}

#[composable]
fn DiscoveryTabs(
    state: &CommunityDiscoveryState,
    vm: Handle<CommunityDiscoveryViewModel>,
    palette: CrangramPalette,
) {
    let source = state.source_channel;
    let active_tab = state.active_tab;
    let has_detail = state.active_community.is_some();

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let sim_selected = !has_detail && active_tab == CommunityDiscoveryTab::SimilarChannels;
            PillButton(
                "Similar Channels".to_owned(),
                if sim_selected {
                    palette.accent
                } else {
                    palette.surface
                },
                if sim_selected {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                Modifier::empty().test_tag("discovery-tab-similar"),
                move || vm.get().on_open_similar(source),
            );
            let comm_selected = has_detail || active_tab == CommunityDiscoveryTab::Communities;
            PillButton(
                "Communities".to_owned(),
                if comm_selected {
                    palette.accent
                } else {
                    palette.surface
                },
                if comm_selected {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                Modifier::empty().test_tag("discovery-tab-communities"),
                move || vm.get().on_open_communities(),
            );
        },
    );
}

#[composable]
fn SimilarChannelsBody(
    state: &CommunityDiscoveryState,
    vm: Handle<CommunityDiscoveryViewModel>,
    palette: CrangramPalette,
) {
    let source = state.source_channel;
    let source_label = if state.source_title.is_empty() {
        "Channel Suggestions".to_owned()
    } else {
        format!("Related to {}", state.source_title)
    };
    let is_global = source.is_none();
    Row(
        Modifier::empty()
            .fill_max_width()
            .test_tag("discovery-scope-switcher"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            PillButton(
                "Global Recommendations".to_owned(),
                if is_global {
                    palette.accent
                } else {
                    palette.surface
                },
                if is_global {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                Modifier::empty().test_tag("discovery-scope-global"),
                move || vm.get().on_open_similar(None),
            );
            if let Some(ch) = source {
                PillButton(
                    source_label.clone(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty().test_tag("discovery-scope-channel"),
                    move || vm.get().on_open_similar(Some(ch)),
                );
            }
        },
    );
    if let Some(err) = state.recommendations_error.clone() {
        Text(
            err,
            Modifier::empty().test_tag("discovery-error"),
            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
        );
    }
    if state.recommendations_loading {
        Text(
            "Loading similar channels…",
            Modifier::empty().test_tag("discovery-loading"),
            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
        );
        return;
    }
    if state.recommendations.is_empty() && state.recommendations_error.is_none() {
        Text(
            "No similar channels found.",
            Modifier::empty(),
            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
        );
        return;
    }
    let busy = state.busy_target_id;
    for rec in &state.recommendations {
        let item = rec.clone();
        key(item.channel_id, move || {
            RecommendedChannelCard(item.clone(), busy == Some(item.channel_id), vm, palette);
        });
    }
}

#[composable]
fn RecommendedChannelCard(
    item: RecommendedChannelSummary,
    busy: bool,
    vm: Handle<CommunityDiscoveryViewModel>,
    palette: CrangramPalette,
) {
    let tag = format!("similar-channel-{}", item.channel_id);
    let subtitle = format_channel_subtitle(
        item.username.as_deref(),
        item.subscribers_count,
        item.verified,
    );
    let channel_id = item.channel_id;
    let username = item.username.clone();
    let joined = item.joined;
    let linked_comm = item.linked_community_id;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(14.0),
            )
            .padding(12.0)
            .test_tag(&tag),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let un_for_open = username.clone();
            TextWithOptions(
                item.title.clone(),
                Modifier::empty(),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            if !subtitle.is_empty() {
                TextWithOptions(
                    subtitle.clone(),
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    single_line_options(),
                );
            }
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(6.0),
                move || {
                    let un_click = un_for_open.clone();
                    PillButton(
                        "Open".to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        Modifier::empty().test_tag(format!("similar-open-{channel_id}")),
                        move || {
                            vm.get()
                                .on_open_peer(ChatId::Channel(channel_id), un_click.as_deref());
                        },
                    );
                    let action = if joined {
                        ChannelMembershipAction::Leave
                    } else {
                        ChannelMembershipAction::Join
                    };
                    PillButtonEnabled(
                        if busy {
                            "Updating…".to_owned()
                        } else if joined {
                            "Leave".to_owned()
                        } else {
                            "Join".to_owned()
                        },
                        if joined {
                            palette.surface_elevated
                        } else {
                            palette.accent
                        },
                        if joined {
                            palette.danger_red
                        } else {
                            palette.text_on_accent
                        },
                        !busy,
                        Modifier::empty().test_tag(format!("similar-join-{channel_id}")),
                        move || vm.get().on_toggle_membership(channel_id, action),
                    );
                    if let Some(cid) = linked_comm {
                        let comm_tag = format!("similar-community-{cid}");
                        PillButton(
                            "Community".to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty().test_tag(&comm_tag),
                            move || vm.get().on_open_community(cid),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn CommunitiesListBody(
    state: &CommunityDiscoveryState,
    vm: Handle<CommunityDiscoveryViewModel>,
    palette: CrangramPalette,
) {
    if let Some(err) = state.communities_error.clone() {
        Text(
            err,
            Modifier::empty().test_tag("communities-error"),
            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
        );
    }
    if state.communities_loading {
        Text(
            "Loading joined communities…",
            Modifier::empty().test_tag("communities-loading"),
            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
        );
        return;
    }
    if state.joined_communities.is_empty() && state.communities_error.is_none() {
        Text(
            "You have not joined any communities yet.",
            Modifier::empty(),
            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
        );
        return;
    }
    let busy = state.busy_target_id;
    for cm in &state.joined_communities {
        let item = cm.clone();
        key(item.community_id, move || {
            JoinedCommunityCard(item.clone(), busy == Some(item.community_id), vm, palette);
        });
    }
}

#[composable]
fn JoinedCommunityCard(
    item: CommunitySummary,
    busy: bool,
    vm: Handle<CommunityDiscoveryViewModel>,
    palette: CrangramPalette,
) {
    let cid = item.community_id;
    let tag = format!("joined-community-{cid}");
    let role_line = if item.creator {
        "Creator"
    } else if item.can_manage {
        "Administrator"
    } else if item.joined {
        "Member"
    } else {
        "Not joined"
    };
    let next_collapse = if item.collapsed_in_dialogs {
        CommunityCollapseState::Expanded
    } else {
        CommunityCollapseState::Collapsed
    };
    let collapse_label = if item.collapsed_in_dialogs {
        "Expand in list"
    } else {
        "Collapse in list"
    };

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(14.0),
            )
            .padding(12.0)
            .test_tag(&tag),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            TextWithOptions(
                item.title.clone(),
                Modifier::empty(),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            Text(
                role_line,
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButton(
                        "Open Community".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag(format!("community-open-{cid}")),
                        move || vm.get().on_open_community(cid),
                    );
                    PillButtonEnabled(
                        collapse_label.to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        !busy,
                        Modifier::empty().test_tag(format!("community-collapse-{cid}")),
                        move || vm.get().on_set_collapsed(cid, next_collapse),
                    );
                },
            );
        },
    );
}

#[composable]
fn CommunityDetailPanel(
    detail: CommunityDetailView,
    busy_target_id: Option<i64>,
    vm: Handle<CommunityDiscoveryViewModel>,
    palette: CrangramPalette,
) {
    let cid = detail.community.community_id;
    let joined = detail.community.joined;
    let collapsed = detail.community.collapsed_in_dialogs;
    let community_busy = busy_target_id == Some(cid);

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("community-detail-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButton(
                        "Back".to_owned(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().test_tag("community-detail-back"),
                        move || vm.get().on_close_detail(),
                    );
                    let action = if joined {
                        ChannelMembershipAction::Leave
                    } else {
                        ChannelMembershipAction::Join
                    };
                    PillButtonEnabled(
                        if joined {
                            "Leave Community".to_owned()
                        } else {
                            "Join Community".to_owned()
                        },
                        if joined {
                            palette.surface
                        } else {
                            palette.accent
                        },
                        if joined {
                            palette.danger_red
                        } else {
                            palette.text_on_accent
                        },
                        !community_busy,
                        Modifier::empty().test_tag("community-membership-btn"),
                        move || vm.get().on_toggle_membership(cid, action),
                    );
                    if joined {
                        let next = if collapsed {
                            CommunityCollapseState::Expanded
                        } else {
                            CommunityCollapseState::Collapsed
                        };
                        PillButtonEnabled(
                            if collapsed {
                                "Expand in list".to_owned()
                            } else {
                                "Collapse in list".to_owned()
                            },
                            palette.surface_elevated,
                            palette.text_primary,
                            !community_busy,
                            Modifier::empty().test_tag("community-detail-collapse"),
                            move || vm.get().on_set_collapsed(cid, next),
                        );
                    }
                },
            );

            if let Some(err) = detail.error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("community-detail-error"),
                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            if detail.loading {
                Text(
                    "Loading community details…",
                    Modifier::empty().test_tag("community-detail-loading"),
                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                );
                return;
            }

            if !detail.about.is_empty() {
                Text(
                    detail.about.clone(),
                    Modifier::empty().test_tag("community-detail-about"),
                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                );
            }

            let mut meta_parts = Vec::new();
            if let Some(admins) = detail.admins_count {
                meta_parts.push(format!("{admins} admins"));
            }
            if detail.pending_link_requests > 0 {
                meta_parts.push(format!("{} pending requests", detail.pending_link_requests));
            }
            if !meta_parts.is_empty() {
                Text(
                    meta_parts.join(" · "),
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            }

            Text(
                format!("Linked Chats ({})", detail.linked_peers.len()),
                Modifier::empty().padding_each(2.0, 4.0, 0.0, 0.0),
                text_style(13.0, FontWeight::BOLD, palette.text_secondary),
            );
            if detail.linked_peers.is_empty() {
                Text(
                    "No linked channels or groups in this community.",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                );
            } else {
                for (idx, peer) in detail.linked_peers.iter().enumerate() {
                    let row = peer.clone();
                    let row_busy =
                        matches!(row.chat_id, ChatId::Channel(id) if busy_target_id == Some(id));
                    key(row.chat_id, move || {
                        CommunityPeerRow(idx, row.clone(), row_busy, vm, palette);
                    });
                }
            }
        },
    );
}

#[composable]
fn CommunityPeerRow(
    idx: usize,
    peer: CommunityLinkedPeer,
    busy: bool,
    vm: Handle<CommunityDiscoveryViewModel>,
    palette: CrangramPalette,
) {
    let tag = format!("community-peer-{idx}");
    let subtitle = format_channel_subtitle(peer.username.as_deref(), peer.subscribers_count, false);
    let chat_id = peer.chat_id;
    let username = peer.username.clone();
    let joined = peer.joined;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(11.0)
            .test_tag(&tag),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let un_open = username.clone();
            TextWithOptions(
                peer.title.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            if !subtitle.is_empty() {
                TextWithOptions(
                    subtitle.clone(),
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                    single_line_options(),
                );
            }
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let un_click = un_open.clone();
                    PillButton(
                        "Open".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag(format!("community-peer-open-{idx}")),
                        move || vm.get().on_open_peer(chat_id, un_click.as_deref()),
                    );
                    if let ChatId::Channel(cid) = chat_id {
                        let action = if joined {
                            ChannelMembershipAction::Leave
                        } else {
                            ChannelMembershipAction::Join
                        };
                        PillButtonEnabled(
                            if joined {
                                "Leave".to_owned()
                            } else {
                                "Join".to_owned()
                            },
                            if joined {
                                palette.surface_elevated
                            } else {
                                palette.accent
                            },
                            if joined {
                                palette.danger_red
                            } else {
                                palette.text_on_accent
                            },
                            !busy,
                            Modifier::empty().test_tag(format!("community-peer-join-{idx}")),
                            move || vm.get().on_toggle_membership(cid, action),
                        );
                    }
                },
            );
        },
    );
}

fn format_channel_subtitle(
    username: Option<&str>,
    subscribers: Option<i32>,
    verified: bool,
) -> String {
    let mut parts = Vec::new();
    if let Some(un) = username.filter(|u| !u.is_empty()) {
        parts.push(format!("@{un}"));
    }
    if let Some(n) = subscribers
        && n > 0
    {
        parts.push(format!("{n} subscribers"));
    }
    if verified {
        parts.push("Verified".to_owned());
    }
    parts.join(" · ")
}
