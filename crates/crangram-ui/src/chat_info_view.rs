// Chat, user, group, and channel info drawer with bio, actions, and shared media/files/links/audio tabs.

mod about;
mod actions;
mod context;
mod identity;
mod manage_page;
mod more_sheet;

use std::sync::Arc;

use crangram_client::model::{
    ChatId, ChatInfoView, ChatMemberSummary, ClientCommand, SharedMediaItem, SharedMediaTab,
};
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, ContentScale, ImageRequest,
        LazyColumn, LazyColumnSpec, LazyItems, LazyListScope, LazyRow, LazyRowSpec,
        LinearArrangement, Modifier, PaddingValues, Point, RoundedCornerShape, Row, RowSpec,
        ScrollState, Size, Text, TextOptions, TextOverflow, TextWithOptions, VerticalAlignment,
        composable, derivedStateOf, remember, rememberLazyListState, rememberMutableStateOf,
        window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use self::{
    about::AboutChat,
    actions::{ProfileActions, ProfileFacts},
    context::{ProfileContext, ProfilePart},
    identity::ProfileIdentity,
    manage_page::ManagePage,
    more_sheet::MoreSheet,
};
use crate::{
    admin_log_dialog::AdminLogDialog,
    data::AppServices,
    header_blur::{HeaderVeil, HeaderWords},
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    live_glass::is_clear,
    media_gallery::{MediaGalleryDialog, avatar_gallery_item},
    member_actions_dialog::MemberActionsDialog,
    presentation::{
        AdminLogViewModel, AppMessages, InfoTabMode, MediaAction, MediaPlayerViewModel,
        MemberActionsViewModel, NotifySettingsViewModel, SharedMediaViewModel,
    },
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, PillButton, content_image_key,
        format_compact_u32, glass_modal_modifier, single_line_options,
    },
};

