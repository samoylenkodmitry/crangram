// Liquid Glass modal for group welcome messages, temporary ephemeral group posts,
// and interactive ephemeral buttons (`G12`).

use std::{rc::Rc, sync::Arc};

use crangram_client::{
    ChatId, EphemeralButton, EphemeralButtonAction, EphemeralMessageRole, EphemeralPostDraft,
    EphemeralPostItem,
};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextFieldState, VerticalAlignment, composable, local_uri_handler,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::GroupEphemeralViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        ConfirmActionRow, CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn GroupEphemeralSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        GroupEphemeralViewModel::new(scope, services.get().as_ref())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let Some(chat) = state.open_chat else {
        return;
    };
    let text_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let btn_label_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let btn_target_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let draft_role = rememberMutableStateOf(|| EphemeralMessageRole::WelcomeTemplate);
    let editing_id = rememberMutableStateOf(|| None::<i32>);
    let confirm_clear_all = rememberMutableStateOf(|| false);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close(),
        move || {
            let st = Arc::clone(&state);
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("group-ephemeral-dialog")
                        .width_in(300.0, 500.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st_col = Arc::clone(&st);
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let st = Arc::clone(&st_col);
                            let heading = format!("Welcome & Ephemeral · {}", st.open_chat_title);
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        heading.clone(),
                                        Modifier::empty().weight(1.0),
                                        text_style(16.5, FontWeight::BOLD, palette.text_primary),
                                    );
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || vm.get().on_close(),
                                    );
                                },
                            );

                            if let Some(err) = &st.error {
                                Text(
                                    err.clone(),
                                    Modifier::empty().test_tag("group-ephemeral-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = &st.status_message {
                                Text(
                                    msg.clone(),
                                    Modifier::empty().test_tag("group-ephemeral-status"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }
                            if let Some(fb) = &st.callback_feedback
                                && let Some(msg) = &fb.message
                            {
                                Text(
                                    format!("Button response: {msg}"),
                                    Modifier::empty().test_tag("group-ephemeral-callback-msg"),
                                    text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                                );
                            }

                            let can_clear_welcome =
                                st.can_manage_welcome && !st.welcome_messages.is_empty();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Group Welcome Messages",
                                        Modifier::empty(),
                                        text_style(
                                            13.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_primary,
                                        ),
                                    );
                                    if can_clear_welcome {
                                        PillButton(
                                            "Clear All".into(),
                                            palette.danger_soft,
                                            palette.danger_red,
                                            Modifier::empty()
                                                .test_tag("group-welcome-clear-all-btn"),
                                            move || confirm_clear_all.set(true),
                                        );
                                    }
                                },
                            );
                            if confirm_clear_all.get() {
                                ConfirmActionRow(
                                    "Delete all group welcome messages?",
                                    "Confirm Clear All",
                                    palette,
                                    move || {
                                        confirm_clear_all.set(false);
                                        vm.get().on_delete_all_welcome(chat);
                                    },
                                    move || confirm_clear_all.set(false),
                                );
                            }
                            if st.loading_welcome {
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(18.0, 18.0),
                                            palette.accent,
                                            2.0,
                                        );
                                        Text(
                                            "Loading welcome messages…",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                            } else if st.welcome_messages.is_empty() {
                                Text(
                                    "No group welcome messages configured.",
                                    Modifier::empty().test_tag("group-welcome-empty"),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                                );
                            } else {
                                for item in &st.welcome_messages {
                                    EphemeralPostCard(
                                        EphemeralCardProps {
                                            chat,
                                            item: item.clone(),
                                            can_manage: st.can_manage_welcome,
                                            callback_busy: st.callback_in_flight == Some(item.id),
                                        },
                                        editing_id,
                                        draft_role,
                                        palette,
                                        vm,
                                    );
                                }
                            }

                            Text(
                                "Temporary Group Posts",
                                Modifier::empty(),
                                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                            if st.temporary_posts.is_empty() {
                                Text(
                                    "No active temporary ephemeral posts in this group.",
                                    Modifier::empty().test_tag("group-temporary-empty"),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                                );
                            } else {
                                for item in &st.temporary_posts {
                                    EphemeralPostCard(
                                        EphemeralCardProps {
                                            chat,
                                            item: item.clone(),
                                            can_manage: st.can_manage_welcome || item.outgoing,
                                            callback_busy: st.callback_in_flight == Some(item.id),
                                        },
                                        editing_id,
                                        draft_role,
                                        palette,
                                        vm,
                                    );
                                }
                            }

                            Text(
                                if editing_id.get().is_some() {
                                    "Edit Message"
                                } else {
                                    "Compose Welcome / Temporary Post"
                                },
                                Modifier::empty(),
                                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                            let role = draft_role.get();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    PillButton(
                                        "Welcome Template".into(),
                                        if role == EphemeralMessageRole::WelcomeTemplate {
                                            palette.accent
                                        } else {
                                            palette.surface
                                        },
                                        if role == EphemeralMessageRole::WelcomeTemplate {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_secondary
                                        },
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("group-ephemeral-role-welcome"),
                                        move || {
                                            draft_role.set(EphemeralMessageRole::WelcomeTemplate);
                                        },
                                    );
                                    PillButton(
                                        "Temporary Post".into(),
                                        if role == EphemeralMessageRole::TemporaryPost {
                                            palette.accent
                                        } else {
                                            palette.surface
                                        },
                                        if role == EphemeralMessageRole::TemporaryPost {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_secondary
                                        },
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("group-ephemeral-role-temp"),
                                        move || {
                                            draft_role.set(EphemeralMessageRole::TemporaryPost);
                                        },
                                    );
                                },
                            );
                            StyledTextField(
                                text_field,
                                InputFieldSpec::single_line("Message text (Markdown)"),
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("group-ephemeral-text"),
                                palette,
                            );
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    StyledTextField(
                                        btn_label_field,
                                        InputFieldSpec::single_line("Optional button label"),
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("group-ephemeral-btn-label"),
                                        palette,
                                    );
                                    StyledTextField(
                                        btn_target_field,
                                        InputFieldSpec::single_line("https://… or callback"),
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("group-ephemeral-btn-target"),
                                        palette,
                                    );
                                },
                            );
                            let saving = st.saving;
                            PillButtonEnabled(
                                if saving {
                                    "Saving…".into()
                                } else if editing_id.get().is_some() {
                                    "Save Edit".into()
                                } else {
                                    "Publish".into()
                                },
                                palette.accent,
                                palette.text_on_accent,
                                !saving,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("group-ephemeral-submit"),
                                move || {
                                    let mut buttons = Vec::new();
                                    let bl = btn_label_field.text().trim().to_owned();
                                    let bt = btn_target_field.text().trim().to_owned();
                                    if !bl.is_empty() && !bt.is_empty() {
                                        let action = if bt.starts_with("https://")
                                            || bt.starts_with("http://")
                                            || bt.starts_with("tg://")
                                        {
                                            EphemeralButtonAction::Url(bt)
                                        } else {
                                            EphemeralButtonAction::Callback(bt.into_bytes())
                                        };
                                        buttons.push(EphemeralButton { label: bl, action });
                                    }
                                    let draft = EphemeralPostDraft {
                                        chat,
                                        role: draft_role.get(),
                                        receiver_user_id: None,
                                        text: text_field.text(),
                                        buttons,
                                    };
                                    if let Some(id) = editing_id.get() {
                                        editing_id.set(None);
                                        vm.get().on_edit_post(id, draft);
                                    } else {
                                        vm.get().on_send_post(draft);
                                    }
                                },
                            );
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

