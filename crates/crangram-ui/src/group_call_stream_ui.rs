//! Live stream comment overlay (`L884`) and external RTMP broadcaster controls (`L885`).

mod moderation;
use crangram_client::{
    ActiveGroupCall, GroupCallCommentItem, GroupCallSettingsAction, LiveCommentPolicy,
    RoomMessagesPolicy, RtmpField, RtmpKeyVisibility, RtmpUrlAction,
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
pub(crate) use moderation::{Access, Panel};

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
                    let access = if item.is_by(viewer) {
                        Access::Own
                    } else if can_manage {
                        Access::Moderate
                    } else {
                        Access::Read
                    };
                    LiveCommentRow(item, Panel::Room(vm, call), access, busy, palette);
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

#[derive(Clone, Copy, PartialEq)]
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
pub(crate) fn LiveCommentRow(
    item: GroupCallCommentItem,
    panel: Panel,
    access: Access,
    busy: bool,
    palette: CrangramPalette,
) {
    let id = item.id;
    let author = item.sender_peer;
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

    key((panel.source(), id, author, access), move || {
        let header = header.clone();
        let text = text.clone();
        Row(
            Modifier::empty()
                .fill_max_width()
                .background(row_bg)
                .rounded_corners(10.0)
                .padding(8.0)
                .test_tag(format!("{}-{id}", panel.tag())),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                let name = header.clone();
                let header = header.clone();
                let text = text.clone();
                Column(
                    Modifier::empty().weight(1.0),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                    move || {
                        TextWithOptions(
                            header.clone(),
                            Modifier::empty().test_tag(format!("{}-meta-{id}", panel.tag())),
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
                moderation::CommentActions(panel, access, id, author, name, busy, palette);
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
    let Some(target) = room.rtmp_target() else {
        return;
    };
    key(target, move || {
        BroadcastControls(target, room.rtmp.clone(), busy, vm, palette)
    });
}

#[composable]
fn BroadcastControls(
    target: crangram_client::RtmpTarget,
    rtmp: Option<crangram_client::GroupCallRtmpConfig>,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let confirming = rememberMutableStateOf(|| false);
    crate::widgets::ConfirmActionDialog(
        confirming,
        "group-call-rtmp-revoke",
        "Replace this stream key? Encoders that use the old key will need the new key to broadcast.",
        "Replace stream key",
        palette,
        move || vm.get().on_load_rtmp_url(target, RtmpUrlAction::Revoke),
    );
    let copied_url = rememberMutableStateOf(|| false);
    let copied_key = rememberMutableStateOf(|| false);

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
                        move || vm.get().on_load_rtmp_url(target, RtmpUrlAction::Fetch),
                    );
                },
            );
            if let Some(cfg) = rtmp {
                let url_display = if cfg.url.is_empty() {
                    "Pending server URL…".to_owned()
                } else {
                    cfg.url.clone()
                };
                let ready = cfg.key_ready && !cfg.loading;
                let is_revealed = cfg.visibility == RtmpKeyVisibility::Revealed;
                let key_display = if !ready {
                    "Not loaded".to_owned()
                } else {
                    vm.get()
                        .rtmp_value(target, RtmpField::VisibleKey)
                        .unwrap_or_else(|| "••••••••••••".to_owned())
                };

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
                        PillButtonEnabled(
                            if copied_url.get() {
                                "URL Copied"
                            } else {
                                "Copy URL"
                            }
                            .to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            ready,
                            Modifier::empty().test_tag("group-call-rtmp-copy-url"),
                            move || {
                                if let Some(value) = vm.get().rtmp_value(target, RtmpField::Server)
                                {
                                    cranpose::clipboard_session::clipboard_write_text(&value);
                                    copied_url.set(true);
                                }
                            },
                        );
                        PillButtonEnabled(
                            if copied_key.get() {
                                "Key Copied"
                            } else {
                                "Copy Key"
                            }
                            .to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            ready,
                            Modifier::empty().test_tag("group-call-rtmp-copy-key"),
                            move || {
                                if let Some(value) = vm.get().rtmp_value(target, RtmpField::CopyKey)
                                {
                                    cranpose::clipboard_session::clipboard_write_text(&value);
                                    copied_key.set(true);
                                }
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
                            ready,
                            Modifier::empty().test_tag("group-call-rtmp-reveal"),
                            move || {
                                vm.get().on_set_rtmp_key_visibility(
                                    target,
                                    if is_revealed {
                                        RtmpKeyVisibility::Masked
                                    } else {
                                        RtmpKeyVisibility::Revealed
                                    },
                                );
                            },
                        );
                        PillButtonEnabled(
                            "Revoke Key".to_owned(),
                            palette.surface_elevated,
                            palette.danger_red,
                            ready && !busy,
                            Modifier::empty().test_tag("group-call-rtmp-revoke"),
                            move || confirming.set(true),
                        );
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
