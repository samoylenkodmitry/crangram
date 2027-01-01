// Liquid Glass modal for composing multi-photo/video media albums (`M01`).

use crangram_client::{
    AlbumCaptionPosition, AlbumComposerItem, AlbumMediaKind, AlbumMoveDirection, AlbumSendSilence,
    AlbumSpoilerMode, ChatId, MAX_ALBUM_ITEMS, ScheduleDate, format_byte_size,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextFieldState, VerticalAlignment, composable, key, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{
        AlbumComposerViewModel, AppMessages, AttachmentTarget, EffectPickerViewModel, EffectTarget,
    },
    switch_row::{InlineSwitch, SwitchLabel},
    theme::{CrangramPalette, text_style},
    widgets::{
        CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn AlbumComposerSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let vm = viewModel((), move |scope| {
        AlbumComposerViewModel::new(scope, services.get().as_ref())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let Some(chat) = state.chat else {
        return;
    };
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    if let Some(review) = &state.payment
        && let Some(total) = review.amount()
    {
        let id = review.id;
        let count = review.count;
        let item = if count == 1 { "item" } else { "items" };
        let names = state
            .items
            .iter()
            .map(|media| media.file_name.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        crate::paid_text::PaidDeliveryReview(
            review.recipient.clone(),
            total,
            format!("{count} {item} at {} each\n{names}", review.quote.amount()),
            state.schedule,
            palette,
            crate::widgets::Callback::new(move || vm.get().on_cancel_payment(id)),
            crate::widgets::Callback::new(move || vm.get().on_confirm_payment(id)),
        );
        return;
    }

    let paused = state.paused && !state.sending;
    let dismiss = move || vm.get().on_dismiss(paused);
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss(),
        move || {
            let st = std::sync::Arc::clone(&state);
            Column(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("album-composer-dialog")
                        .width_in(300.0, 480.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                ColumnSpec::new(),
                move || {
                    let content = std::sync::Arc::clone(&st);
                    Box(
                        Modifier::empty().weight(1.0).fill_max_width(),
                        BoxSpec::new(),
                        move || {
                            let st_col = std::sync::Arc::clone(&content);
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding(18.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                                move || {
                                    let st = std::sync::Arc::clone(&st_col);
                                    let count = st.items.len();
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            Text(
                                                if paused {
                                                    format!("Paused album ({count})")
                                                } else {
                                                    format!(
                                                        "Send Album ({count}/{MAX_ALBUM_ITEMS})"
                                                    )
                                                },
                                                Modifier::empty().test_tag("album-composer-title"),
                                                text_style(
                                                    17.0,
                                                    FontWeight::BOLD,
                                                    palette.text_primary,
                                                ),
                                            );
                                            VectorIconButton(
                                                IconKind::Close,
                                                IconButtonSpec::round(
                                                    palette.surface,
                                                    palette.text_secondary,
                                                    34.0,
                                                ),
                                                dismiss,
                                            );
                                        },
                                    );

                                    if let Some(reply) = &st.reply {
                                        let selected = reply.clone();
                                        crate::widgets::MediaReplyBanner(
                                            reply,
                                            "album-reply",
                                            !st.sending,
                                            palette,
                                            crate::widgets::Callback::new(move || {
                                                vm.get().on_clear_reply(chat, selected.clone());
                                            }),
                                        );
                                    }
                                    if let Some(err) = &st.error {
                                        Text(
                                            err.clone(),
                                            Modifier::empty().test_tag("album-composer-error"),
                                            text_style(
                                                12.5,
                                                FontWeight::MEDIUM,
                                                palette.danger_red,
                                            ),
                                        );
                                    }
                                    if paused {
                                        FlowRow(
                                            Modifier::empty().fill_max_width(),
                                            FlowSpec::new()
                                                .main_axis_spacing(6.0)
                                                .cross_axis_spacing(6.0),
                                            move || {
                                                PillButton(
                                                    "Keep for later".into(),
                                                    palette.surface,
                                                    palette.accent_text,
                                                    Modifier::empty().test_tag("album-keep"),
                                                    dismiss,
                                                );
                                                PillButton(
                                                    "Discard".into(),
                                                    palette.surface,
                                                    palette.danger_red,
                                                    Modifier::empty().test_tag("album-discard"),
                                                    move || vm.get().on_dismiss(false),
                                                );
                                            },
                                        );
                                    }
                                    if let Some(msg) = &st.status_message {
                                        Text(
                                            msg.clone(),
                                            Modifier::empty().test_tag("album-composer-status"),
                                            text_style(
                                                12.5,
                                                FontWeight::MEDIUM,
                                                palette.accent_text,
                                            ),
                                        );
                                    }

                                    if st.sending {
                                        let uploaded = st.uploaded_count;
                                        let total_upload = st.total_count;
                                        let quoted =
                                            st.reply.as_ref().and_then(|r| r.quote()).is_some();
                                        Row(
                                            Modifier::empty().fill_max_width(),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(8.0),
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                CircularProgressIndicator(
                                                    Modifier::empty().size_points(18.0, 18.0),
                                                    palette.accent,
                                                    2.0,
                                                );
                                                Text(
                                                    if uploaded < total_upload {
                                                        format!(
                                                            "Uploading album ({uploaded}/{total_upload})…"
                                                        )
                                                    } else if quoted {
                                                        "Checking quote and sending album…".into()
                                                    } else {
                                                        "Sending album…".into()
                                                    },
                                                    Modifier::empty()
                                                        .test_tag("album-composer-progress"),
                                                    text_style(
                                                        12.5,
                                                        FontWeight::MEDIUM,
                                                        palette.text_secondary,
                                                    ),
                                                );
                                            },
                                        );
                                    }

                                    if st.items.is_empty() {
                                        Text(
                                            "Group photos and videos together or send original files together.",
                                            Modifier::empty().test_tag("album-composer-empty"),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_muted,
                                            ),
                                        );
                                    } else {
                                        let total = st.items.len();
                                        let sending = st.sending;
                                        for (idx, item) in st.items.iter().enumerate() {
                                            let item_owned = item.clone();
                                            key(item_owned.id, || {
                                                AlbumItemCard(
                                                    AlbumItemCardProps {
                                                        index: idx,
                                                        total,
                                                        sending,
                                                        item: item_owned.clone(),
                                                    },
                                                    palette,
                                                    vm,
                                                );
                                            });
                                        }
                                    }

                                    let documents = st
                                        .items
                                        .first()
                                        .is_some_and(|item| item.kind == AlbumMediaKind::Document);
                                    let can_add = !st.sending && count < MAX_ALBUM_ITEMS;
                                    if !documents {
                                        PillButtonEnabled(
                                            "+ Add Photo / Video".into(),
                                            palette.surface_elevated,
                                            palette.accent_text,
                                            can_add,
                                            Modifier::empty()
                                                .fill_max_width()
                                                .test_tag("album-composer-add"),
                                            move || {
                                                messages.get().pick(
                                                    AttachmentTarget::Album(chat),
                                                    Default::default(),
                                                );
                                            },
                                        );
                                    }
                                    if documents || st.items.is_empty() {
                                        PillButtonEnabled(
                                            "+ Add Original File".into(),
                                            palette.surface_elevated,
                                            palette.accent_text,
                                            can_add,
                                            Modifier::empty()
                                                .fill_max_width()
                                                .test_tag("album-add-file"),
                                            move || {
                                                messages.get().pick(
                                                    AttachmentTarget::Album(chat),
                                                    crangram_client::AttachmentOptions {
                                                        kind: crangram_client::AttachmentKind::File,
                                                        ..Default::default()
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    let cap_pos = st.caption_position;
                                    let silence = st.silence;
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::new().horizontal_arrangement(
                                            LinearArrangement::SpacedBy(8.0),
                                        ),
                                        move || {
                                            if !documents {
                                                PillButton(
                                                    match cap_pos {
                                                        AlbumCaptionPosition::Below => {
                                                            "Caption: Below"
                                                        }
                                                        AlbumCaptionPosition::Above => {
                                                            "Caption: Above"
                                                        }
                                                    }
                                                    .into(),
                                                    palette.surface,
                                                    palette.accent_text,
                                                    Modifier::empty()
                                                        .weight(1.0)
                                                        .test_tag("album-caption-position"),
                                                    move || {
                                                        let next = match cap_pos {
                                                            AlbumCaptionPosition::Below => {
                                                                AlbumCaptionPosition::Above
                                                            }
                                                            AlbumCaptionPosition::Above => {
                                                                AlbumCaptionPosition::Below
                                                            }
                                                        };
                                                        vm.get().on_set_caption_position(next);
                                                    },
                                                );
                                            }
                                            PillButton(
                                                match silence {
                                                    AlbumSendSilence::Normal => "Notify: Normal",
                                                    AlbumSendSilence::Silent => "Notify: Silent",
                                                }
                                                .into(),
                                                palette.surface,
                                                palette.accent_text,
                                                Modifier::empty()
                                                    .weight(1.0)
                                                    .test_tag("album-silence-toggle"),
                                                move || {
                                                    let next = match silence {
                                                        AlbumSendSilence::Normal => {
                                                            AlbumSendSilence::Silent
                                                        }
                                                        AlbumSendSilence::Silent => {
                                                            AlbumSendSilence::Normal
                                                        }
                                                    };
                                                    vm.get().on_set_silence(next);
                                                },
                                            );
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
                    let actions = AlbumActions {
                        count: st.items.len(),
                        schedule: st.schedule,
                        sending: st.sending,
                        effect: st.effect_id,
                    };

                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .padding_symmetric(18.0, 10.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            key(chat, || {
                                AlbumSendControls(chat, actions, services, vm, palette);
                            });
                        },
                    );
                },
            );
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
struct AlbumItemCardProps {
    index: usize,
    total: usize,
    sending: bool,
    item: AlbumComposerItem,
}

#[composable]
fn AlbumItemCard(
    props: AlbumItemCardProps,
    palette: CrangramPalette,
    vm: Handle<AlbumComposerViewModel>,
) {
    let initial_cap = props.item.caption.clone();
    let caption_field = remember(move || TextFieldState::new(initial_cap)).with(|s| *s);
    let item_id = props.item.id;
    let kind_label = match props.item.kind {
        AlbumMediaKind::Photo => "Photo",
        AlbumMediaKind::Video => "Video",
        AlbumMediaKind::Document => "Original file",
    };
    let size_label = format_byte_size(props.item.size_bytes as u64);
    let title = format!(
        "#{} · {} · {} ({})",
        props.index + 1,
        kind_label,
        props.item.file_name,
        size_label
    );
    let can_up = !props.sending && props.index > 0;
    let can_down = !props.sending && props.index + 1 < props.total;
    let spoiler = props.item.spoiler;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("album-item-{item_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                title.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButtonEnabled(
                        "Up".into(),
                        palette.surface_elevated,
                        palette.accent_text,
                        can_up,
                        Modifier::empty().test_tag(format!("album-item-up-{item_id}")),
                        move || vm.get().on_move_item(item_id, AlbumMoveDirection::Up),
                    );
                    PillButtonEnabled(
                        "Down".into(),
                        palette.surface_elevated,
                        palette.accent_text,
                        can_down,
                        Modifier::empty().test_tag(format!("album-item-down-{item_id}")),
                        move || vm.get().on_move_item(item_id, AlbumMoveDirection::Down),
                    );
                    if props.item.kind != AlbumMediaKind::Document {
                        InlineSwitch(
                            SwitchLabel::new("Spoiler", format!("album-item-spoiler-{item_id}"))
                                .enabled(!props.sending),
                            spoiler == AlbumSpoilerMode::Spoiler,
                            palette.text_primary,
                            move |is_on| {
                                let next = if is_on {
                                    AlbumSpoilerMode::Spoiler
                                } else {
                                    AlbumSpoilerMode::Visible
                                };
                                vm.get().on_set_spoiler(item_id, next);
                            },
                        );
                    }
                    PillButtonEnabled(
                        "Remove".into(),
                        palette.danger_soft,
                        palette.danger_red,
                        !props.sending,
                        Modifier::empty().test_tag(format!("album-item-remove-{item_id}")),
                        move || vm.get().on_remove_item(item_id),
                    );
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledTextField(
                        caption_field,
                        InputFieldSpec::single_line("Item caption (Markdown)"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("album-item-caption-{item_id}")),
                        palette,
                    );
                    PillButtonEnabled(
                        "Apply".into(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !props.sending,
                        Modifier::empty().test_tag(format!("album-item-caption-apply-{item_id}")),
                        move || {
                            vm.get().on_update_caption(item_id, caption_field.text());
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn AlbumDelivery(
    chat: ChatId,
    schedule: Option<ScheduleDate>,
    vm: Handle<AlbumComposerViewModel>,
    palette: CrangramPalette,
) {
    let open = rememberMutableStateOf(|| false);
    let online = matches!(chat, ChatId::User(_))
        && vm
            .get()
            .can_send_when_online()
            .collectAsStateWithLifecycle()
            .get();
    let initial = match schedule {
        Some(ScheduleDate::At(at)) => Some(at),
        _ => None,
    };
    if open.get() {
        crate::schedule_picker::SchedulePicker(
            initial,
            palette,
            move || open.set(false),
            move |at| {
                open.set(false);
                vm.get().on_schedule(chat, Some(ScheduleDate::At(at)));
            },
        );
    }
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let label = schedule
                .map(crate::schedule_picker::schedule_label)
                .unwrap_or_else(|| "Schedule".to_owned());
            PillButton(
                label,
                palette.surface,
                palette.accent_text,
                Modifier::empty().weight(1.0).test_tag("album-schedule"),
                move || open.set(true),
            );
            if schedule.is_some() {
                PillButton(
                    "Clear".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().test_tag("album-schedule-clear"),
                    move || vm.get().on_schedule(chat, None),
                );
            } else if online {
                PillButton(
                    "When online".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .weight(1.0)
                        .test_tag("album-schedule-online"),
                    move || vm.get().on_schedule(chat, Some(ScheduleDate::WhenOnline)),
                );
            }
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct AlbumActions {
    count: usize,
    schedule: Option<ScheduleDate>,
    sending: bool,
    effect: Option<i64>,
}

#[composable]
fn AlbumSendControls(
    chat: ChatId,
    actions: AlbumActions,
    services: Handle<AppServices>,
    vm: Handle<AlbumComposerViewModel>,
    palette: CrangramPalette,
) {
    let AlbumActions {
        count,
        schedule,
        sending,
        effect: selected,
    } = actions;
    let can_send = !sending && count > 0;
    let scheduled = schedule.is_some();
    let paid = services
        .get()
        .telegram
        .messages()
        .collectAsStateWithLifecycle()
        .read(|state| {
            state.source == Some(chat)
                && matches!(
                    state.active_contact_policy,
                    crangram_client::ContactPolicy::Stars(_)
                )
        });
    if can_send {
        AlbumDelivery(chat, schedule, vm, palette);
    }
    let mut button = Modifier::empty()
        .fill_max_width()
        .test_tag("album-composer-send");
    let owner = services
        .get()
        .telegram
        .profile()
        .collectAsStateWithLifecycle()
        .read(|profile| profile.as_ref().map(|me| me.user_id));
    if chat.is_other_user(owner) && can_send {
        let picker = viewModel(("album-effects", chat), move |scope| {
            EffectPickerViewModel::new(
                scope,
                services.get().telegram.clone(),
                EffectTarget::Album(chat),
            )
        });
        let open = rememberMutableStateOf(|| false);
        crate::effects_dice_emoji_ui::MediaEffectAction(
            chat,
            selected,
            picker,
            open,
            crate::effects_dice_emoji_ui::MediaEffectPlacement::Album,
            palette,
        );
        button = button.on_long_press("Choose a message effect", move || open.set(true));
    }
    PillButtonEnabled(
        if sending {
            "Sending Album…".into()
        } else if paid {
            format!("Review cost ({count})")
        } else if scheduled {
            format!("Schedule Album ({count})")
        } else {
            format!("Send Album ({count})")
        },
        palette.accent,
        palette.text_on_accent,
        can_send,
        button,
        move || vm.get().on_send(),
    );
}
