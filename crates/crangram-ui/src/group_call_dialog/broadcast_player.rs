//! Live room playback. The player owns the media clock and signals each transition.

use crangram_client::{BroadcastPart, BroadcastPlayback, GroupCallRef};
use cranpose::{
    LaunchedEffect,
    prelude::{
        BoxWithConstraints, BoxWithConstraintsScope, CollectEvents, ContentFrame, ContentScale,
        GraphicsLayer, Modifier, Text, composable, key, rememberMutableStateOf, rememberPlayer,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;
use cranpose_services::{
    MediaItem, PlayerEvent, PlayerState, rememberPlayerError, rememberPlayerEvents,
};

use crate::{
    presentation::GroupCallViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[composable]
pub(super) fn BroadcastPlayer(
    call: GroupCallRef,
    playback: Option<BroadcastPlayback>,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    if let Some(playback) = playback {
        let generation = playback.generation;
        key(generation, move || {
            StreamFrame(playback.clone(), vm, palette);
        });
        PillButton(
            "Stop watching".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("group-call-stop"),
            move || vm.get().on_stop_broadcast(generation),
        );
    } else {
        PillButton(
            "Watch broadcast".into(),
            palette.accent,
            palette.text_on_accent,
            Modifier::empty().test_tag("group-call-watch"),
            move || vm.get().on_watch(call),
        );
    }
}

fn item(part: &BroadcastPart) -> MediaItem {
    MediaItem::from_bytes(part.media.to_arc(), part.mime)
}

#[composable]
fn StreamFrame(
    playback: BroadcastPlayback,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let player = rememberPlayer();
    let installed = rememberMutableStateOf(|| None::<u64>);
    let queued = rememberMutableStateOf(|| None::<u64>);
    let events = rememberPlayerEvents(&player);
    let playlist = player.clone();
    CollectEvents(events, player.id(), move |event| {
        let Some(id) = installed.get() else { return };
        match event {
            PlayerEvent::MediaItemTransition { index: 1 } => {
                let Some(next) = queued.get() else { return };
                playlist.remove_media_item(0);
                installed.set(Some(next));
                queued.set(None);
            }
            PlayerEvent::PlaybackStateChanged(PlayerState::Ended) => {
                // Hold the completed ID until the next snapshot, even if a download
                // finishes before the client processes this event.
                playlist.clear_media_items();
                queued.set(None);
            }
            _ => return,
        }
        vm.get().on_part_ended(id);
    });
    let failed = rememberPlayerError(&player).read(Option::is_some);
    cranpose::KeepScreenOn(!failed && playback.current.is_some());
    if failed || playback.current.is_none() {
        Text(
            if failed {
                "Could not play the broadcast"
            } else {
                "Loading broadcast…"
            },
            Modifier::empty().test_tag("group-call-playback-status"),
            text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    if let Some(current) = playback.current {
        let rotation = current.rotation as f32;
        let aspect = cranpose::rememberPresentationState(&player).aspect_ratio();
        // A quarter turn needs the full square to avoid clipping a rotated landscape frame.
        let width_per_height = match (current.rotation, aspect) {
            (0 | 180, Some(ratio)) if ratio > 1.0 => ratio,
            _ => 1.0,
        };
        let view = player.clone();
        BoxWithConstraints(Modifier::empty().fill_max_width(), move |scope| {
            ContentFrame(
                view.clone(),
                Modifier::empty()
                    .fill_max_width()
                    .height(scope.max_width().0 / width_per_height)
                    .graphics_layer(move || GraphicsLayer {
                        rotation_z: rotation,
                        ..Default::default()
                    })
                    .test_tag("group-call-video"),
                ContentScale::Fit,
                || {},
            );
        });
        let next = playback.next;
        LaunchedEffect(
            (current.id, next.as_ref().map(|part| part.id)),
            async move |_| {
                let start = installed.get() != Some(current.id);
                if start {
                    player.set_media_item(item(&current));
                    installed.set(Some(current.id));
                    queued.set(None);
                }
                if let Some(next) = next
                    && queued.get().is_none()
                    && player.media_item_count() == 1
                {
                    player.add_media_item(item(&next));
                    queued.set(Some(next.id));
                }
                if start {
                    player.prepare();
                    player.play();
                }
            },
        );
    }
}