#[derive(Clone, PartialEq, Eq)]
struct EphemeralCardProps {
    chat: ChatId,
    item: EphemeralPostItem,
    can_manage: bool,
    callback_busy: bool,
}

#[composable]
fn EphemeralPostCard(
    props: EphemeralCardProps,
    editing_id: cranpose::prelude::MutableState<Option<i32>>,
    draft_role: cranpose::prelude::MutableState<EphemeralMessageRole>,
    palette: CrangramPalette,
    vm: Handle<GroupEphemeralViewModel>,
) {
    let uri = local_uri_handler().current();
    let msg_id = props.item.id;
    let role = props.item.role;
    let chat = props.chat;
    let receiver_id = props.item.receiver_id;
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("ephemeral-card-{msg_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                props.item.text.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_primary),
            );
            for (idx, btn) in props.item.buttons.iter().enumerate() {
                let action = btn.action.clone();
                let uri_btn = Rc::clone(&uri);
                PillButtonEnabled(
                    btn.label.clone(),
                    palette.surface_elevated,
                    palette.accent_text,
                    !props.callback_busy,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("ephemeral-btn-{msg_id}-{idx}")),
                    move || match &action {
                        EphemeralButtonAction::Url(u) => {
                            let _ = uri_btn.open_uri(u);
                        }
                        EphemeralButtonAction::CopyText(t) => {
                            clipboard_write_text(t);
                        }
                        EphemeralButtonAction::Callback(data) => {
                            vm.get().on_invoke_callback(chat, msg_id, data.clone());
                        }
                    },
                );
            }
            if props.can_manage {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        PillButton(
                            "Edit".into(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty().test_tag(format!("ephemeral-edit-{msg_id}")),
                            move || {
                                draft_role.set(role);
                                editing_id.set(Some(msg_id));
                            },
                        );
                        PillButton(
                            "Delete".into(),
                            palette.danger_soft,
                            palette.danger_red,
                            Modifier::empty().test_tag(format!("ephemeral-delete-{msg_id}")),
                            move || match role {
                                EphemeralMessageRole::WelcomeTemplate => {
                                    vm.get().on_delete_welcome(chat, msg_id);
                                }
                                EphemeralMessageRole::TemporaryPost => {
                                    vm.get()
                                        .on_delete_temporary(chat, msg_id, Some(receiver_id));
                                }
                            },
                        );
                    },
                );
            }
        },
    );
}
