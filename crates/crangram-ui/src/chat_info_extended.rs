//! Extended profile cards inside `ChatInfoView`: birthday, personal channel, profile music,
//! peer colors, emoji status, contact-specific photos, and paginated groups in common (`D07`).

mod bot_chat;

use std::sync::Arc;

use crangram_client::{
    ChatId, ChatInfoView, ClientCommand, CommonChatSummary, CommonChatsPage, ContactPhotoAction,
    ProfileMusicAction, ProfileMusicTrack,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Point, Row, RowSpec, Text, TextOptions,
        TextOverflow, TextWithOptions, VerticalAlignment, composable, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconKind, VectorIcon},
    presentation::{AppMessages, AttachmentTarget, ExtendedProfileViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        ConfirmActionRow, PillButton, PillButtonEnabled, glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExtendedProfileMode {
    Compact,
    Expanded,
}

#[composable]
pub(crate) fn ExtendedProfileSection(
    info: Arc<ChatInfoView>,
    mode: ExtendedProfileMode,
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let self_user_id = services
        .get()
        .telegram
        .profile()
        .collectAsStateWithLifecycle()
        .get()
        .map(|p| p.user_id);
    let chat = info.chat;
    let ext = &info.extended;
    let is_other_user = matches!(chat, ChatId::User(uid) if Some(uid) != self_user_id);
    let show_contact_photo = is_other_user
        && (mode == ExtendedProfileMode::Expanded
            || ext.has_personal_photo
            || ext.has_fallback_photo
            || ext.contact_photo_busy
            || ext.contact_photo_status.is_some());
    let has_meta = !ext.business.is_empty()
        || ext.birthday.is_some()
        || ext.personal_channel.is_some()
        || ext.name_color.is_some()
        || ext.profile_color.is_some()
        || ext.emoji_status.is_some()
        || ext.pinned_music.is_some()
        || !ext.saved_music.is_empty();
    let has_common_chats = matches!(chat, ChatId::User(_))
        && (info.common_chats_count.is_some_and(|c| c > 0) || !ext.common_chats.is_empty());

    if !has_meta
        && !show_contact_photo
        && !has_common_chats
        && ext.gifts.is_none()
        && ext.gift_access.is_none()
        && !ext.accepts_collectibles
        && ext.bot_chat.is_none()
    {
        return;
    }

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("info-extended-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let ext_ref = &info.extended;
            if let Some(access) = &ext_ref.bot_chat {
                bot_chat::BotChatCard(chat, access, services, palette);
            }
            if has_meta {
                ExtendedMetaCard(Arc::clone(&info), self_user_id, services, palette);
            }
            if (ext_ref.gift_access.is_some() || ext_ref.accepts_collectibles) && !info.blocked {
                crate::gift_shop::SendGift(Arc::clone(&info), services, palette);
            }
            if let Some(gifts) = &ext_ref.gifts {
                crate::profile_gifts::Gifts(chat, Arc::clone(gifts), services, palette);
            }
            if show_contact_photo && let ChatId::User(uid) = chat {
                ContactPhotoCard(
                    ContactPhotoProps {
                        user_id: uid,
                        has_personal_photo: ext_ref.has_personal_photo,
                        has_fallback_photo: ext_ref.has_fallback_photo,
                        busy: ext_ref.contact_photo_busy,
                        status: ext_ref.contact_photo_status.clone(),
                    },
                    services,
                    messages,
                    palette,
                );
            }
            if has_common_chats {
                CommonChatsCard(
                    CommonChatsProps {
                        chat,
                        count: info.common_chats_count,
                        items: ext_ref.common_chats.clone(),
                        loaded: ext_ref.common_chats_loaded,
                        loading: ext_ref.common_chats_loading,
                        has_more: ext_ref.common_chats_has_more,
                    },
                    services,
                    palette,
                );
            }
        },
    );
}

