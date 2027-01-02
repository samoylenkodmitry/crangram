//! Playback options and the complete track list, outside the conversation header.
use std::sync::Arc;

use crangram_client::{AudioQueueState, AudioQueueTrack, AudioRepeatMode, AudioStepTrigger};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions, VerticalAlignment,
        composable, key, remember, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, snapshotFlow};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    list_actions::ActionDialog,
    presentation::MediaPlayerViewModel,
    quiet_tap::QuietTap as _,
    switch_row::{InlineSwitch, SwitchLabel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, PillButton, SearchInput, StyledSearchField, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(crate) fn AudioQueueSheet(
    queue: AudioQueueState,
    vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let queue = Arc::new(queue);
    ActionDialog(
        Callback::new(move || vm.get().on_audio_queue_panel(false)),
        move |place| {
            let queue = Arc::clone(&queue);
            Column(
                glass_modal_modifier(
                    place.width_in(0.0, 480.0).test_tag("audio-queue-panel"),
                    22.0,
                    palette,
                )
                .keep_taps()
                .padding(14.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    QueueHeader(Arc::clone(&queue), vm, palette);
                    QueueList(Arc::clone(&queue), vm, palette);
                },
            );
        },
    );
}

#[composable]
fn QueueHeader(
    queue: Arc<AudioQueueState>,
    vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let spec = IconButtonSpec::round(palette.surface_elevated, palette.text_primary, 36.0);
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                format!("Queue ({})", queue.tracks.len()),
                Modifier::empty().weight(1.0),
                text_style(16.0, FontWeight::BOLD, palette.text_primary),
            );
            let actions = vm.get().save_actions().collectAsStateWithLifecycle().get();
            if let Some(track) = queue.current()
                && actions.audio == Some((track.chat, track.message_id))
            {
                let (chat, id) = (track.chat, track.message_id);
                VectorIconButtonWithModifier(
                    IconKind::Download,
                    spec,
                    Modifier::empty().test_tag("audio-queue-download"),
                    move || vm.get().on_export_media(chat, id),
                );
            }
            VectorIconButtonWithModifier(
                IconKind::Close,
                spec,
                Modifier::empty().test_tag("audio-queue-close"),
                move || vm.get().on_audio_queue_panel(false),
            );
        },
    );
}

#[composable]
fn QueueList(
    queue: Arc<AudioQueueState>,
    vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let (shuffle, repeat, reversed) = (queue.shuffle, queue.repeat, queue.reversed);
    let input = remember(|| SearchInput::new("")).with(|s| *s);
    let query = rememberMutableStateOf(String::new);
    CollectFlow((), snapshotFlow(move || input.field.text()), move |text| {
        query.set(text)
    });
    if !queue.tracks.is_empty() {
        StyledSearchField(
            input,
            "Search title or artist".into(),
            None,
            Modifier::empty()
                .fill_max_width()
                .test_tag("audio-queue-search"),
            palette,
            Some(Callback::new(move || {
                input.field.set_text("");
            })),
            None,
        );
    }
    let filter = query.get();
    let indices = Arc::new(queue.matching_indices(&filter));
    let scroll = key((filter, reversed), || rememberLazyListState());
    LazyColumn(
        Modifier::empty()
            .fill_max_width()
            .test_tag("audio-queue-list"),
        scroll,
        LazyColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move |scope| {
            if queue.tracks.is_empty() {
                scope.item(move || {
                    Text(
                        "Play a song in a chat to start a queue.",
                        Modifier::empty().test_tag("audio-queue-empty"),
                        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                });
                return;
            }
            scope.item(move || AudioQueueControlsRow(shuffle, reversed, repeat, vm, palette));
            if indices.is_empty() {
                scope.item(move || {
                    Text(
                        "No matching tracks",
                        Modifier::empty().test_tag("audio-queue-no-results"),
                        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                });
                return;
            }
            let tracks = Arc::clone(&queue);
            let rows = Arc::clone(&indices);
            scope.items(LazyItems::new(rows.len()), move |position| {
                let i = rows[position];
                QueueTrack(
                    &tracks.tracks[i],
                    i,
                    tracks.current_index == Some(i),
                    vm,
                    palette,
                );
            });
        },
    );
}

#[composable]
fn QueueTrack(
    track: &AudioQueueTrack,
    index: usize,
    active: bool,
    vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let title = match track.performer.as_deref() {
        Some(artist) => format!("{} — {artist}", track.title),
        None => track.title.clone(),
    };
    let (chat, id) = (track.chat, track.message_id);
    let remove = format!("Remove {title} from queue");
    Row(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(12.0)
            .background(if active {
                palette.accent_soft
            } else {
                palette.surface
            })
            .padding_symmetric(10.0, 4.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                title.clone(),
                Modifier::empty()
                    .weight(1.0)
                    .test_tag(format!("audio-queue-item-{index}"))
                    .content_description(format!("Play {title}"))
                    .clickable(move |_| vm.get().on_select_queue_track(chat, id))
                    .padding_symmetric(0.0, 12.0),
                text_style(
                    14.0,
                    if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    },
                    if active {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                ),
                single_line_options(),
            );
            Text(
                "Remove",
                Modifier::empty()
                    .test_tag(format!("audio-queue-remove-{index}"))
                    .content_description(remove.clone())
                    .clickable(move |_| vm.get().on_remove_queue_track(chat, id))
                    .padding_symmetric(6.0, 12.0),
                text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
            );
        },
    );
}

#[composable]
fn AudioQueueControlsRow(
    shuffle_on: bool,
    reversed: bool,
    repeat_mode: AudioRepeatMode,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    FlowRow(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(0.0, 4.0)
            .test_tag("audio-queue-controls"),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(4.0),
        move || {
            PillButton(
                "Prev".to_owned(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().test_tag("audio-bar-prev-btn"),
                move || media_vm.get().on_audio_previous(),
            );
            PillButton(
                "Next".to_owned(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().test_tag("audio-bar-next-btn"),
                move || media_vm.get().on_audio_next(AudioStepTrigger::Manual),
            );
            InlineSwitch(
                SwitchLabel::new("Shuffle", "audio-bar-shuffle-btn"),
                shuffle_on,
                palette.text_primary,
                move |_| media_vm.get().on_toggle_audio_shuffle(),
            );
            InlineSwitch(
                SwitchLabel::new("Reverse order", "audio-bar-reverse-btn"),
                reversed,
                palette.text_primary,
                move |_| media_vm.get().on_reverse_audio_order(),
            );
            PillButton(
                repeat_mode.label().to_owned(),
                if repeat_mode == AudioRepeatMode::Off {
                    palette.surface
                } else {
                    palette.accent_soft
                },
                if repeat_mode == AudioRepeatMode::Off {
                    palette.text_primary
                } else {
                    palette.accent_text
                },
                Modifier::empty().test_tag("audio-bar-repeat-btn"),
                move || media_vm.get().on_cycle_audio_repeat(),
            );
            PillButton(
                "Clear".into(),
                palette.danger_soft,
                palette.danger_red,
                Modifier::empty().test_tag("audio-queue-clear-btn"),
                move || media_vm.get().on_clear_audio_queue(),
            );
        },
    );
}
