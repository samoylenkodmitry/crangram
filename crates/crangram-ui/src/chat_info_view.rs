// Chat, user, group, and channel info drawer with bio, actions, and shared media/files/links/audio tabs.

use std::sync::Arc;

use crangram_client::model::{
    BlockAction, ChannelMembershipAction, ChatId, ChatInfoView, ChatMemberSummary, ClientCommand,
    SharedMediaItem, SharedMediaTab,
};
use crangram_voip::protocol::CallMedia;
use cranpose::{
    AsyncImage,
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, ContentScale,
        HorizontalAlignment, ImageRequest, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LazyRow, LazyRowSpec, LinearArrangement, Modifier, PaddingValues, Point,
        RoundedCornerShape, Row, RowSpec, ScrollState, Size, Text, TextOptions, TextOverflow,
        TextWithOptions, VerticalAlignment, composable, derivedStateOf, remember,
        rememberLazyListState, rememberMutableStateOf, window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    admin_log_dialog::AdminLogDialog,
    data::AppServices,
    header_blur::{HeaderVeil, HeaderWords},
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    live_glass::is_clear,
    media_gallery::{MediaGalleryDialog, avatar_gallery_item},
    member_actions_dialog::MemberActionsDialog,
    presentation::{
        AdminLogViewModel, AppEvent, AppMessages, InfoTabMode, MediaAction, MediaPlayerViewModel,
        MemberActionsViewModel, NotifySettingsViewModel, SharedMediaViewModel,
    },
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, GlassHairline,
        GlassVerticalDivider, PillButton, content_image_key, format_compact_u32,
        glass_modal_modifier, single_line_options,
    },
};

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

    fn has_trailing_divider(self) -> bool {
        matches!(self, Self::First | Self::Middle)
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
    let show_history_cleanup = rememberMutableStateOf(|| false);
    let show_auto_delete = rememberMutableStateOf(|| false);
    let show_avatar_gallery = rememberMutableStateOf(|| false);
    let show_chat_appearance = rememberMutableStateOf(|| false);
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
    let is_open = services
        .get()
        .telegram
        .active_chat()
        .collectAsStateWithLifecycle()
        .get()
        == Some(chat);
    let is_user = matches!(chat, ChatId::User(_));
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
    if show_chat_appearance.get() {
        crate::settings_view::appearance_prefs::ChatAppearanceDialog(
            chat,
            info.title,
            services,
            palette,
            Callback::new(move || show_chat_appearance.set(false)),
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
    if show_history_cleanup.get() {
        crate::history_cleanup_dialog::HistoryCleanupDialog(
            chat,
            info.title.clone(),
            info.history_cleanup,
            services,
            palette,
            Callback::new(move || show_history_cleanup.set(false)),
        );
    }
    if show_auto_delete.get() {
        crate::history_cleanup_dialog::AutoDeleteTimerDialog(
            chat,
            info.history_cleanup.auto_delete_ttl,
            services,
            palette,
            Callback::new(move || show_auto_delete.set(false)),
        );
    }
    let selectable = !chat.is_secret() && shared_items.iter().any(|row| row.forward_id.is_some());
    let through = info.shared_through;
    let gallery_avatar_bytes = info.avatar_bytes.clone();
    let gallery_title = info.title.clone();
    let gallery_username = info.username.clone();

    let more = rememberMutableStateOf(|| false);
    let gallery_columns =
        rememberMutableStateOf(|| crate::shared_media_gallery::DEFAULT_GALLERY_COLUMNS);
    let list = rememberLazyListState();
    let controls = rememberMutableStateOf(|| Size::ZERO);
    let insets = window_insets().safe_area;
    let info = Arc::new(info);
    let _ = is_open;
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
            let subtitle = subtitle.clone();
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
                    let sub = subtitle.clone();
                    scope.items(LazyItems::new(1).content_type(|_| 2), move |_| {
                        let info = Arc::clone(&header);
                        let sub_hdr = sub.clone();
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_each(0.0, 4.0, 0.0, 10.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                            move || {
                                let title_hdr = info.title.clone();
                                let avatar_bytes = info.avatar_bytes.clone();
                                let avatar_color = info.avatar_color;
                                let avatar_size = 138.0;
                                let verified = info.verified;
                                let sub = sub_hdr.clone();
                                Column(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .padding_symmetric(46.0, 0.0),
                                    ColumnSpec::new()
                                        .horizontal_alignment(
                                            HorizontalAlignment::CenterHorizontally,
                                        )
                                        .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                                    move || {
                                        let title_av = title_hdr.clone();
                                        let av_bytes_inner = avatar_bytes.clone();
                                        let mut av_mod = Modifier::empty()
                                            .rounded_corners(avatar_size * 0.5)
                                            .border(
                                                1.5,
                                                Brush::solid(Color::from_rgba_u8(
                                                    185, 236, 255, 165,
                                                )),
                                                RoundedCornerShape::uniform(avatar_size * 0.5),
                                            );
                                        if avatar_bytes.as_ref().is_some_and(|b| !b.is_empty()) {
                                            av_mod = av_mod.test_tag("info-avatar-btn").clickable(
                                                move |_: Point| {
                                                    show_avatar_gallery.set(true);
                                                },
                                            );
                                        }
                                        Box(av_mod, BoxSpec::new(), move || {
                                            Avatar(
                                                title_av.clone(),
                                                AvatarSpec {
                                                    color_index: avatar_color,
                                                    size: avatar_size,
                                                    online: false,
                                                    is_secret: chat.is_secret(),
                                                    ring_color: palette.sidebar_bg,
                                                    cache_key: Some(format!(
                                                        "info-avatar-{}",
                                                        chat.stable_key()
                                                    )),
                                                    image_bytes: av_bytes_inner.clone(),
                                                },
                                                palette,
                                            );
                                            crate::glass::Bubble(avatar_size, palette);
                                        });

                                        let label = if verified {
                                            format!("{title_hdr} ✓")
                                        } else {
                                            title_hdr.clone()
                                        };
                                        TextWithOptions(
                                            label,
                                            Modifier::empty(),
                                            text_style(
                                                22.0,
                                                FontWeight::BOLD,
                                                palette.text_primary,
                                            ),
                                            single_line_options(),
                                        );
                                        if !sub.is_empty() {
                                            TextWithOptions(
                                                sub.clone(),
                                                Modifier::empty(),
                                                text_style(
                                                    14.0,
                                                    FontWeight::MEDIUM,
                                                    palette.text_secondary,
                                                ),
                                                single_line_options(),
                                            );
                                        }
                                    },
                                );
                                if local_preview {
                                    Text(
                                        "Only saved details are available for this chat.",
                                        glass_modal_modifier(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .test_tag("info-local-preview"),
                                            20.0,
                                            palette,
                                        )
                                        .padding(16.0),
                                        text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                                    );
                                    SharedTabs(
                                        profile,
                                        info.active_tab,
                                        has_members,
                                        active_mode,
                                        palette,
                                    );
                                    return;
                                }
                                let blocked = info.blocked;
                                let is_member = info.is_member;
                                let history_cleanup = info.history_cleanup;
                                let expanded = more.get();
                                let title_for_call = info.title.clone();
                                let public_link = info
                                    .username
                                    .as_ref()
                                    .filter(|name| !name.is_empty())
                                    .map(|name| format!("https://t.me/{name}"))
                                    .or_else(|| {
                                        info.invite_link
                                            .as_ref()
                                            .filter(|link| !link.is_empty())
                                            .cloned()
                                    });
                                ProfileActionsBar(
                                    ProfileActionsContext {
                                        boosts,
                                        chat,
                                        is_user,
                                        is_muted,
                                        public_link,
                                        services,
                                        messages,
                                        admin_log_vm,
                                        member_actions_vm,
                                    },
                                    palette,
                                );
                                let private_no_forwards =
                                    info.extended.private_no_forwards.unwrap_or_default();
                                if is_user || expanded {
                                    FlowRow(
                                        Modifier::empty().fill_max_width(),
                                        FlowSpec::new()
                                            .main_axis_spacing(8.0)
                                            .cross_axis_spacing(6.0),
                                        move || {
                                            if let ChatId::User(uid) = chat {
                                                PillButton(
                                                    "Message".to_string(),
                                                    palette.accent,
                                                    palette.text_on_accent,
                                                    Modifier::empty().test_tag("info-message-btn"),
                                                    move || {
                                                        services
                                                            .get()
                                                            .telegram
                                                            .dispatch(ClientCommand::CloseChatInfo);
                                                        services.get().telegram.dispatch(
                                                            ClientCommand::OpenChat(Some(chat)),
                                                        );
                                                    },
                                                );
                                                let call_name_a = title_for_call.clone();
                                                PillButton(
                                                    "Voice call".to_string(),
                                                    palette.accent_soft,
                                                    palette.accent_text,
                                                    Modifier::empty()
                                                        .test_tag("info-voice-call-btn"),
                                                    move || {
                                                        services
                                                            .get()
                                                            .telegram
                                                            .dispatch(ClientCommand::CloseChatInfo);
                                                        services.get().telegram.dispatch(
                                                            ClientCommand::StartCall {
                                                                user_id: uid,
                                                                access_hash,
                                                                peer_name: call_name_a.clone(),
                                                                media: CallMedia::Audio,
                                                            },
                                                        );
                                                    },
                                                );
                                                let call_name_v = title_for_call.clone();
                                                PillButton(
                                                    "Video call".to_string(),
                                                    palette.accent_soft,
                                                    palette.accent_text,
                                                    Modifier::empty()
                                                        .test_tag("info-video-call-btn"),
                                                    move || {
                                                        services
                                                            .get()
                                                            .telegram
                                                            .dispatch(ClientCommand::CloseChatInfo);
                                                        services.get().telegram.dispatch(
                                                            ClientCommand::StartCall {
                                                                user_id: uid,
                                                                access_hash,
                                                                peer_name: call_name_v.clone(),
                                                                media: CallMedia::Video,
                                                            },
                                                        );
                                                    },
                                                );
                                            }

                                            if !expanded {
                                                return;
                                            }
                                            if !chat.is_secret() {
                                                PillButton(
                                                    "Notifications".to_string(),
                                                    palette.surface,
                                                    palette.accent_text,
                                                    Modifier::empty()
                                                        .test_tag("info-notify-settings"),
                                                    move || notify_vm.get().on_open_peer(chat),
                                                );
                                            }
                                            PillButton(
                                                "Chat Wallpaper".to_string(),
                                                palette.surface,
                                                palette.accent_text,
                                                Modifier::empty()
                                                    .test_tag("info-chat-wallpaper-btn"),
                                                move || show_chat_appearance.set(true),
                                            );
                                            if matches!(chat, ChatId::Channel(_)) {
                                                let action = if is_member {
                                                    ChannelMembershipAction::Leave
                                                } else {
                                                    ChannelMembershipAction::Join
                                                };
                                                PillButton(
                                                    match (is_channel, is_member) {
                                                        (true, true) => "Leave channel",
                                                        (true, false) => "Join channel",
                                                        (false, true) => "Leave group",
                                                        (false, false) => "Join group",
                                                    }
                                                    .to_string(),
                                                    if is_member {
                                                        palette.surface
                                                    } else {
                                                        palette.accent
                                                    },
                                                    if is_member {
                                                        palette.danger_red
                                                    } else {
                                                        palette.text_on_accent
                                                    },
                                                    Modifier::empty()
                                                        .test_tag("info-membership-btn"),
                                                    move || {
                                                        services.get().telegram.dispatch(
                                                        ClientCommand::UpdateChannelMembership {
                                                            chat,
                                                            action,
                                                        },
                                                    );
                                                    },
                                                );
                                            }
                                            if is_user {
                                                let action = if blocked {
                                                    BlockAction::Unblock
                                                } else {
                                                    BlockAction::Block
                                                };
                                                PillButton(
                                                    if blocked {
                                                        "Unblock user"
                                                    } else {
                                                        "Block user"
                                                    }
                                                    .to_string(),
                                                    palette.surface,
                                                    if blocked {
                                                        palette.accent_text
                                                    } else {
                                                        palette.danger_red
                                                    },
                                                    Modifier::empty().test_tag("info-block-btn"),
                                                    move || {
                                                        services.get().telegram.dispatch(
                                                            ClientCommand::UpdateUserBlock {
                                                                chat,
                                                                action,
                                                            },
                                                        );
                                                    },
                                                );
                                            }
                                            let is_self_chat = matches!(
                                                chat,
                                                ChatId::User(uid)
                                                    if services
                                                        .get()
                                                        .telegram
                                                        .profile()
                                                        .value()
                                                        .is_some_and(|p| p.user_id == uid)
                                            );
                                            if !chat.is_secret() && !is_self_chat {
                                                PillButton(
                                                    "Report".to_string(),
                                                    palette.surface,
                                                    palette.danger_red,
                                                    Modifier::empty().test_tag("info-report-btn"),
                                                    move || {
                                                        services.get().telegram.dispatch(
                                                            ClientCommand::StartPeerReport(chat),
                                                        );
                                                    },
                                                );
                                            }
                                            if !is_user && !chat.is_secret() {
                                                PillButton(
                                                    "Edit Settings".to_string(),
                                                    palette.accent_soft,
                                                    palette.accent_text,
                                                    Modifier::empty()
                                                        .test_tag("chat-info-edit-settings"),
                                                    move || {
                                                        settings_vm.get().on_open(chat);
                                                    },
                                                );
                                            }
                                            if !is_user && !chat.is_secret() {
                                                PillButton(
                                                    "Moderation".to_string(),
                                                    palette.accent_soft,
                                                    palette.accent_text,
                                                    Modifier::empty()
                                                        .test_tag("chat-info-moderation"),
                                                    move || mod_vm.get().on_open(chat),
                                                );
                                            }
                                            if history_cleanup.can_set_auto_delete {
                                                PillButton(
                                                    format!(
                                                        "Auto-delete: {}",
                                                        crangram_client::format_auto_delete_ttl(
                                                            history_cleanup.auto_delete_ttl
                                                        )
                                                    ),
                                                    palette.surface,
                                                    palette.accent_text,
                                                    Modifier::empty()
                                                        .test_tag("info-auto-delete-btn"),
                                                    move || show_auto_delete.set(true),
                                                );
                                            }
                                            PillButton(
                                                "Clear history".to_string(),
                                                palette.surface,
                                                palette.danger_red,
                                                Modifier::empty().test_tag("info-clear-btn"),
                                                move || show_history_cleanup.set(true),
                                            );
                                        },
                                    );
                                }
                                if info.loading {
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                8.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            CircularProgressIndicator(
                                                Modifier::empty().size_points(14.0, 14.0),
                                                palette.accent,
                                                2.0,
                                            );
                                            Text(
                                                "Loading profile details…",
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::MEDIUM,
                                                    palette.text_muted,
                                                ),
                                            );
                                        },
                                    );
                                }

                                let bio = info.bio.clone();
                                let username = info.username.clone().filter(|u| !u.is_empty());
                                let phone = info.phone.clone().filter(|p| !p.is_empty());
                                let invite = info.invite_link.clone().filter(|l| !l.is_empty());
                                let linked_id = info.linked_chat_id;
                                let linked_community = services
                                    .get()
                                    .telegram
                                    .community_discovery()
                                    .collectAsStateWithLifecycle()
                                    .get()
                                    .linked_community
                                    .clone()
                                    .filter(|link| link.for_chat == chat);
                                let linked_label = info
                                    .linked_chat_title
                                    .clone()
                                    .unwrap_or_else(|| "Linked chat".to_string());
                                let linked_kind = if info.is_channel {
                                    "Linked discussion group"
                                } else {
                                    "Linked channel"
                                };
                                let has_info_card = !bio.is_empty()
                                    || username.is_some()
                                    || phone.is_some()
                                    || invite.is_some()
                                    || linked_id.is_some()
                                    || linked_community.is_some();
                                if has_info_card {
                                    Column(
                                        glass_modal_modifier(
                                            Modifier::empty().fill_max_width(),
                                            20.0,
                                            palette,
                                        )
                                        .padding_symmetric(14.0, 4.0),
                                        ColumnSpec::new(),
                                        move || {
                                            let mut has_prev = false;
                                            if !bio.is_empty() {
                                                has_prev = true;
                                                let bio_text = bio.clone();
                                                Column(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .padding_vertical(10.0),
                                                    ColumnSpec::new().vertical_arrangement(
                                                        LinearArrangement::SpacedBy(3.0),
                                                    ),
                                                    move || {
                                                        Text(
                                                            "About",
                                                            Modifier::empty(),
                                                            text_style(
                                                                12.0,
                                                                FontWeight::SEMI_BOLD,
                                                                palette.accent_text,
                                                            ),
                                                        );
                                                        Text(
                                                            bio_text.clone(),
                                                            Modifier::empty(),
                                                            text_style(
                                                                14.0,
                                                                FontWeight::NORMAL,
                                                                palette.text_primary,
                                                            ),
                                                        );
                                                    },
                                                );
                                            }
                                            if let Some(handle) = username.clone() {
                                                if has_prev {
                                                    GlassHairline(palette, 0.0, 0.0);
                                                }
                                                has_prev = true;
                                                let label = format!("@{handle}");
                                                let copy_val = label.clone();
                                                Row(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .clickable(move |_: Point| {
                                                            clipboard_write_text(&copy_val);
                                                        })
                                                        .padding_vertical(11.0),
                                                    RowSpec::new()
                                                        .horizontal_arrangement(
                                                            LinearArrangement::SpaceBetween,
                                                        )
                                                        .vertical_alignment(
                                                            VerticalAlignment::CenterVertically,
                                                        ),
                                                    move || {
                                                        TextWithOptions(
                                                            label.clone(),
                                                            Modifier::empty().weight(1.0),
                                                            text_style(
                                                                14.5,
                                                                FontWeight::SEMI_BOLD,
                                                                palette.accent_text,
                                                            ),
                                                            single_line_options(),
                                                        );
                                                        VectorIcon(
                                                            IconKind::Copy,
                                                            palette.text_primary,
                                                            18.0,
                                                        );
                                                    },
                                                );
                                            }
                                            if let Some(ph) = phone.clone() {
                                                if has_prev {
                                                    GlassHairline(palette, 0.0, 0.0);
                                                }
                                                has_prev = true;
                                                let copy_val = ph.clone();
                                                Row(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .clickable(move |_: Point| {
                                                            clipboard_write_text(&copy_val);
                                                        })
                                                        .padding_vertical(11.0),
                                                    RowSpec::new()
                                                        .horizontal_arrangement(
                                                            LinearArrangement::SpaceBetween,
                                                        )
                                                        .vertical_alignment(
                                                            VerticalAlignment::CenterVertically,
                                                        ),
                                                    move || {
                                                        TextWithOptions(
                                                            ph.clone(),
                                                            Modifier::empty().weight(1.0),
                                                            text_style(
                                                                14.0,
                                                                FontWeight::MEDIUM,
                                                                palette.text_primary,
                                                            ),
                                                            single_line_options(),
                                                        );
                                                        VectorIcon(
                                                            IconKind::Copy,
                                                            palette.text_secondary,
                                                            17.0,
                                                        );
                                                    },
                                                );
                                            }
                                            if let Some(link) = invite.clone() {
                                                if has_prev {
                                                    GlassHairline(palette, 0.0, 0.0);
                                                }
                                                has_prev = true;
                                                let copy_link = link.clone();
                                                Row(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .clickable(move |_: Point| {
                                                            clipboard_write_text(&copy_link);
                                                        })
                                                        .padding_vertical(11.0),
                                                    RowSpec::new()
                                                        .horizontal_arrangement(
                                                            LinearArrangement::SpaceBetween,
                                                        )
                                                        .vertical_alignment(
                                                            VerticalAlignment::CenterVertically,
                                                        ),
                                                    move || {
                                                        TextWithOptions(
                                                            link.clone(),
                                                            Modifier::empty().weight(1.0),
                                                            text_style(
                                                                13.5,
                                                                FontWeight::MEDIUM,
                                                                palette.accent_text,
                                                            ),
                                                            single_line_options(),
                                                        );
                                                        VectorIcon(
                                                            IconKind::Copy,
                                                            palette.text_secondary,
                                                            17.0,
                                                        );
                                                    },
                                                );
                                            }
                                            if let Some(target_id) = linked_id {
                                                if has_prev {
                                                    GlassHairline(palette, 0.0, 0.0);
                                                }
                                                has_prev = true;
                                                let lbl = linked_label.clone();
                                                Row(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .test_tag("info-linked-chat")
                                                        .clickable(move |_: Point| {
                                                            services.get().telegram.dispatch(
                                                                ClientCommand::OpenChatInfo(
                                                                    target_id,
                                                                ),
                                                            );
                                                        })
                                                        .padding_vertical(10.0),
                                                    RowSpec::new()
                                                        .horizontal_arrangement(
                                                            LinearArrangement::SpaceBetween,
                                                        )
                                                        .vertical_alignment(
                                                            VerticalAlignment::CenterVertically,
                                                        ),
                                                    move || {
                                                        let lbl_inner = lbl.clone();
                                                        Column(
                                                            Modifier::empty().weight(1.0),
                                                            ColumnSpec::new().vertical_arrangement(
                                                                LinearArrangement::SpacedBy(2.0),
                                                            ),
                                                            move || {
                                                                Text(
                                                                    linked_kind,
                                                                    Modifier::empty(),
                                                                    text_style(
                                                                        12.0,
                                                                        FontWeight::SEMI_BOLD,
                                                                        palette.accent_text,
                                                                    ),
                                                                );
                                                                TextWithOptions(
                                                                    lbl_inner.clone(),
                                                                    Modifier::empty(),
                                                                    text_style(
                                                                        14.5,
                                                                        FontWeight::BOLD,
                                                                        palette.text_primary,
                                                                    ),
                                                                    single_line_options(),
                                                                );
                                                            },
                                                        );
                                                        VectorIcon(
                                                            IconKind::ChevronRight,
                                                            palette.text_secondary,
                                                            17.0,
                                                        );
                                                    },
                                                );
                                            }
                                            if let Some(comm) = linked_community.clone() {
                                                if has_prev {
                                                    GlassHairline(palette, 0.0, 0.0);
                                                }
                                                let cid = comm.community_id;
                                                let comm_label = comm
                                                    .title
                                                    .unwrap_or_else(|| format!("Community #{cid}"));
                                                Row(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .test_tag("chat-info-linked-community")
                                                        .clickable(move |_: Point| {
                                                            services.get().telegram.dispatch(
                                                                ClientCommand::OpenCommunity {
                                                                    community_id: cid,
                                                                },
                                                            );
                                                        })
                                                        .padding_vertical(10.0),
                                                    RowSpec::new()
                                                        .horizontal_arrangement(
                                                            LinearArrangement::SpaceBetween,
                                                        )
                                                        .vertical_alignment(
                                                            VerticalAlignment::CenterVertically,
                                                        ),
                                                    move || {
                                                        let lbl_inner = comm_label.clone();
                                                        Column(
                                                            Modifier::empty().weight(1.0),
                                                            ColumnSpec::new().vertical_arrangement(
                                                                LinearArrangement::SpacedBy(2.0),
                                                            ),
                                                            move || {
                                                                Text(
                                                                    "Linked community",
                                                                    Modifier::empty(),
                                                                    text_style(
                                                                        12.0,
                                                                        FontWeight::SEMI_BOLD,
                                                                        palette.accent_text,
                                                                    ),
                                                                );
                                                                TextWithOptions(
                                                                    lbl_inner.clone(),
                                                                    Modifier::empty(),
                                                                    text_style(
                                                                        14.5,
                                                                        FontWeight::BOLD,
                                                                        palette.text_primary,
                                                                    ),
                                                                    single_line_options(),
                                                                );
                                                            },
                                                        );
                                                        VectorIcon(
                                                            IconKind::ChevronRight,
                                                            palette.text_secondary,
                                                            17.0,
                                                        );
                                                    },
                                                );
                                            }
                                        },
                                    );
                                }

                                let is_self_profile = matches!(
                                    chat,
                                    ChatId::User(uid)
                                        if services
                                            .get()
                                            .telegram
                                            .profile()
                                            .value()
                                            .is_some_and(|p| p.user_id == uid)
                                );
                                crate::chat_info_extended::ExtendedProfileSection(
                                    Arc::clone(&info),
                                    if expanded {
                                        crate::chat_info_extended::ExtendedProfileMode::Expanded
                                    } else {
                                        crate::chat_info_extended::ExtendedProfileMode::Compact
                                    },
                                    services,
                                    messages,
                                    palette,
                                );

                                let show_private_no_forwards = is_user
                                    && !is_self_profile
                                    && (expanded
                                        || private_no_forwards.is_protected()
                                        || private_no_forwards.pending_request_msg_id.is_some());
                                if show_private_no_forwards {
                                    let next_enabled = !private_no_forwards.my_enabled;
                                    crate::private_no_forwards_ui::PrivateNoForwardsProfileCard(
                                        private_no_forwards,
                                        palette,
                                        Callback::new(move || {
                                            services.get().telegram.dispatch(
                                                ClientCommand::TogglePrivateNoForwards {
                                                    chat,
                                                    enabled: next_enabled,
                                                    request_msg_id: private_no_forwards
                                                        .pending_request_msg_id,
                                                },
                                            );
                                        }),
                                    );
                                }

                                if !is_user && !chat.is_secret() {
                                    PillButton(
                                        "Invite Links & Requests".to_owned(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("chat-info-invites"),
                                        move || {
                                            invites_vm.get().on_open(chat);
                                        },
                                    );
                                }

                                SharedTabs(
                                    profile,
                                    info.active_tab,
                                    has_members,
                                    active_mode,
                                    palette,
                                );
                            },
                        );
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
            HeaderVeil(is_covered.get(), HeaderWords::line(insets.top), palette);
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
                            more.set(!more.get_non_reactive());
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
    if show_avatar_gallery.get()
        && let Some(raw) = gallery_avatar_bytes.filter(|b| !b.is_empty())
    {
        let item = avatar_gallery_item(
            chat,
            raw,
            gallery_title,
            gallery_username
                .as_deref()
                .map(|u| format!("@{u}"))
                .unwrap_or_default(),
        );
        MediaGalleryDialog(
            vec![item],
            (chat, 0),
            palette,
            Callback::new(move || show_avatar_gallery.set(false)),
            None,
        );
    }
    crate::peer_notify_dialog::PeerNotifyDialog(notify_vm, palette);
}

#[derive(Clone, PartialEq)]
struct ProfileActionsContext {
    boosts: Handle<crate::presentation::ChannelBoostViewModel>,
    chat: ChatId,
    is_user: bool,
    is_muted: bool,
    public_link: Option<String>,
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    admin_log_vm: Handle<AdminLogViewModel>,
    member_actions_vm: Handle<MemberActionsViewModel>,
}

#[composable]
fn ProfileActionsBar(ctx: ProfileActionsContext, palette: CrangramPalette) {
    let ProfileActionsContext {
        boosts,
        chat,
        is_user,
        is_muted,
        public_link,
        services,
        messages,
        admin_log_vm,
        member_actions_vm,
    } = ctx;
    if is_user {
        Row(
            crate::glass::panel(Modifier::empty().fill_max_width(), 26.0, palette.surface)
                .padding_symmetric(6.0, 5.0),
            RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                ProfileAction(
                    if is_muted {
                        IconKind::Speaker
                    } else {
                        IconKind::Muted
                    },
                    if is_muted { "Unmute" } else { "Mute" },
                    "info-mute",
                    true,
                    palette,
                    move || {
                        services.get().telegram.dispatch(ClientCommand::MuteDialog {
                            chat,
                            muted: !is_muted,
                        });
                    },
                );
                GlassVerticalDivider(palette, 26.0);
                ProfileAction(
                    IconKind::Search,
                    "Search",
                    "info-search",
                    true,
                    palette,
                    move || {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::CloseChatInfo);
                        messages.get().send(AppEvent::SearchInChat(chat));
                    },
                );
                if let Some(url) = public_link.clone() {
                    GlassVerticalDivider(palette, 26.0);
                    ProfileAction(
                        IconKind::Share,
                        "Share",
                        "info-copy-link",
                        true,
                        palette,
                        move || clipboard_write_text(&url),
                    );
                }
            },
        );
        return;
    }

    FlowRow(
        crate::glass::panel(Modifier::empty().fill_max_width(), 22.0, palette.surface)
            .padding_symmetric(6.0, 5.0),
        FlowSpec::new()
            .main_axis_spacing(2.0)
            .cross_axis_spacing(4.0),
        move || {
            ProfileAction(
                if is_muted {
                    IconKind::Speaker
                } else {
                    IconKind::Muted
                },
                if is_muted { "Unmute" } else { "Mute" },
                "info-mute",
                false,
                palette,
                move || {
                    services.get().telegram.dispatch(ClientCommand::MuteDialog {
                        chat,
                        muted: !is_muted,
                    });
                },
            );
            ProfileAction(
                IconKind::Search,
                "Search",
                "info-search",
                false,
                palette,
                move || {
                    services
                        .get()
                        .telegram
                        .dispatch(ClientCommand::CloseChatInfo);
                    messages.get().send(AppEvent::SearchInChat(chat));
                },
            );
            if let Some(url) = public_link.clone() {
                ProfileAction(
                    IconKind::Share,
                    "Share",
                    "info-copy-link",
                    false,
                    palette,
                    move || clipboard_write_text(&url),
                );
            }
            if matches!(chat, ChatId::Group(_) | ChatId::Channel(_)) {
                ProfileAction(
                    IconKind::Phone,
                    "Voice / Live",
                    "chat-info-group-call-btn",
                    false,
                    palette,
                    move || {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::OpenGroupCallSheet(chat));
                    },
                );
            }
            if matches!(chat, ChatId::Channel(_)) {
                ProfileAction(
                    IconKind::Send,
                    "Direct",
                    "chat-info-direct-messages-btn",
                    false,
                    palette,
                    move || {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::OpenChannelDirectInbox { channel: chat });
                    },
                );
                ProfileAction(
                    IconKind::Flame,
                    "Boost",
                    "chat-info-boost",
                    false,
                    palette,
                    move || {
                        boosts
                            .get()
                            .on_action(crangram_client::BoostAction::Open(chat));
                    },
                );
                ProfileAction(
                    IconKind::Stats,
                    "Statistics",
                    "chat-info-stats-btn",
                    false,
                    palette,
                    move || {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::OpenChatStats { chat });
                    },
                );
                ProfileAction(
                    IconKind::Photo,
                    "Story",
                    "chat-info-channel-story-btn",
                    false,
                    palette,
                    move || {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::OpenChannelStoryComposer { channel: chat });
                    },
                );
                ProfileAction(
                    IconKind::Search,
                    "Similar",
                    "chat-info-similar-btn",
                    false,
                    palette,
                    move || {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::OpenSimilarChannels {
                                channel: Some(chat),
                            });
                    },
                );
                ProfileAction(
                    IconKind::Shield,
                    "Admin Log",
                    "chat-info-admin-log",
                    false,
                    palette,
                    move || {
                        admin_log_vm.get().on_open_or_filter(
                            chat,
                            String::new(),
                            crangram_client::AdminLogFilter::all(),
                            Vec::new(),
                        );
                    },
                );
            }
            if !chat.is_secret() {
                ProfileAction(
                    IconKind::Document,
                    "Welcome",
                    "chat-info-welcome-ephemeral-btn",
                    false,
                    palette,
                    move || {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::OpenGroupEphemeralPanel { chat });
                    },
                );
                ProfileAction(
                    IconKind::Search,
                    "Members",
                    "chat-info-members-manage",
                    false,
                    palette,
                    move || {
                        member_actions_vm.get().on_search(
                            chat,
                            crangram_client::MemberSearchFilter::AllMembers,
                            String::new(),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn ProfileAction(
    icon: IconKind,
    label: &'static str,
    tag: &'static str,
    expand: bool,
    palette: CrangramPalette,
    action: impl Fn() + 'static,
) {
    let (modifier, horizontal, vertical) = if expand {
        (Modifier::empty().weight(1.0), 2.0, 4.0)
    } else {
        (Modifier::empty().width_in(64.0, f32::INFINITY), 6.0, 3.0)
    };
    Column(
        modifier
            .test_tag(tag)
            .clickable(move |_: Point| action())
            .minimum_interactive_component_size()
            .padding_symmetric(horizontal, vertical),
        ColumnSpec::new()
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally)
            .vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
        move || {
            VectorIcon(icon, palette.text_primary, 21.0);
            TextWithOptions(
                label,
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
                single_line_options(),
            );
        },
    );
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
            .clickable(move |_: Point| on_click())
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
            if position.has_trailing_divider() {
                GlassHairline(palette, 62.0, 12.0);
            }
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
            if position.has_trailing_divider() {
                GlassHairline(palette, 68.0, 12.0);
            }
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
