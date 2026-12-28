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
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, ContentScale, HorizontalAlignment,
        ImageRequest, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope, LinearArrangement,
        Modifier, PaddingValues, Point, Row, RowSpec, ScrollState, Text, TextWithOptions,
        VerticalAlignment, composable, remember, rememberLazyListState, rememberMutableStateOf,
        window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, Dialog, DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    media_gallery::{MediaGalleryDialog, single_photo_gallery_item},
    presentation::{AppEvent, AppMessages, MediaPlayerViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, PillButton, content_image_key,
        format_compact_u32, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum InfoTabMode {
    Shared,
    Members,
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
    Dialog(
        DialogSpec::default().with_window_insets(false),
        move |_| {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseChatInfo);
        },
        move || {
            ChatInfoContents(info.clone(), services, messages, media, palette);
        },
    );
}

#[composable]
fn ChatInfoContents(
    info: ChatInfoView,
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    media: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let confirm_clear = rememberMutableStateOf(|| false);
    let show_avatar_gallery = rememberMutableStateOf(|| false);
    let tab_mode = rememberMutableStateOf(|| InfoTabMode::Shared);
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
    let gallery_avatar_bytes = info.avatar_bytes.clone();
    let gallery_title = info.title.clone();
    let gallery_username = info.username.clone();

    let more = rememberMutableStateOf(|| false);
    let list = rememberLazyListState();
    let insets = window_insets().safe_area;
    let info = Arc::new(info);
    Box(
        Modifier::empty()
            .fill_max_size()
            .test_tag("chat-info-modal"),
        BoxSpec::new().content_alignment(Alignment::TOP_CENTER),
        move || {
            crate::glass::Wallpaper(palette);
            let info = Arc::clone(&info);
            let members = Arc::clone(&members);
            let shared_items = Arc::clone(&shared_items);
            let subtitle = subtitle.clone();
            LazyColumn(
                Modifier::empty()
                    .width_in(0.0, 600.0)
                    .fill_max_size()
                    .padding_each(
                        insets.left + 10.0,
                        insets.top,
                        insets.right + 10.0,
                        insets.bottom,
                    )
                    .clip_to_bounds(),
                list,
                LazyColumnSpec::new().content_padding(PaddingValues::symmetric(0.0, 10.0)),
                move |scope| {
                    let header = Arc::clone(&info);
                    let sub = subtitle.clone();
                    scope.items(LazyItems::new(1).content_type(|_| 2), move |_| {
                        let info = Arc::clone(&header);
                        let sub_hdr = sub.clone();
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_symmetric(0.0, 6.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(9.0)),
                            move || {
                                let title_hdr = info.title.clone();
                                let avatar_bytes = info.avatar_bytes.clone();
                                let avatar_color = info.avatar_color;
                                let avatar_size = 138.0;
                                let verified = info.verified;
                                let sub = sub_hdr.clone();
                                Box(
                                    Modifier::empty().fill_max_width(),
                                    BoxSpec::new().content_alignment(Alignment::TOP_CENTER),
                                    move || {
                                        VectorIconButtonWithModifier(
                                            IconKind::Back,
                                            IconButtonSpec::round(
                                                palette.surface,
                                                palette.text_primary,
                                                42.0,
                                            ),
                                            Modifier::empty().align(Alignment::TOP_START),
                                            move || {
                                                services
                                                    .get()
                                                    .telegram
                                                    .dispatch(ClientCommand::CloseChatInfo);
                                            },
                                        );
                                        VectorIconButtonWithModifier(
                                            IconKind::More,
                                            IconButtonSpec::round(
                                                palette.surface,
                                                palette.text_primary,
                                                42.0,
                                            ),
                                            Modifier::empty()
                                                .align(Alignment::TOP_END)
                                                .test_tag("info-more"),
                                            move || {
                                                more.set(!more.get_non_reactive());
                                                confirm_clear.set(false);
                                            },
                                        );
                                        let title = title_hdr.clone();
                                        let sub = sub.clone();
                                        let avatar_bytes = avatar_bytes.clone();
                                        Column(
                                            Modifier::empty().padding_symmetric(46.0, 0.0),
                                            ColumnSpec::new()
                                                .horizontal_alignment(
                                                    HorizontalAlignment::CenterHorizontally,
                                                )
                                                .vertical_arrangement(LinearArrangement::SpacedBy(
                                                    5.0,
                                                )),
                                            move || {
                                                let title_hdr = title.clone();
                                                let av_bytes_click = avatar_bytes.clone();
                                                let mut av_mod = Modifier::empty()
                                                    .rounded_corners(avatar_size * 0.5);
                                                if av_bytes_click
                                                    .as_ref()
                                                    .is_some_and(|b| !b.is_empty())
                                                {
                                                    av_mod = av_mod
                                                        .test_tag("info-avatar-btn")
                                                        .clickable(move |_: Point| {
                                                            show_avatar_gallery.set(true);
                                                        });
                                                }
                                                let title_av = title_hdr;
                                                let av_bytes_inner = avatar_bytes.clone();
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
                                                });

                                                let label = if verified {
                                                    format!("{title} ✓")
                                                } else {
                                                    title.clone()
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
                                    },
                                );
                                let blocked = info.blocked;
                                let is_member = info.is_member;
                                let expanded = more.get();
                                let confirming = confirm_clear.get();
                                let title_for_call = info.title.clone();
                                let public_link = info
                                    .username
                                    .as_ref()
                                    .filter(|name| !name.is_empty())
                                    .map(|name| format!("https://t.me/{name}"));
                                Row(
                                    crate::glass::panel(
                                        Modifier::empty().fill_max_width(),
                                        25.0,
                                        palette.surface,
                                    )
                                    .padding_symmetric(7.0, 4.0),
                                    RowSpec::new()
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        ProfileAction(
                                            if is_muted {
                                                IconKind::Speaker
                                            } else {
                                                IconKind::Muted
                                            },
                                            if is_muted { "Unmute" } else { "Mute" },
                                            "info-mute",
                                            palette,
                                            move || {
                                                services.get().telegram.dispatch(
                                                    ClientCommand::MuteDialog {
                                                        chat,
                                                        muted: !is_muted,
                                                    },
                                                );
                                            },
                                        );
                                        if is_open {
                                            ProfileAction(
                                                IconKind::Search,
                                                "Search",
                                                "info-search",
                                                palette,
                                                move || {
                                                    messages
                                                        .get()
                                                        .send(AppEvent::SearchInChat(chat));
                                                },
                                            );
                                        }
                                        if let Some(url) = public_link.clone() {
                                            ProfileAction(
                                                IconKind::Copy,
                                                "Copy link",
                                                "info-copy-link",
                                                palette,
                                                move || clipboard_write_text(&url),
                                            );
                                        }
                                    },
                                );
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
                                            if is_channel {
                                                let action = if is_member {
                                                    ChannelMembershipAction::Leave
                                                } else {
                                                    ChannelMembershipAction::Join
                                                };
                                                PillButton(
                                                    if is_member {
                                                        "Leave channel"
                                                    } else {
                                                        "Join channel"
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
                                            if confirming {
                                                PillButton(
                                                    "Confirm clear".to_string(),
                                                    palette.danger_red,
                                                    Color::from_rgb_u8(255, 255, 255),
                                                    Modifier::empty()
                                                        .test_tag("info-clear-confirm"),
                                                    move || {
                                                        confirm_clear.set(false);
                                                        services.get().telegram.dispatch(
                                                            ClientCommand::ClearChatHistory(chat),
                                                        );
                                                    },
                                                );
                                            } else {
                                                PillButton(
                                                    "Clear history".to_string(),
                                                    palette.surface,
                                                    palette.danger_red,
                                                    Modifier::empty().test_tag("info-clear-btn"),
                                                    move || confirm_clear.set(true),
                                                );
                                            }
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

                                if !info.bio.is_empty() {
                                    let bio = info.bio.clone();
                                    Column(
                                        crate::glass::panel(
                                            Modifier::empty().fill_max_width(),
                                            16.0,
                                            palette.surface,
                                        )
                                        .padding(10.0),
                                        ColumnSpec::new()
                                            .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                        move || {
                                            Text(
                                                "About",
                                                Modifier::empty(),
                                                text_style(
                                                    11.0,
                                                    FontWeight::SEMI_BOLD,
                                                    palette.accent_text,
                                                ),
                                            );
                                            Text(
                                                bio.clone(),
                                                Modifier::empty(),
                                                text_style(
                                                    13.0,
                                                    FontWeight::NORMAL,
                                                    palette.text_primary,
                                                ),
                                            );
                                        },
                                    );
                                }

                                let username = info.username.clone();
                                let phone = info.phone.clone();
                                let invite = info.invite_link.clone();
                                if username.is_some() || phone.is_some() || invite.is_some() {
                                    FlowRow(
                                        Modifier::empty().fill_max_width(),
                                        FlowSpec::new()
                                            .main_axis_spacing(8.0)
                                            .cross_axis_spacing(6.0),
                                        move || {
                                            if let Some(handle) = username.clone() {
                                                let label = format!("@{handle}");
                                                let copy_val = label.clone();
                                                PillButton(
                                                    label,
                                                    palette.accent_soft,
                                                    palette.accent_text,
                                                    Modifier::empty(),
                                                    move || clipboard_write_text(&copy_val),
                                                );
                                            }
                                            if let Some(ph) = phone.clone() {
                                                let copy_val = ph.clone();
                                                PillButton(
                                                    ph,
                                                    palette.surface,
                                                    palette.text_primary,
                                                    Modifier::empty(),
                                                    move || clipboard_write_text(&copy_val),
                                                );
                                            }
                                            if let Some(link) = invite.clone() {
                                                PillButton(
                                                    "Copy invite link".to_string(),
                                                    palette.surface,
                                                    palette.accent_text,
                                                    Modifier::empty(),
                                                    move || clipboard_write_text(&link),
                                                );
                                            }
                                        },
                                    );
                                }

                                if let Some(linked_id) = info.linked_chat_id {
                                    let linked_label = info
                                        .linked_chat_title
                                        .clone()
                                        .unwrap_or_else(|| "Linked chat".to_string());
                                    let linked_kind = if info.is_channel {
                                        "Linked discussion group"
                                    } else {
                                        "Linked channel"
                                    };
                                    Row(
                                        crate::glass::panel(
                                            Modifier::empty().fill_max_width(),
                                            16.0,
                                            palette.surface,
                                        )
                                        .test_tag("info-linked-chat")
                                        .clickable(move |_: Point| {
                                            services
                                                .get()
                                                .telegram
                                                .dispatch(ClientCommand::OpenChatInfo(linked_id));
                                        })
                                        .padding_symmetric(12.0, 8.0),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            let lbl = linked_label.clone();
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
                                                            11.0,
                                                            FontWeight::SEMI_BOLD,
                                                            palette.accent_text,
                                                        ),
                                                    );
                                                    TextWithOptions(
                                                        lbl.clone(),
                                                        Modifier::empty(),
                                                        text_style(
                                                            13.5,
                                                            FontWeight::SEMI_BOLD,
                                                            palette.text_primary,
                                                        ),
                                                        single_line_options(),
                                                    );
                                                },
                                            );
                                            PillButton(
                                                "Open".to_string(),
                                                palette.accent_soft,
                                                palette.accent_text,
                                                Modifier::empty(),
                                                move || {
                                                    services
                                                        .get()
                                                        .telegram
                                                        .dispatch(ClientCommand::CloseChatInfo);
                                                    services.get().telegram.dispatch(
                                                        ClientCommand::OpenChat(Some(linked_id)),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                }

                                let active_tab = info.active_tab;

                                let tabs = remember(|| ScrollState::new(0.0)).with(|s| *s);
                                Row(
                                    crate::glass::panel(
                                        Modifier::empty().fill_max_width(),
                                        22.0,
                                        palette.surface,
                                    )
                                    .clip_to_bounds()
                                    .horizontal_scroll(tabs, false),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(3.0)),
                                    move || {
                                        if has_members {
                                            let selected = active_mode == InfoTabMode::Members;
                                            PillButton(
                                                "Members".to_owned(),
                                                if selected {
                                                    palette.accent
                                                } else {
                                                    palette.surface
                                                },
                                                if selected {
                                                    palette.text_on_accent
                                                } else {
                                                    palette.text_secondary
                                                },
                                                Modifier::empty().test_tag("shared-tab-members"),
                                                move || tab_mode.set(InfoTabMode::Members),
                                            );
                                        }
                                        for (tab, label, tag) in [
                                            (SharedMediaTab::Media, "Media", "shared-tab-media"),
                                            (SharedMediaTab::Files, "Files", "shared-tab-files"),
                                            (SharedMediaTab::Links, "Links", "shared-tab-links"),
                                            (SharedMediaTab::Audio, "Audio", "shared-tab-audio"),
                                        ] {
                                            let selected = active_mode == InfoTabMode::Shared
                                                && active_tab == tab;
                                            PillButton(
                                                label.to_string(),
                                                if selected {
                                                    palette.accent
                                                } else {
                                                    palette.surface
                                                },
                                                if selected {
                                                    palette.text_on_accent
                                                } else {
                                                    palette.text_secondary
                                                },
                                                Modifier::empty().test_tag(tag),
                                                move || {
                                                    tab_mode.set(InfoTabMode::Shared);
                                                    services.get().telegram.dispatch(
                                                        ClientCommand::LoadSharedMedia {
                                                            chat,
                                                            tab,
                                                        },
                                                    );
                                                },
                                            );
                                        }
                                    },
                                );
                            },
                        );
                    });
                    if active_mode == InfoTabMode::Members {
                        let rows = Arc::clone(&members);
                        let keys = Arc::clone(&members);
                        scope.items(
                            LazyItems::new(rows.len())
                                .key(move |i| keys[i].user_id.cast_unsigned())
                                .content_type(|_| 1),
                            move |i| MemberInfoRow(rows[i].clone(), services, palette),
                        );
                    } else if shared_items.is_empty() {
                        let loading = info.shared_loading;
                        scope.items(LazyItems::new(1).content_type(|_| 3), move |_| {
                            Text(
                                if loading {
                                    "Loading shared items…"
                                } else {
                                    "Nothing shared in this tab yet"
                                },
                                Modifier::empty().padding(10.0),
                                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                            );
                        });
                    } else {
                        let rows = Arc::clone(&shared_items);
                        let keys = Arc::clone(&shared_items);
                        let audio = info.active_tab == SharedMediaTab::Audio;
                        scope.items(
                            LazyItems::new(rows.len())
                                .key(move |i| keys[i].message_id.cast_unsigned())
                                .content_type(|_| 0),
                            move |i| {
                                SharedMediaRow(
                                    chat,
                                    rows[i].clone(),
                                    audio,
                                    services,
                                    media,
                                    palette,
                                );
                            },
                        );
                    }
                },
            );
            CrangramVerticalScrollbar(
                list,
                palette,
                Modifier::empty().align(Alignment::CENTER_END),
            );
        },
    );
    if show_avatar_gallery.get()
        && let Some(raw) = gallery_avatar_bytes.filter(|b| !b.is_empty())
    {
        let item = single_photo_gallery_item(
            chat,
            0,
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
}

#[composable]
fn ProfileAction(
    icon: IconKind,
    label: &'static str,
    tag: &'static str,
    palette: CrangramPalette,
    action: impl Fn() + 'static,
) {
    Column(
        Modifier::empty()
            .weight(1.0)
            .test_tag(tag)
            .clickable(move |_: Point| action())
            .padding_symmetric(2.0, 4.0),
        ColumnSpec::new()
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally)
            .vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
        move || {
            VectorIcon(icon, palette.text_primary, 21.0);
            Text(
                label,
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
            );
        },
    );
}

#[composable]
fn MemberInfoRow(
    member: ChatMemberSummary,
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
    Row(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(0.0, 1.0),
            14.0,
            palette.surface,
        )
        .test_tag(format!("info-member-{uid}"))
        .clickable(move |_: Point| {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::OpenChatInfo(ChatId::User(uid)));
        })
        .padding_symmetric(10.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let name_col = name.clone();
            let sub_col = subtitle.clone();
            Avatar(
                name_col.clone(),
                AvatarSpec {
                    color_index,
                    size: 36.0,
                    online: member.online,
                    is_secret: false,
                    ring_color: palette.surface,
                    cache_key: Some(format!("member-avatar-{uid}")),
                    image_bytes: member.avatar_bytes.clone(),
                },
                palette,
            );
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                move || {
                    TextWithOptions(
                        name_col.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        sub_col.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
        },
    );
}

#[composable]
fn SharedMediaRow(
    chat: ChatId,
    item: SharedMediaItem,
    audio: bool,
    services: Handle<AppServices>,
    media: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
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
    Row(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(0.0, 1.0),
            14.0,
            palette.surface,
        )
        .test_tag(format!("shared-item-{msg_id}"))
        .clickable(move |_: Point| {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseChatInfo);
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
        .padding(8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if let Some(raw) = thumb.clone().filter(|b| !b.is_empty()) {
                let prefix = format!("shared-thumb-{}-{msg_id}", chat.stable_key());
                let key = content_image_key(&prefix, &raw);
                Box(
                    Modifier::empty()
                        .size_points(40.0, 40.0)
                        .rounded_corners(8.0)
                        .clip_to_bounds(),
                    BoxSpec::new(),
                    move || {
                        AsyncImage(
                            ImageRequest::bytes(key.clone(), raw.to_arc()),
                            Some("Shared item".to_string()),
                            Modifier::empty().fill_max_size(),
                            ContentScale::Crop,
                            || {},
                            |_| {},
                        );
                    },
                );
            }
            if audio && thumb.is_none() {
                VectorIcon(IconKind::Play, palette.accent_text, 26.0);
            }
            let title_col = title.clone();
            let sub_col = subtitle.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        title_col.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    if !sub_col.is_empty() {
                        TextWithOptions(
                            sub_col.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                            single_line_options(),
                        );
                    }
                },
            );
            Text(
                time.clone(),
                Modifier::empty(),
                text_style(10.5, FontWeight::NORMAL, palette.text_muted),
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
    parts.join(" · ")
}
