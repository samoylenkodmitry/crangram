// Liquid Glass modal for composing multi-photo/video media albums (`M01`).

use crangram_client::{
    AlbumCaptionPosition, AlbumComposerItem, AlbumMediaKind, AlbumMoveDirection, AlbumSendSilence,
    AlbumSpoilerMode, ChatId, MAX_ALBUM_ITEMS, format_byte_size,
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
        AlbumComposerViewModel, AppEvent, AppMessages, EffectPickerViewModel, EffectTarget,
    },
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, glass_modal_modifier,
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

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close(),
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
                                                format!("Send Album ({count}/{MAX_ALBUM_ITEMS})"),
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
                                                move || vm.get().on_close(),
                                            );
                                        },
                                    );

                                    if let Some(reply) = &st.reply {
                                        let label = reply.quote.as_ref().map_or_else(
                                            || "Replying to a message".to_owned(),
                                            |quote| format!("Replying to “{}”", quote.text()),
                                        );
                                        Text(
                                            label,
                                            Modifier::empty().test_tag("album-reply"),
                                            text_style(
                                                13.0,
                                                FontWeight::MEDIUM,
                                                palette.accent_text,
                                            ),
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
                                                    format!(
                                                        "Uploading album ({uploaded}/{total_upload})…",
                                                    ),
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
                                            "Add up to 10 photos or videos to send together as one grouped album.",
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

                                    let can_add = !st.sending && count < MAX_ALBUM_ITEMS;
                                    PillButtonEnabled(
                                        "+ Add Photo / Video".into(),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        can_add,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("album-composer-add"),
                                        move || messages.get().send(AppEvent::PickAlbumMedia(chat)),
                                    );

                                    let cap_pos = st.caption_position;
                                    let silence = st.silence;
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::new().horizontal_arrangement(
                                            LinearArrangement::SpacedBy(8.0),
                                        ),
                                        move || {
                                            PillButton(
                                                match cap_pos {
                                                    AlbumCaptionPosition::Below => "Caption: Below",
                                                    AlbumCaptionPosition::Above => "Caption: Above",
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
                    let count = st.items.len();
                    let sending = st.sending;
                    let selected = st.effect_id;
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .padding_symmetric(18.0, 10.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            key(chat, || {
                                AlbumSendControls(
                                    chat, count, sending, selected, services, vm, palette,
                                );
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
                    PillButtonEnabled(
                        match spoiler {
                            AlbumSpoilerMode::Visible => "Spoiler: Off",
                            AlbumSpoilerMode::Spoiler => "Spoiler: On",
                        }
                        .into(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !props.sending,
                        Modifier::empty().test_tag(format!("album-item-spoiler-{item_id}")),
                        move || {
                            let next = match spoiler {
                                AlbumSpoilerMode::Visible => AlbumSpoilerMode::Spoiler,
                                AlbumSpoilerMode::Spoiler => AlbumSpoilerMode::Visible,
                            };
                            vm.get().on_set_spoiler(item_id, next);
                        },
                    );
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
fn AlbumSendControls(
    chat: ChatId,
    count: usize,
    sending: bool,
    selected: Option<i64>,
    services: Handle<AppServices>,
    vm: Handle<AlbumComposerViewModel>,
    palette: CrangramPalette,
) {
    let can_send = !sending && count > 0;
    let mut button = Modifier::empty()
        .fill_max_width()
        .test_tag("album-composer-send");
    if matches!(chat, ChatId::User(_)) && can_send {
        let picker = viewModel(EffectTarget::Album(chat), move |scope| {
            EffectPickerViewModel::new(
                scope,
                services.get().telegram.clone(),
                EffectTarget::Album(chat),
            )
        });
        let open = rememberMutableStateOf(|| false);
        if open.get() {
            crate::effects_dice_emoji_ui::MediaEffectPicker(
                chat,
                selected,
                palette,
                picker,
                Callback::new(move || open.set(false)),
            );
        }
        let label = if let Some(id) = selected {
            let catalog = picker.get().state().collectAsStateWithLifecycle().get();
            catalog
                .available_effects
                .iter()
                .find(|item| item.id == id)
                .map_or_else(
                    || "Change or remove effect".to_owned(),
                    |item| format!("{} Message effect", item.emoticon),
                )
        } else {
            "Add message effect".to_owned()
        };
        PillButton(
            label,
            palette.surface,
            palette.accent_text,
            Modifier::empty().fill_max_width().test_tag("album-effect"),
            move || open.set(true),
        );
        button = button.on_long_press("Choose a message effect", move || open.set(true));
    }
    PillButtonEnabled(
        if sending {
            "Sending Album…".into()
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