#[composable]
fn ExtendedMetaCard(
    info: Arc<ChatInfoView>,
    self_user_id: Option<i64>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let chat = info.chat;
    let is_self = matches!(chat, ChatId::User(uid) if Some(uid) == self_user_id);
    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 20.0, palette)
            .padding_symmetric(14.0, 10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let ext = &info.extended;
            if !ext.business.is_empty() {
                crate::business_profile::BusinessDetails(chat, &ext.business, services, palette);
            }
            if let Some(bday) = ext.birthday {
                Column(
                    Modifier::empty().fill_max_width().test_tag("info-birthday"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                    move || {
                        Text(
                            "Birthday",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                        Text(
                            bday.format_label(),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                        );
                    },
                );
            }

            if let Some(ch) = ext.personal_channel.clone() {
                let target_chat = ch.chat;
                let subtitle = ch
                    .username
                    .as_deref()
                    .map(|u| format!("@{u}"))
                    .or_else(|| ch.member_count.map(|n| format!("{n} subscribers")));
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("info-personal-channel")
                        .clickable(move |_: Point| {
                            services
                                .get()
                                .telegram
                                .dispatch(ClientCommand::OpenChatInfo(target_chat));
                        })
                        .padding_vertical(4.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let title = ch.title.clone();
                        let sub = subtitle.clone();
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                            move || {
                                Text(
                                    "Personal channel",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                                );
                                TextWithOptions(
                                    title.clone(),
                                    Modifier::empty(),
                                    text_style(14.0, FontWeight::BOLD, palette.text_primary),
                                    single_line_options(),
                                );
                                if let Some(s) = &sub {
                                    Text(
                                        s.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.0,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                }
                            },
                        );
                        VectorIcon(IconKind::ChevronRight, palette.text_secondary, 17.0);
                    },
                );
            }

            if ext.name_color.is_some() || ext.profile_color.is_some() || ext.emoji_status.is_some()
            {
                let name_label = ext.name_color.as_ref().map(|c| {
                    if let Some(rgb) = c.collectible_accent_rgb {
                        format!("Accent #{rgb:06X}")
                    } else if let Some(id) = c.color_id {
                        format!("Accent palette #{id}")
                    } else {
                        "Custom accent".to_owned()
                    }
                });
                let profile_label = ext.profile_color.as_ref().map(|c| {
                    if let Some(rgb) = c.collectible_accent_rgb {
                        format!("Profile #{rgb:06X}")
                    } else if let Some(id) = c.color_id {
                        format!("Profile palette #{id}")
                    } else {
                        "Custom profile color".to_owned()
                    }
                });
                let status = ext.emoji_status.clone();
                FlowRow(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("info-appearance-badges"),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        if let Some(status) = &status {
                            ProfileStatus(chat, status, services, palette);
                        }
                        for badge in [&name_label, &profile_label].into_iter().flatten() {
                            Text(
                                badge.clone(),
                                Modifier::empty()
                                    .background(palette.surface_elevated)
                                    .rounded_corners(10.0)
                                    .padding_symmetric(8.0, 4.0),
                                text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                            );
                        }
                    },
                );
            }

            if ext.pinned_music.is_some() || !ext.saved_music.is_empty() {
                MusicSection(
                    chat,
                    is_self,
                    ext.pinned_music.clone(),
                    ext.saved_music.clone(),
                    ext.saved_music_loading,
                    services,
                    palette,
                );
            }
        },
    );
}

