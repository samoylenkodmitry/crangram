//! Live stream comment overlay (`L884`) and external RTMP broadcaster controls (`L885`).

use crangram_client::{
    ActiveGroupCall, GroupCallCommentItem, GroupCallCommentModeration, GroupCallKind,
    GroupCallSettingsAction, LiveCommentPolicy, RoomMessagesPolicy, RtmpKeyVisibility,
    RtmpUrlAction,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, ImeAction, LinearArrangement, Modifier, Row, RowSpec, Text,
        TextFieldState, TextWithOptions, VerticalAlignment, composable, key, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::GroupCallViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, InputFieldSpec, PillButtonEnabled, StyledTextField, single_line_options},
};

#[composable]
pub(crate) fn LiveStreamCommentsCard(
    room: ActiveGroupCall,
    receipt: Option<i64>,
    policy: LiveCommentPolicy,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let comment_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let can_manage = room.can_manage;
    let call = room.call_ref;
    let viewer = vm.get().self_user_id();
    let enabled = room.messages_enabled;
    if !enabled && !can_manage {
        return;
    }
    let comments = room.comments;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("group-call-comments-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let comments = comments.clone();
            let comment_count = comments.len();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        format!("Live Comments ({comment_count})"),
                        Modifier::empty().test_tag("group-call-comments-header"),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    if can_manage {
                        PillButtonEnabled(
                            if enabled {
                                "Disable Comments"
                            } else {
                                "Enable Comments"
                            }
                            .to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            !busy,
                            Modifier::empty().test_tag("group-call-comments-toggle"),
                            move || {
                                vm.get().on_update_settings(
                                    GroupCallSettingsAction::SetMessagesEnabled(if enabled {
                                        RoomMessagesPolicy::Disabled
                                    } else {
                                        RoomMessagesPolicy::Enabled
                                    }),
                                );
                            },
                        );
                    }
                },
            );
            if !enabled {
                Text(
                    "Live comments are off.",
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
                return;
            }
            Text(
                "Free comments only. You can view paid highlights.",
                Modifier::empty().test_tag("group-call-comments-policy"),
                text_style(11.0, FontWeight::NORMAL, palette.text_muted),
            );
            if comments.is_empty() {
                Text(
                    "No live comments yet.",
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
            } else {
                for item in comments {
                    let can_delete = can_manage || item.is_by(viewer);
                    LiveCommentRow(item, call, can_delete, busy, vm, palette);
                }
            }
            LiveCommentField(
                comment_field,
                policy,
                receipt,
                busy,
                CommentSurface::Room,
                palette,
                move |draft| vm.get().on_send_comment(call, draft),
            );
        },
    );
}

pub(crate) enum CommentSurface {
    Room,
    Story,
}

#[composable]
pub(crate) fn LiveCommentField(
    field: TextFieldState,
    policy: LiveCommentPolicy,
    receipt: Option<i64>,
    busy: bool,
    surface: CommentSurface,
    palette: CrangramPalette,
    send: impl Fn(String) + 'static,
) {
    let (hint, input_tag, button_tag) = match surface {
        CommentSurface::Room => (
            "Write a live comment…",
            "group-call-comment-input",
            "group-call-comment-send",
        ),
        CommentSurface::Story => (
            "Post live chat overlay message…",
            "live-story-comment-input",
            "live-story-comment-send",
        ),
    };
    let submitted = crate::group_call_dialog::rememberCommentSubmission(field, receipt);
    let text = field.text();
    let overflow = policy.overflow(&text);
    let ready = !busy && overflow.is_none() && !text.trim().is_empty();
    if let Some((length, limit)) = overflow {
        Text(
            format!("{length} of {limit} characters. Shorten the comment to send it."),
            Modifier::empty().test_tag("live-comment-length-warning"),
            text_style(12.0, FontWeight::NORMAL, palette.danger_red),
        );
    }
    let submit = Callback::new(move || {
        let draft = field.text();
        if busy || draft.trim().is_empty() || policy.overflow(&draft).is_some() {
            return;
        }
        submitted.call();
        send(draft);
    });
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledTextField(
                field,
                InputFieldSpec::single_line(hint)
                    .with_ime_action(ImeAction::Send)
                    .with_submit(submit.clone()),
                Modifier::empty().weight(1.0).test_tag(input_tag),
                palette,
            );
            let submit = submit.clone();
            PillButtonEnabled(
                "Send".to_owned(),
                palette.accent,
                palette.text_on_accent,
                ready,
                Modifier::empty().test_tag(button_tag),
                move || submit.call(),
            );
        },
    );
}