// The scenery shows over the photo of a profile.
const HEAD_ROOM: f32 = 70.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TabSelection {
    Selected,
    Idle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupRowPosition {
    Single,
    First,
    Middle,
    Last,
}

impl GroupRowPosition {
    fn from_index(index: usize, total: usize) -> Self {
        match (index == 0, index + 1 >= total) {
            (true, true) => Self::Single,
            (true, false) => Self::First,
            (false, true) => Self::Last,
            (false, false) => Self::Middle,
        }
    }

    fn top_radius(self) -> f32 {
        match self {
            Self::Single | Self::First => 20.0,
            Self::Middle | Self::Last => 0.0,
        }
    }

    fn bottom_radius(self) -> f32 {
        match self {
            Self::Single | Self::Last => 20.0,
            Self::First | Self::Middle => 0.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SharedRowKind {
    Audio,
    Voice,
    Generic,
}

#[composable]
pub(crate) fn ChatInfoSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    media: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let Some(info) = services
        .get()
        .telegram
        .chat_info()
        .collectAsStateWithLifecycle()
        .get()
    else {
        return;
    };
    crate::glass::GlassDialog(
        DialogSpec::default().with_window_insets(false),
        move |_| {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseChatInfo);
        },
        move || {
            let current = info.clone();
            ViewModelStoreOwner(move || {
                let settings_vm = viewModel(current.chat, move |scope| {
                    crate::presentation::ChatSettingsViewModel::new(
                        scope,
                        services.get().telegram.clone(),
                    )
                });
                let admin_log_vm = viewModel(current.chat, move |scope| {
                    AdminLogViewModel::new(scope, services.get().telegram.clone())
                });
                ChatInfoContents(
                    current.clone(),
                    settings_vm,
                    admin_log_vm,
                    services,
                    messages,
                    media,
                    palette,
                );
                crate::chat_settings_dialog::ChatSettingsDialog(settings_vm, palette);
                AdminLogDialog(admin_log_vm, palette);
            });
        },
    );
}

#[composable]
fn ChatInfoContents(
    info: ChatInfoView,
    settings_vm: Handle<crate::presentation::ChatSettingsViewModel>,
    admin_log_vm: Handle<AdminLogViewModel>,
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    media: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let boosts = viewModel(info.chat, move |scope| {
        crate::presentation::ChannelBoostViewModel::new(scope, services.get().telegram.clone())
    });
    crate::channel_boost_dialog::ChannelBoostDialog(boosts, info.chat, info.title.clone(), palette);
    let mod_vm = viewModel(info.chat, move |scope| {
        crate::presentation::GroupModerationViewModel::new(scope, services.get().telegram.clone())
    });
    crate::group_moderation_dialog::GroupModerationDialog(mod_vm, palette);
    let member_actions_vm = viewModel(info.chat, move |scope| {
        MemberActionsViewModel::new(scope, services.get().telegram.clone())
    });
    MemberActionsDialog(member_actions_vm, services, palette);
    let part = rememberMutableStateOf(|| None::<ProfilePart>);
    let has_details = rememberMutableStateOf(|| false);
    let profile = viewModel(info.chat, move |scope| {
        SharedMediaViewModel::new(scope, info.chat, services.get().telegram.clone())
    });
    let invites_vm = viewModel(info.chat, move |scope| {
        crate::presentation::ChatInvitesViewModel::new(scope, services.get().telegram.clone())
    });
    let notify_vm = viewModel(("peer-notify", info.chat), move |scope| {
        NotifySettingsViewModel::new(scope, services.get().telegram.clone())
    });
    let tab_mode = profile.get().mode().collectAsStateWithLifecycle();
    let chat = info.chat;
    let is_channel = info.is_channel && matches!(chat, ChatId::Channel(_));
    let local_preview = info.extended.local_preview;
    let dialogs_slice = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let matching_dialog = dialogs_slice.dialogs.iter().find(|d| d.id == chat);
    let is_muted = matching_dialog.is_some_and(|d| d.muted);
    let access_hash = matching_dialog.map_or(0, |d| d.access_hash);
    let subtitle = build_info_subtitle(&info);
    let shared_items: Arc<[SharedMediaItem]> = Arc::from(info.shared_items.as_slice());
    let members: Arc<[ChatMemberSummary]> = Arc::from(info.members.as_slice());
    let has_members = !members.is_empty();
    let active_mode = if has_members {
        tab_mode.get()
    } else {
        InfoTabMode::Shared
    };
    let ctx = ProfileContext {
        chat,
        is_channel,
        services,
        messages,
        boosts,
        admin_log: admin_log_vm,
        members: member_actions_vm,
        settings: settings_vm,
        moderation: mod_vm,
        invites: invites_vm,
        notify: notify_vm,
        part,
        has_details,
        palette,
    };
    if part.get() == Some(ProfilePart::Wallpaper) {
        crate::settings_view::appearance_prefs::ChatAppearanceDialog(
            chat,
            info.title,
            services,
            palette,
            Callback::new(move || ctx.close_part()),
        );
        return;
    }
    let chat_invites = invites_vm.get().state().collectAsStateWithLifecycle().get();
    if let Some(invites_state) = chat_invites
        && invites_state.chat == chat
    {
        crate::invite_links_dialog::ChatInvitesDialog(invites_state, invites_vm, palette);
        return;
    }
    let active_tab = info.active_tab;
    let action = profile.get().action().collectAsStateWithLifecycle().get();
    match &action {
        MediaAction::Date(day) => crate::schedule_picker::HistoryCalendar(
            crate::calendar_days::CalendarOwner::Shared(active_tab, profile),
            *day,
            palette,
            move || profile.get().on_browse(),
            move |day| profile.get().on_through(active_tab, Some(day)),
        ),
        MediaAction::Forward(ids) => crate::forward_dialog::ForwardDialog(
            chat,
            ids.iter().copied().collect(),
            services,
            palette,
            move || profile.get().on_browse(),
        ),
        _ => {}
    }
    let public_link = info
        .username
        .as_ref()
        .filter(|name| !name.is_empty())
        .map(|name| format!("https://t.me/{name}"))
        .or_else(|| info.invite_link.clone().filter(|link| !link.is_empty()));
    let facts = ProfileFacts {
        title: info.title.clone(),
        access_hash,
        is_muted,
        public_link,
    };
    let selectable = !chat.is_secret() && shared_items.iter().any(|row| row.forward_id.is_some());
    let through = info.shared_through;
    let gallery_columns =
        rememberMutableStateOf(|| crate::shared_media_gallery::DEFAULT_GALLERY_COLUMNS);
    let list = rememberLazyListState();
    let controls = rememberMutableStateOf(|| Size::ZERO);
    let insets = window_insets().safe_area;
    let info = Arc::new(info);
    let gallery_active = active_mode == InfoTabMode::Shared
        && !shared_items.is_empty()
        && crate::shared_media_gallery::is_gallery_tab(active_tab);
    let shared_header_offset =
        1usize + usize::from(active_mode == InfoTabMode::Shared && !local_preview);
    let gallery_header_offset = shared_header_offset + usize::from(gallery_active);
    let gallery_layout = gallery_active.then(|| {
        crate::shared_media_gallery::build_gallery_layout(
            &shared_items,
            gallery_columns.get(),
            gallery_header_offset,
        )
    });
    let month_anchors = if active_mode == InfoTabMode::Shared {
        match &gallery_layout {
            Some(layout) => Arc::clone(&layout.months),
            None => crate::shared_media_gallery::build_list_month_anchors(
                &shared_items,
                shared_header_offset,
            ),
        }
    } else {
        Arc::from([])
    };
    let (shown, counted, acted) = (Arc::clone(&info), subtitle.clone(), facts.clone());
    Box(
        Modifier::empty()
            .fill_max_size()
            .test_tag("chat-info-modal"),
        BoxSpec::new().content_alignment(Alignment::TOP_CENTER),
        move || {
            crate::wallpaper::Wallpaper(palette);
            let info = Arc::clone(&info);
            let members = Arc::clone(&members);
            let shared_items = Arc::clone(&shared_items);
            let gallery_layout = gallery_layout.clone();
            let month_anchors = Arc::clone(&month_anchors);
            let (subtitle, facts) = (subtitle.clone(), facts.clone());
            let list_mod = Modifier::empty()
                .width_in(0.0, 600.0)
                .fill_max_size()
                .clip_to_bounds();
            let list_mod = if gallery_active {
                crate::shared_media_gallery::gallery_pinch_modifier(
                    list_mod,
                    gallery_columns,
                    Arc::clone(&shared_items),
                    gallery_header_offset,
                    list,
                )
            } else {
                list_mod
            };
            LazyColumn(
                list_mod,
                list,
                LazyColumnSpec::new().content_padding(PaddingValues::new(
                    insets.left + 14.0,
                    insets.top + 14.0,
                    insets.right + 14.0,
                    insets.bottom + 18.0,
                )),
                move |scope| {
                    let header = Arc::clone(&info);
                    let (sub, facts) = (subtitle.clone(), facts.clone());
                    scope.items(LazyItems::new(1).content_type(|_| 2), move |_| {
                        ProfileHead(ctx, Arc::clone(&header), sub.clone(), facts.clone());
                        SharedTabs(profile, active_tab, has_members, active_mode, palette);
                    });
                    if active_mode == InfoTabMode::Shared && !local_preview {
                        scope.items(LazyItems::new(1).content_type(|_| 5), move |_| {
                            SharedActions(profile, active_tab, through, selectable, palette);
                        });
                    }
                    if active_mode == InfoTabMode::Members {
                        let rows = Arc::clone(&members);
                        let keys = Arc::clone(&members);
                        let total = rows.len();
                        scope.items(
                            LazyItems::new(total)
                                .key(move |i| keys[i].user_id.cast_unsigned())
                                .content_type(|_| 1),
                            move |i| {
                                MemberInfoRow(
                                    rows[i].clone(),
                                    GroupRowPosition::from_index(i, total),
                                    services,
                                    palette,
                                );
                            },
                        );
                    } else if shared_items.is_empty() && info.shared_older.is_none() {
                        let loading = info.shared_loading;
                        scope.items(LazyItems::new(1).content_type(|_| 3), move |_| {
                            Box(
                                glass_modal_modifier(
                                    Modifier::empty().fill_max_width(),
                                    20.0,
                                    palette,
                                )
                                .padding(16.0),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    Text(
                                        if loading {
                                            "Loading shared items…"
                                        } else if local_preview {
                                            "No saved items in this tab"
                                        } else {
                                            "Nothing shared in this tab yet"
                                        },
                                        Modifier::empty(),
                                        text_style(
                                            13.0,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                        });
                    } else if let Some(layout) = gallery_layout.clone() {
                        let density_items = Arc::clone(&shared_items);
                        let density_months = Arc::clone(&layout.months);
                        scope.items(LazyItems::new(1).content_type(|_| 6), move |_| {
                            let active_idx = crate::shared_media_gallery::active_month_index(
                                &density_months,
                                list.first_visible_item_index(),
                            );
                            let active_month =
                                density_months.get(active_idx).map(|m| m.label.clone());
                            crate::shared_media_gallery::GalleryDensityBar(
                                gallery_columns,
                                active_month,
                                Arc::clone(&density_items),
                                gallery_header_offset,
                                list,
                                palette,
                            );
                        });
                        let entries = Arc::clone(&layout.entries);
                        let keys = Arc::clone(&layout.entries);
                        scope.items(
                            LazyItems::new(entries.len())
                                .key(move |i| match &keys[i] {
                                    crate::shared_media_gallery::GalleryEntry::MonthHeader {
                                        key: (year, month),
                                        ..
                                    } => {
                                        0x8000_0000_0000_0000u64
                                            | ((*year as u32 as u64) << 8)
                                            | u64::from(*month)
                                    }
                                    crate::shared_media_gallery::GalleryEntry::TileRow {
                                        key,
                                        ..
                                    } => *key,
                                })
                                .content_type(move |i| match &entries[i] {
                                    crate::shared_media_gallery::GalleryEntry::MonthHeader {
                                        ..
                                    } => 7,
                                    crate::shared_media_gallery::GalleryEntry::TileRow {
                                        ..
                                    } => 8,
                                }),
                            move |i| match &layout.entries[i] {
                                crate::shared_media_gallery::GalleryEntry::MonthHeader {
                                    label,
                                    count,
                                    month_idx,
                                    ..
                                } => {
                                    crate::shared_media_gallery::GalleryMonthHeader(
                                        label.clone(),
                                        *count,
                                        *month_idx,
                                        palette,
                                    );
                                }
                                crate::shared_media_gallery::GalleryEntry::TileRow {
                                    items,
                                    columns,
                                    ..
                                } => {
                                    crate::shared_media_gallery::SharedMediaTileRow(
                                        chat,
                                        Arc::clone(items),
                                        *columns,
                                        profile,
                                        services,
                                        palette,
                                    );
                                }
                            },
                        );
                        if info.shared_older.is_some() {
                            let loading = info.shared_loading;
                            let tab = info.active_tab;
                            scope.items(LazyItems::new(1).content_type(|_| 4), move |_| {
                                crate::widgets::PillButtonEnabled(
                                    if loading {
                                        "Loading…"
                                    } else {
                                        "Show older items"
                                    }
                                    .into(),
                                    palette.surface,
                                    palette.accent_text,
                                    !loading,
                                    Modifier::empty().fill_max_width().test_tag("shared-more"),
                                    move || profile.get().on_more(tab),
                                );
                            });
                        }
                    } else {
                        let rows = Arc::clone(&shared_items);
                        let keys = Arc::clone(&shared_items);
                        let row_kind = match info.active_tab {
                            SharedMediaTab::Audio => SharedRowKind::Audio,
                            SharedMediaTab::Voice => SharedRowKind::Voice,
                            _ => SharedRowKind::Generic,
                        };
                        let total = rows.len();
                        scope.items(
                            LazyItems::new(total)
                                .key(move |i| keys[i].message_id.cast_unsigned())
                                .content_type(|_| 0),
                            move |i| {
                                SharedMediaRow(
                                    chat,
                                    rows[i].clone(),
                                    SharedRowState {
                                        kind: row_kind,
                                        profile,
                                    },
                                    GroupRowPosition::from_index(i, total),
                                    services,
                                    media,
                                    palette,
                                );
                            },
                        );
                        if info.shared_older.is_some() {
                            let loading = info.shared_loading;
                            let tab = info.active_tab;
                            scope.items(LazyItems::new(1).content_type(|_| 4), move |_| {
                                crate::widgets::PillButtonEnabled(
                                    if loading {
                                        "Loading…"
                                    } else {
                                        "Show older items"
                                    }
                                    .into(),
                                    palette.surface,
                                    palette.accent_text,
                                    !loading,
                                    Modifier::empty().fill_max_width().test_tag("shared-more"),
                                    move || profile.get().on_more(tab),
                                );
                            });
                        }
                    }
                },
            );
            // The avatar stands between the controls at rest.
            let is_covered = derivedStateOf(move || {
                list.first_visible_item_index() > 0 || list.first_visible_item_scroll_offset() > 8.0
            });
            HeaderVeil(is_covered.get(), HeaderWords::line(insets.top));
            Box(
                Modifier::empty()
                    .report_size_state(controls)
                    .width_in(0.0, 600.0)
                    .fill_max_width()
                    .align(Alignment::TOP_CENTER)
                    .padding_each(
                        insets.left + 12.0,
                        insets.top + 8.0,
                        insets.right + 12.0,
                        0.0,
                    ),
                BoxSpec::new(),
                move || {
                    VectorIconButtonWithModifier(
                        IconKind::Back,
                        IconButtonSpec::round(palette.surface, palette.text_primary, 42.0),
                        Modifier::empty().align(Alignment::TOP_START),
                        move || {
                            services
                                .get()
                                .telegram
                                .dispatch(ClientCommand::CloseChatInfo);
                        },
                    );
                    if local_preview {
                        return;
                    }
                    VectorIconButtonWithModifier(
                        IconKind::More,
                        IconButtonSpec::round(palette.surface, palette.text_primary, 42.0),
                        Modifier::empty()
                            .align(Alignment::TOP_END)
                            .test_tag("info-more"),
                        move || {
                            ctx.open(ProfilePart::More);
                        },
                    );
                },
            );
            if month_anchors.len() >= 2 {
                crate::shared_media_gallery::SharedMediaMonthScrubber(
                    Arc::clone(&month_anchors),
                    list,
                    palette,
                    Modifier::empty().align(Alignment::BOTTOM_END).padding_each(
                        0.0,
                        0.0,
                        10.0,
                        insets.bottom + 24.0,
                    ),
                );
            } else {
                CrangramVerticalScrollbar(
                    list,
                    palette,
                    Modifier::empty().align(Alignment::CENTER_END).padding_each(
                        0.0,
                        insets.top + 54.0,
                        0.0,
                        insets.bottom,
                    ),
                );
            }
        },
    );
    ProfileOverlay(ctx, shown, counted, acted);
    crate::peer_notify_dialog::PeerNotifyDialog(notify_vm, palette);
}

/// Who the chat is, what one does with it and what it says about itself.
#[composable]
fn ProfileHead(
    ctx: ProfileContext,
    info: Arc<ChatInfoView>,
    subtitle: String,
    facts: ProfileFacts,
) {
    let ProfileContext {
        chat,
        services,
        messages,
        palette,
        ..
    } = ctx;
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_each(0.0, HEAD_ROOM, 0.0, 10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(14.0)),
        move || {
            ProfileIdentity(ctx, Arc::clone(&info), subtitle.clone());
            if info.extended.local_preview {
                Text(
                    "Only saved details are available for this chat.",
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("info-local-preview")
                        .padding_symmetric(18.0, 4.0),
                    text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                );
                return;
            }
            ProfileActions(ctx, facts.clone());
            if info.loading {
                LoadingDetails(palette);
            }
            AboutChat(ctx, Arc::clone(&info));
            let has_details = ctx.has_details.get();
            crate::chat_info_extended::ExtendedProfileSection(
                Arc::clone(&info),
                if has_details {
                    crate::chat_info_extended::ExtendedProfileMode::Expanded
                } else {
                    crate::chat_info_extended::ExtendedProfileMode::Compact
                },
                services,
                messages,
                palette,
            );
            let protection = info.extended.private_no_forwards.unwrap_or_default();
            let is_other = matches!(chat, ChatId::User(id) if !ctx.is_self(id));
            if is_other
                && (has_details
                    || protection.is_protected()
                    || protection.pending_request_msg_id.is_some())
            {
                crate::private_no_forwards_ui::PrivateNoForwardsProfileCard(
                    protection,
                    palette,
                    Callback::new(move || {
                        ctx.send(ClientCommand::TogglePrivateNoForwards {
                            chat,
                            enabled: !protection.my_enabled,
                            request_msg_id: protection.pending_request_msg_id,
                        });
                    }),
                );
            }
        },
    );
}

#[composable]
fn LoadingDetails(palette: CrangramPalette) {
    Row(
        Modifier::empty().padding_symmetric(18.0, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            CircularProgressIndicator(
                Modifier::empty().size_points(14.0, 14.0),
                palette.accent,
                2.0,
            );
            Text(
                "Loading profile details…",
                Modifier::empty(),
                text_style(13.0, FontWeight::MEDIUM, palette.text_muted),
            );
        },
    );
}

/// Shows the part of `ctx` that lies over the profile.
#[composable]
fn ProfileOverlay(
    ctx: ProfileContext,
    info: Arc<ChatInfoView>,
    subtitle: String,
    facts: ProfileFacts,
) {
    let ProfileContext {
        chat,
        services,
        palette,
        ..
    } = ctx;
    let close = Callback::new(move || ctx.close_part());
    let part = ctx.part.get();
    if let Some(ProfilePart::Cleanup(review) | ProfilePart::AutoDelete(review)) = part {
        let owner = services
            .get()
            .telegram
            .accounts()
            .collectAsStateWithLifecycle()
            .get()
            .active_account;
        if owner != Some(review.account)
            || chat != review.chat
            || info.chat != review.chat
            || info.history_cleanup != review.options
        {
            crate::history_cleanup_dialog::HistoryChangedDialog(palette, close);
            return;
        }
    }
    match part {
        Some(ProfilePart::More) => MoreSheet(ctx, info, facts),
        Some(ProfilePart::Manage) => ManagePage(ctx, info, subtitle),
        Some(ProfilePart::Cleanup(review)) => crate::history_cleanup_dialog::HistoryCleanupDialog(
            review,
            info.title.clone(),
            ctx.settings,
            palette,
            close,
        ),
        Some(ProfilePart::AutoDelete(review)) => {
            crate::history_cleanup_dialog::AutoDeleteTimerDialog(
                review,
                ctx.settings,
                palette,
                close,
            )
        }
        Some(ProfilePart::Photo) => {
            let Some(photo) = info.avatar_bytes.clone().filter(|bytes| !bytes.is_empty()) else {
                return;
            };
            let name = info.username.as_deref().map(|name| format!("@{name}"));
            let item =
                avatar_gallery_item(chat, photo, info.title.clone(), name.unwrap_or_default());
            MediaGalleryDialog(vec![item], (chat, 0), palette, close, None);
        }
        Some(ProfilePart::Wallpaper) | None => {}
    }
}

#[composable]
fn SharedTabs(
    profile: Handle<SharedMediaViewModel>,
    active: SharedMediaTab,
    has_members: bool,
    mode: InfoTabMode,
    palette: CrangramPalette,
) {
    const TABS: &[(SharedMediaTab, &str, &str)] = &[
        (SharedMediaTab::Media, "Media", "shared-tab-media"),
        (SharedMediaTab::Files, "Files", "shared-tab-files"),
        (SharedMediaTab::Links, "Links", "shared-tab-links"),
        (SharedMediaTab::Audio, "Audio", "shared-tab-audio"),
        (SharedMediaTab::Photos, "Photos", "shared-tab-photos"),
        (SharedMediaTab::Videos, "Videos", "shared-tab-videos"),
        (SharedMediaTab::Voice, "Voice", "shared-tab-voice"),
        (
            SharedMediaTab::VideoNotes,
            "Video notes",
            "shared-tab-round",
        ),
        (SharedMediaTab::Gifs, "GIFs", "shared-tab-gifs"),
        (SharedMediaTab::Polls, "Polls", "shared-tab-polls"),
    ];
    let tabs = rememberLazyListState();
    let extra = usize::from(has_members);
    let shown = if mode == InfoTabMode::Members {
        0
    } else {
        extra
            + TABS
                .iter()
                .position(|(tab, _, _)| *tab == active)
                .unwrap_or_default()
    };
    crate::widgets::CenterActiveTab(tabs, shown, 0.0);
    LazyRow(
        crate::glass::panel(Modifier::empty().fill_max_width(), 22.0, palette.surface)
            .padding(3.0)
            .clip_to_bounds(),
        tabs,
        LazyRowSpec::new(),
        move |scope| {
            scope.items(
                LazyItems::new(TABS.len() + extra).key(move |index| (index + 1 - extra) as u64),
                move |i| {
                    let selection = if shown == i {
                        TabSelection::Selected
                    } else {
                        TabSelection::Idle
                    };
                    if let Some(j) = i.checked_sub(extra) {
                        let (tab, label, tag) = TABS[j];
                        ProfileSegmentTab(label, tag, selection, palette, move || {
                            profile.get().on_tab(tab);
                        });
                    } else {
                        ProfileSegmentTab(
                            "Members",
                            "shared-tab-members",
                            selection,
                            palette,
                            move || profile.get().on_members(),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn ProfileSegmentTab(
    label: &'static str,
    tag: &'static str,
    selection: TabSelection,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let selected = selection == TabSelection::Selected;
    let base = Modifier::empty()
        .height_in(36.0, f32::INFINITY)
        .test_tag(tag);
    let tab_mod = if selected {
        crate::glass::accent_capsule(base, palette)
    } else {
        base.rounded_corners(18.0)
    };
    Box(
        tab_mod
            .selectable(selected, Some(cranpose::SemanticsWidgetRole::Tab), on_click)
            .padding_symmetric(10.5, 7.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            TextWithOptions(
                label,
                Modifier::empty(),
                text_style(
                    13.0,
                    if selected {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    },
                    if selected {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    },
                ),
                single_line_options(),
            );
        },
    );
}

fn grouped_row_modifier(position: GroupRowPosition, palette: CrangramPalette) -> Modifier {
    if is_clear() {
        return Modifier::empty().fill_max_width();
    }
    let top = position.top_radius();
    let bottom = position.bottom_radius();
    let shape = RoundedCornerShape::new(top, top, bottom, bottom);
    let tint = if palette.is_dark {
        Color(
            palette.sidebar_bg.0,
            palette.sidebar_bg.1,
            palette.sidebar_bg.2,
            0.40,
        )
    } else {
        Color(1.0, 1.0, 1.0, 0.56)
    };
    let border = if palette.is_dark {
        Color::from_rgba_u8(152, 224, 255, 52)
    } else {
        Color::from_rgba_u8(255, 255, 255, 196)
    };
    Modifier::empty()
        .fill_max_width()
        .background(tint)
        .rounded_corner_shape(shape)
        .border(0.65, Brush::solid(border), shape)
}

#[composable]
fn MemberInfoRow(
    member: ChatMemberSummary,
    position: GroupRowPosition,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let uid = member.user_id;
    let name = member.name;
    let username = member.username;
    let role = member.role;
    let color_index = (uid.unsigned_abs() % 8) as u8;
    let subtitle = match (username.as_deref(), role.as_deref()) {
        (Some(u), Some(r)) => format!("@{u} · {r}"),
        (Some(u), None) => format!("@{u}"),
        (None, Some(r)) => r.to_string(),
        (None, None) => {
            if member.online {
                "online".to_string()
            } else {
                "member".to_string()
            }
        }
    };
    Column(
        grouped_row_modifier(position, palette),
        ColumnSpec::new(),
        move || {
            let name_row = name.clone();
            let sub_row = subtitle.clone();
            let av_bytes = member.avatar_bytes.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .test_tag(format!("info-member-{uid}"))
                    .clickable(move |_: Point| {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::OpenChatInfo(ChatId::User(uid)));
                    })
                    .padding_symmetric(12.0, 9.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let name_col = name_row.clone();
                    let sub_col = sub_row.clone();
                    Avatar(
                        name_col.clone(),
                        AvatarSpec {
                            color_index,
                            size: 40.0,
                            online: member.online,
                            is_secret: false,
                            ring_color: palette.surface,
                            cache_key: Some(format!("member-avatar-{uid}")),
                            image_bytes: av_bytes.clone(),
                        },
                        palette,
                    );
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.5)),
                        move || {
                            TextWithOptions(
                                name_col.clone(),
                                Modifier::empty(),
                                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            TextWithOptions(
                                sub_col.clone(),
                                Modifier::empty(),
                                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                single_line_options(),
                            );
                        },
                    );
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct SharedRowState {
    kind: SharedRowKind,
    profile: Handle<SharedMediaViewModel>,
}

#[composable]
fn SharedMediaRow(
    chat: ChatId,
    item: SharedMediaItem,
    state: SharedRowState,
    position: GroupRowPosition,
    services: Handle<AppServices>,
    media: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let SharedRowState {
        kind: row_kind,
        profile,
    } = state;
    let action = profile.get().action().collectAsStateWithLifecycle().get();
    let selected = match action {
        MediaAction::Select(ref ids) | MediaAction::Forward(ref ids) => {
            Some(item.forward_id.is_some_and(|id| ids.contains(&id)))
        }
        _ => None,
    };
    let forward_id = item.forward_id;
    let audio = row_kind == SharedRowKind::Audio;
    let msg_id = item.message_id;
    let title = if audio {
        item.title
            .rsplit_once('.')
            .filter(|(_, ext)| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "m4a" | "aac" | "mp3" | "flac" | "ogg" | "wav" | "opus"
                )
            })
            .map_or_else(|| item.title.clone(), |(stem, _)| stem.replace('_', " "))
    } else {
        item.title
    };
    let subtitle = item.subtitle;
    let time = item.time_label;
    let thumb = item.thumb_bytes;
    let tile_color = crate::theme::avatar_color((msg_id.unsigned_abs() % 8) as u8);
    Column(
        grouped_row_modifier(position, palette),
        ColumnSpec::new(),
        move || {
            let title_row = title.clone();
            let sub_row = subtitle.clone();
            let time_row = time.clone();
            let thumb_row = thumb.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .test_tag(format!("shared-item-{msg_id}"))
                    .clickable(move |_: Point| {
                        if selected.is_some() {
                            if let Some(id) = forward_id {
                                profile.get().on_toggle(id);
                            }
                            return;
                        }
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::CloseChatInfo);
                        if row_kind == SharedRowKind::Voice
                            && media.get().on_play_shared_voice(chat, msg_id)
                        {
                            return;
                        }
                        if audio && media.get().on_play_shared_audio(chat, msg_id) {
                            return;
                        }
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::JumpToMessage {
                                chat,
                                message_id: msg_id,
                            });
                    })
                    .padding_symmetric(12.0, 10.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(11.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let has_thumb = thumb_row.as_ref().is_some_and(|b| !b.is_empty());
                    if let Some(checked) = selected {
                        if let Some(id) = forward_id {
                            cranpose::liquid::LiquidTheme(palette.liquid_theme(), move || {
                                cranpose::liquid::LiquidCheckbox(
                                    Modifier::empty()
                                        .test_tag(format!("shared-check-{id}"))
                                        .content_description("Select item"),
                                    checked,
                                    move |_| profile.get().on_toggle(id),
                                );
                            });
                        } else {
                            Box(
                                Modifier::empty().content_description("Forwarding restricted"),
                                BoxSpec::new(),
                                move || {
                                    VectorIcon(IconKind::Lock, palette.text_secondary, 18.0);
                                },
                            );
                        }
                    }
                    if has_thumb || audio {
                        let raw_opt = thumb_row.clone();
                        Box(
                            Modifier::empty().size_points(46.0, 46.0),
                            BoxSpec::new(),
                            move || {
                                let raw_inner = raw_opt.clone();
                                Box(
                                    Modifier::empty()
                                        .size_points(44.0, 44.0)
                                        .background(Color(
                                            tile_color.0,
                                            tile_color.1,
                                            tile_color.2,
                                            0.36,
                                        ))
                                        .rounded_corners(10.0)
                                        .clip_to_bounds(),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || {
                                        if let Some(raw) =
                                            raw_inner.clone().filter(|b| !b.is_empty())
                                        {
                                            let prefix = format!(
                                                "shared-thumb-{}-{msg_id}",
                                                chat.stable_key()
                                            );
                                            let key = content_image_key(&prefix, &raw);
                                            AsyncImage(
                                                ImageRequest::bytes(key, raw.to_arc()),
                                                Some("Shared item".to_string()),
                                                Modifier::empty().fill_max_size(),
                                                ContentScale::Crop,
                                                || {},
                                                |_| {},
                                            );
                                        } else {
                                            VectorIcon(
                                                IconKind::Speaker,
                                                palette.text_primary,
                                                20.0,
                                            );
                                        }
                                    },
                                );
                                if audio || row_kind == SharedRowKind::Voice {
                                    Box(
                                        crate::glass::panel(
                                            Modifier::empty()
                                                .align(Alignment::BOTTOM_END)
                                                .size_points(20.0, 20.0),
                                            10.0,
                                            Color::from_rgba_u8(10, 24, 42, 200),
                                        ),
                                        BoxSpec::new().content_alignment(Alignment::CENTER),
                                        move || {
                                            VectorIcon(
                                                IconKind::Play,
                                                Color::from_rgb_u8(255, 255, 255),
                                                10.0,
                                            );
                                        },
                                    );
                                }
                            },
                        );
                    }
                    let title_col = title_row.clone();
                    let sub_col = sub_row.clone();
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            TextWithOptions(
                                title_col.clone(),
                                Modifier::empty(),
                                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                TextOptions {
                                    overflow: TextOverflow::Ellipsis,
                                    soft_wrap: true,
                                    max_lines: Some(2),
                                    min_lines: 1,
                                },
                            );
                            if !sub_col.is_empty() {
                                TextWithOptions(
                                    sub_col.clone(),
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                    single_line_options(),
                                );
                            }
                        },
                    );
                    Text(
                        time_row.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                    );
                    if selected.is_none() {
                        VectorIcon(IconKind::ChevronRight, palette.text_muted, 16.0);
                    }
                },
            );
        },
    );
}

fn build_info_subtitle(info: &ChatInfoView) -> String {
    let mut parts = Vec::new();
    if let Some(count) = info.member_count.filter(|&c| c > 0) {
        let unit = if info.is_channel {
            "subscribers"
        } else {
            "members"
        };
        parts.push(format!("{} {unit}", format_compact_u32(count as u32)));
    }
    if let Some(online) = info.online_count.filter(|&c| c > 0) {
        parts.push(format!("{} online", format_compact_u32(online as u32)));
    }
    if let Some(common) = info.common_chats_count.filter(|&c| c > 0) {
        parts.push(format!("{common} groups in common"));
    }
    if info.blocked {
        parts.push("Blocked".to_owned());
    }
    if info.history_cleanup.auto_delete_ttl > 0 {
        parts.push(format!(
            "Auto-delete: {}",
            crangram_client::format_auto_delete_ttl(info.history_cleanup.auto_delete_ttl)
        ));
    }
    parts.join(" · ")
}

#[composable]
fn SharedActions(
    profile: Handle<SharedMediaViewModel>,
    tab: SharedMediaTab,
    through: Option<crangram_client::HistoryDay>,
    selectable: bool,
    palette: CrangramPalette,
) {
    let action = profile.get().action().collectAsStateWithLifecycle().get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    Row(
        Modifier::empty()
            .fill_max_width()
            .horizontal_scroll(scroll, false),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            if let MediaAction::Select(ids) | MediaAction::Forward(ids) = &action {
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty().test_tag("shared-cancel"),
                    move || profile.get().on_browse(),
                );
                crate::widgets::PillButtonEnabled(
                    format!("Forward ({})", ids.len()),
                    palette.accent,
                    palette.text_on_accent,
                    !ids.is_empty(),
                    Modifier::empty().test_tag("shared-forward"),
                    move || profile.get().on_forward(),
                );
            } else {
                let label = through.map_or_else(
                    || "Jump to date".to_owned(),
                    |day| {
                        let d = cranpose::liquid::CalendarDate::from_unix_days(day.unix_days());
                        format!("Through {:04}-{:02}-{:02}", d.year, d.month, d.day)
                    },
                );
                PillButton(
                    label,
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag("shared-date"),
                    move || profile.get().on_calendar(through),
                );
                if through.is_some() {
                    PillButton(
                        "All dates".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().test_tag("shared-all-dates"),
                        move || profile.get().on_through(tab, None),
                    );
                }
                if selectable {
                    PillButton(
                        "Select".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().test_tag("shared-select"),
                        move || profile.get().on_select(),
                    );
                }
            }
        },
    );
}