#[composable]
fn MusicSection(
    chat: ChatId,
    is_self: bool,
    pinned: Option<ProfileMusicTrack>,
    saved: Vec<ProfileMusicTrack>,
    loading: bool,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("info-music-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let show_playlist_btn = saved.is_empty();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Profile music",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                    if show_playlist_btn {
                        PillButtonEnabled(
                            if loading {
                                "Loading…"
                            } else {
                                "Show playlist"
                            }
                            .to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            !loading,
                            Modifier::empty().test_tag("info-load-music"),
                            move || {
                                services
                                    .get()
                                    .telegram
                                    .dispatch(ClientCommand::LoadSavedMusic { chat });
                            },
                        );
                    }
                },
            );
            let tracks: Vec<ProfileMusicTrack> = if !saved.is_empty() {
                saved.clone()
            } else {
                pinned.clone().into_iter().collect()
            };
            for track in tracks {
                let doc_id = track.doc_id;
                let access_hash = track.access_hash;
                let file_ref = track.file_reference.clone();
                let action = if is_self {
                    ProfileMusicAction::Unsave
                } else {
                    ProfileMusicAction::Save
                };
                let subtitle = match &track.performer {
                    Some(artist) => format!(
                        "{artist} · {}:{:02}",
                        track.duration_secs / 60,
                        track.duration_secs % 60
                    ),
                    None => format!(
                        "{}:{:02}",
                        track.duration_secs / 60,
                        track.duration_secs % 60
                    ),
                };
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface)
                        .rounded_corners(10.0)
                        .padding_symmetric(10.0, 6.0)
                        .test_tag(format!("info-music-track-{doc_id}")),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let title = track.title.clone();
                        let sub = subtitle.clone();
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                            move || {
                                TextWithOptions(
                                    title.clone(),
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                    single_line_options(),
                                );
                                Text(
                                    sub.clone(),
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                                );
                            },
                        );
                        let fref = file_ref.clone();
                        PillButton(
                            if is_self { "Remove" } else { "Save" }.to_owned(),
                            palette.surface_elevated,
                            if is_self {
                                palette.danger_red
                            } else {
                                palette.accent_text
                            },
                            Modifier::empty().test_tag(format!("info-music-action-{doc_id}")),
                            move || {
                                services
                                    .get()
                                    .telegram
                                    .dispatch(ClientCommand::UpdateSavedMusic {
                                        doc_id,
                                        access_hash,
                                        file_reference: fref.clone(),
                                        action,
                                    });
                            },
                        );
                    },
                );
            }
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
struct ContactPhotoProps {
    user_id: i64,
    has_personal_photo: bool,
    has_fallback_photo: bool,
    busy: bool,
    status: Option<String>,
}

#[composable]
fn ContactPhotoCard(
    props: ContactPhotoProps,
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let ContactPhotoProps {
        user_id,
        has_personal_photo,
        has_fallback_photo,
        busy,
        status,
    } = props;
    let confirm_reset = rememberMutableStateOf(|| false);
    let confirm_suggest = rememberMutableStateOf(|| false);
    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 20.0, palette)
            .padding_symmetric(14.0, 10.0)
            .test_tag("info-contact-photo-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Contact Photo",
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            if has_personal_photo {
                Text(
                    "Personal photo set (visible only to you).",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            } else if has_fallback_photo {
                Text(
                    "Contact also provides a public fallback photo.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            if let Some(msg) = &status {
                Text(
                    msg.clone(),
                    Modifier::empty().test_tag("info-contact-photo-status"),
                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButtonEnabled(
                        "Set Personal Photo".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag("info-contact-photo-save"),
                        move || {
                            messages.get().pick(
                                AttachmentTarget::ContactPhoto {
                                    user_id,
                                    action: ContactPhotoAction::SavePersonal,
                                },
                                Default::default(),
                            );
                        },
                    );
                    PillButtonEnabled(
                        "Suggest Photo".to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        !busy,
                        Modifier::empty().test_tag("info-contact-photo-suggest"),
                        move || {
                            confirm_suggest.set(true);
                        },
                    );
                },
            );
            if confirm_suggest.get() {
                ConfirmActionRow(
                    "Suggest a profile photo to this contact? They can preview and choose whether to apply it.",
                    "Confirm Suggest",
                    palette,
                    move || {
                        confirm_suggest.set(false);
                        messages.get().pick(
                            AttachmentTarget::ContactPhoto {
                                user_id,
                                action: ContactPhotoAction::Suggest,
                            },
                            Default::default(),
                        );
                    },
                    move || confirm_suggest.set(false),
                );
            }
            if has_personal_photo {
                if confirm_reset.get() {
                    ConfirmActionRow(
                        "Reset to their default photo?",
                        "Confirm Reset",
                        palette,
                        move || {
                            services.get().telegram.dispatch(
                                ClientCommand::SetContactProfilePhoto {
                                    user_id,
                                    action: ContactPhotoAction::ResetPersonal,
                                    file_name: None,
                                    bytes: None,
                                },
                            );
                            confirm_reset.set(false);
                        },
                        move || confirm_reset.set(false),
                    );
                } else {
                    PillButtonEnabled(
                        "Reset Personal Photo".to_owned(),
                        palette.surface_elevated,
                        palette.danger_red,
                        !busy,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("info-contact-photo-reset"),
                        move || confirm_reset.set(true),
                    );
                }
            }
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
struct CommonChatsProps {
    chat: ChatId,
    count: Option<i32>,
    items: Vec<CommonChatSummary>,
    loaded: bool,
    loading: bool,
    has_more: bool,
}

#[composable]
fn CommonChatsCard(
    props: CommonChatsProps,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let CommonChatsProps {
        chat,
        count,
        items,
        loaded,
        loading,
        has_more,
    } = props;
    let header_label = count.map_or_else(
        || "Groups in common".to_owned(),
        |n| format!("Groups in common ({n})"),
    );
    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 20.0, palette)
            .padding_symmetric(14.0, 10.0)
            .test_tag("info-common-chats-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let hdr = header_label.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        hdr.clone(),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                    if !loaded {
                        PillButtonEnabled(
                            if loading { "Loading…" } else { "Show" }.to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            !loading,
                            Modifier::empty().test_tag("info-common-chats-load"),
                            move || {
                                services
                                    .get()
                                    .telegram
                                    .dispatch(ClientCommand::LoadCommonChats {
                                        chat,
                                        page: CommonChatsPage::First,
                                    });
                            },
                        );
                    }
                },
            );
            if loading {
                CircularProgressIndicator(
                    Modifier::empty().size_points(16.0, 16.0),
                    palette.accent,
                    2.0,
                );
            }
            for entry in items.iter().cloned() {
                let target = entry.chat;
                let tag = format!("info-common-chat-{}", target.stable_key());
                let detail = entry
                    .username
                    .as_deref()
                    .map(|u| format!("@{u}"))
                    .or_else(|| entry.member_count.map(|m| format!("{m} members")));
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface)
                        .rounded_corners(10.0)
                        .clickable(move |_: Point| {
                            services
                                .get()
                                .telegram
                                .dispatch(ClientCommand::CloseChatInfo);
                            services
                                .get()
                                .telegram
                                .dispatch(ClientCommand::OpenChat(Some(target)));
                        })
                        .padding_symmetric(10.0, 8.0)
                        .test_tag(tag),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let title = entry.title.clone();
                        let det = detail.clone();
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                            move || {
                                TextWithOptions(
                                    title.clone(),
                                    Modifier::empty(),
                                    text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                                    TextOptions {
                                        overflow: TextOverflow::Ellipsis,
                                        soft_wrap: false,
                                        max_lines: Some(1),
                                        min_lines: 1,
                                    },
                                );
                                if let Some(d) = &det {
                                    Text(
                                        d.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            11.5,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                }
                            },
                        );
                        VectorIcon(IconKind::ChevronRight, palette.text_secondary, 16.0);
                    },
                );
            }
            if loaded && has_more {
                PillButtonEnabled(
                    "Load more groups".to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    !loading,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("info-common-chats-more"),
                    move || {
                        services
                            .get()
                            .telegram
                            .dispatch(ClientCommand::LoadCommonChats {
                                chat,
                                page: CommonChatsPage::More,
                            });
                    },
                );
            }
        },
    );
}