#[composable]
fn LiveCommentRow(
    item: GroupCallCommentItem,
    call: crangram_client::GroupCallRef,
    can_delete: bool,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let id = item.id;
    let is_paid = item.paid_stars.is_some();
    let header = match (item.from_admin, item.paid_stars) {
        (true, Some(stars)) => format!("{} · Admin · Highlight ({stars}★)", item.sender_name),
        (true, None) => format!("{} · Admin", item.sender_name),
        (false, Some(stars)) => format!("{} · Highlight ({stars}★)", item.sender_name),
        (false, None) => item.sender_name.clone(),
    };
    let text = item.text;
    let row_bg = if is_paid {
        palette.accent_soft
    } else {
        palette.surface_elevated
    };

    key(id, move || {
        let header = header.clone();
        let text = text.clone();
        Row(
            Modifier::empty()
                .fill_max_width()
                .background(row_bg)
                .rounded_corners(10.0)
                .padding(8.0)
                .test_tag(format!("group-call-comment-{id}")),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                let header = header.clone();
                let text = text.clone();
                Column(
                    Modifier::empty().weight(1.0),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                    move || {
                        TextWithOptions(
                            header.clone(),
                            Modifier::empty().test_tag(format!("group-call-comment-meta-{id}")),
                            text_style(11.0, FontWeight::SEMI_BOLD, palette.accent_text),
                            single_line_options(),
                        );
                        Text(
                            text.clone(),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::NORMAL, palette.text_primary),
                        );
                    },
                );
                if can_delete {
                    PillButtonEnabled(
                        "Delete".to_owned(),
                        palette.surface,
                        palette.danger_red,
                        !busy,
                        Modifier::empty().test_tag(format!("group-call-comment-delete-{id}")),
                        move || {
                            vm.get().on_delete_comment(
                                call,
                                id,
                                GroupCallCommentModeration::DeleteOnly,
                            );
                        },
                    );
                }
            },
        );
    });
}

#[composable]
pub(crate) fn ExternalRtmpBroadcastCard(
    room: ActiveGroupCall,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    if room.kind != GroupCallKind::LiveStream && !room.rtmp_stream && room.rtmp.is_none() {
        return;
    }
    let copied_url = rememberMutableStateOf(|| false);
    let copied_key = rememberMutableStateOf(|| false);
    let rtmp = room.rtmp;
    let can_manage = room.can_manage;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("group-call-rtmp-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let rtmp = rtmp.clone();
            let rtmp_loading = rtmp.as_ref().is_some_and(|r| r.loading);
            let rtmp_present = rtmp.is_some();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "External Broadcasting (RTMP / OBS)",
                        Modifier::empty().test_tag("group-call-rtmp-title"),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    PillButtonEnabled(
                        if rtmp_loading {
                            "Loading…"
                        } else if rtmp_present {
                            "Refresh RTMP"
                        } else {
                            "Configure RTMP"
                        }
                        .to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !rtmp_loading && !busy,
                        Modifier::empty().test_tag("group-call-rtmp-fetch"),
                        move || vm.get().on_load_rtmp_url(RtmpUrlAction::Fetch),
                    );
                },
            );
            if let Some(cfg) = rtmp {
                let url_display = if cfg.url.is_empty() {
                    "Pending server URL…".to_owned()
                } else {
                    cfg.url.clone()
                };
                let key_display = cfg.display_key().to_owned();
                let is_revealed = cfg.visibility == RtmpKeyVisibility::Revealed;
                let raw_url = cfg.url.clone();
                let raw_key = cfg.stream_key.clone();
                let loading = cfg.loading;

                TextWithOptions(
                    format!("Server URL: {url_display}"),
                    Modifier::empty().test_tag("group-call-rtmp-url"),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_primary),
                    single_line_options(),
                );
                TextWithOptions(
                    format!("Stream Key: {key_display}"),
                    Modifier::empty().test_tag("group-call-rtmp-key"),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                    single_line_options(),
                );
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        let copy_url = raw_url.clone();
                        PillButtonEnabled(
                            if copied_url.get() {
                                "URL Copied"
                            } else {
                                "Copy URL"
                            }
                            .to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            !copy_url.is_empty(),
                            Modifier::empty().test_tag("group-call-rtmp-copy-url"),
                            move || {
                                cranpose::clipboard_session::clipboard_write_text(&copy_url);
                                copied_url.set(true);
                            },
                        );
                        let copy_key = raw_key.clone();
                        PillButtonEnabled(
                            if copied_key.get() {
                                "Key Copied (Hidden)"
                            } else {
                                "Copy Key"
                            }
                            .to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            !copy_key.is_empty(),
                            Modifier::empty().test_tag("group-call-rtmp-copy-key"),
                            move || {
                                cranpose::clipboard_session::clipboard_write_text(&copy_key);
                                copied_key.set(true);
                            },
                        );
                        PillButtonEnabled(
                            if is_revealed {
                                "Hide Key"
                            } else {
                                "Reveal Key"
                            }
                            .to_owned(),
                            palette.surface_elevated,
                            palette.text_primary,
                            !raw_key.is_empty(),
                            Modifier::empty().test_tag("group-call-rtmp-reveal"),
                            move || {
                                vm.get().on_set_rtmp_key_visibility(if is_revealed {
                                    RtmpKeyVisibility::Masked
                                } else {
                                    RtmpKeyVisibility::Revealed
                                });
                            },
                        );
                        if can_manage {
                            PillButtonEnabled(
                                "Revoke Key".to_owned(),
                                palette.surface_elevated,
                                palette.danger_red,
                                !loading && !busy,
                                Modifier::empty().test_tag("group-call-rtmp-revoke"),
                                move || vm.get().on_load_rtmp_url(RtmpUrlAction::Revoke),
                            );
                        }
                    },
                );
            } else {
                Text(
                    "Stream from OBS or another RTMP app. Your stream key stays masked unless you choose to reveal it.",
                    Modifier::empty(),
                    text_style(11.0, FontWeight::NORMAL, palette.text_muted),
                );
            }
        },
    );
}