#[composable]
fn ProfileStatus(
    chat: ChatId,
    status: &crangram_client::EmojiStatusSummary,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    use cranpose::prelude::{Box, BoxSpec, LaunchedEffect};
    if status.until.is_some()
        && !crate::deadline::rememberBeforeDeadline(status.until.map(i64::from))
    {
        return;
    }
    let vm = viewModel((), move |scope| {
        ExtendedProfileViewModel::new(scope, services.get().as_ref())
    });
    let id = status.document_id;
    let title = status.collectible_title.clone();
    LaunchedEffect((chat, id), move |_| async move {
        vm.get().on_status_visible(chat, id);
    });
    let raw = vm
        .get()
        .emoji_assets()
        .collectAsStateWithLifecycle()
        .get()
        .inline_thumbnails
        .get(&id)
        .cloned();
    if let Some(bytes) = raw {
        Box(
            Modifier::empty()
                .size_points(32.0, 32.0)
                .content_description("Emoji status".to_owned())
                .test_tag("info-status-icon"),
            BoxSpec::new(),
            move || {
                crate::message_content::CustomEmojiIcon(
                    id,
                    String::new(),
                    Some(bytes.clone()),
                    palette,
                );
            },
        );
    } else if title.is_none() {
        Text(
            "Emoji status",
            Modifier::empty().test_tag("info-status-placeholder"),
            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    if let Some(label) = title {
        Text(
            label,
            Modifier::empty().test_tag("info-status-collectible"),
            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
        );
    }
}
