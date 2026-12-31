// The shell owns the decoder and picture. The message row measures its position.
use std::cell::OnceCell;

use cranpose::prelude::{
    CompositionLocal, CompositionLocalProvider, MutableState, Point, PointerEventKind, Rect, Size,
    compositionLocalOf, mutableStateOf, rememberKeyed,
};
#[cfg(feature = "video")]
use cranpose_services::Player;

use super::*;

pub(crate) const NOTE_SIZE: f32 = 184.0;

#[derive(Clone, PartialEq)]
struct Session {
    source: ActiveRoundVideo,
    inline: MutableState<Rect>,
    floating: bool,
    detached: MutableState<Rect>,
    #[cfg(feature = "video")]
    player: Player,
}

fn local_note() -> CompositionLocal<Option<Session>> {
    thread_local! {
        static NOTE: OnceCell<CompositionLocal<Option<Session>>> = const { OnceCell::new() };
    }
    NOTE.with(|slot| slot.get_or_init(|| compositionLocalOf(|| None)).clone())
}

#[composable]
fn rememberNote(
    source: ActiveRoundVideo,
    vm: Handle<MediaPlayerViewModel>,
    viewport: Size,
) -> Session {
    let (inline, detached) = rememberKeyed(source.stream.clone(), |_| {
        (
            mutableStateOf(Rect::default()),
            mutableStateOf(Rect::default()),
        )
    });
    #[cfg(feature = "video")]
    let player = {
        let player = rememberPlayer();
        PlayMedia(
            player.clone(),
            rememberStreamItem(&source.stream, &source.mime_type),
            MediaPlayback::Once,
        );
        let state = rememberPlayerState(&player).value();
        let stream = source.stream.clone();
        LaunchedEffect((stream.clone(), state), async move |_| {
            if state == PlayerState::Ended {
                vm.get().on_stop_round(&stream);
            }
        });
        player
    };
    let safe = window_insets().combined();
    let rect = inline.get();
    // Navigation can retain the old layout during a transition.
    let current = vm.get().active_chat().collectAsStateWithLifecycle().get();
    let on_screen = current == source.origin
        && rect.height > 0.0
        && rect.y + rect.height > safe.top
        && rect.y < viewport.height - safe.bottom
        && rect.x + rect.width > safe.left
        && rect.x < viewport.width + safe.left;
    Session {
        source,
        inline,
        floating: !on_screen && viewport.width > 0.0 && viewport.height > 0.0,
        detached,
        #[cfg(feature = "video")]
        player,
    }
}

#[composable]
pub(crate) fn RoundVideoHost(
    vm: Handle<MediaPlayerViewModel>,
    viewport: Size,
    palette: CrangramPalette,
    content: impl Fn() + 'static,
) {
    let active = vm
        .get()
        .state()
        .collectAsStateWithLifecycle()
        .get()
        .active_round;
    let session = active.map(|source| rememberNote(source, vm, viewport));
    CompositionLocalProvider([local_note().provides(session.clone())], content);
    if let Some(session) = session {
        FloatingNote(session.clone(), viewport, palette, vm);
        #[cfg(feature = "video")]
        NotePicture(session, palette);
    }
}

#[composable]
pub(crate) fn InlineRoundVideoSurface(
    source: ActiveRoundVideo,
    thumb: Option<SharedBytes>,
    palette: CrangramPalette,
    vm: Handle<MediaPlayerViewModel>,
) {
    let Some(session) = local_note().current().filter(|s| s.source == source) else {
        return;
    };
    let rect = session.inline;
    DisposableEffect(source.stream.clone(), move |scope| {
        scope.on_dispose(move || rect.set(Rect::default()))
    });
    let modifier = Modifier::empty().test_tag(format!("video-card-{}", source.stream.message_id()));
    NoteCard(modifier, session, thumb, palette, vm, false);
}

#[composable]
fn FloatingNote(
    session: Session,
    viewport: Size,
    palette: CrangramPalette,
    vm: Handle<MediaPlayerViewModel>,
) {
    let safe = window_insets().combined();
    let location = rememberMutableStateOf(|| None::<Point>);
    let size = rememberMutableStateOf(Size::default);
    if !session.floating {
        return;
    }
    let modifier = Modifier::empty()
        .absolute_offset_with(move || {
            let size = size.get();
            let right = (viewport.width - size.width).max(0.0);
            let bottom = (viewport.height - safe.bottom - size.height).max(safe.top);
            let origin = location
                .get()
                .unwrap_or_else(|| Point::new(right, safe.top));
            Point::new(origin.x.clamp(0.0, right), origin.y.clamp(safe.top, bottom))
        })
        .report_size_state(size)
        .test_tag("round-video-floating")
        .pointer_input(safe.left.to_bits(), move |scope| async move {
            scope
                .await_pointer_event_scope(|events| async move {
                    let mut held = None;
                    loop {
                        let event = events.await_pointer_event().await;
                        match event.kind {
                            PointerEventKind::Down if held.is_none() => {
                                held = Some((event.id, event.position));
                            }
                            PointerEventKind::Move => {
                                let Some((id, anchor)) = held else {
                                    continue;
                                };
                                if id != event.id || event.is_consumed() {
                                    continue;
                                }
                                location.set(Some(Point::new(
                                    event.global_position.x - safe.left - anchor.x,
                                    event.global_position.y - anchor.y,
                                )));
                                event.consume();
                            }
                            PointerEventKind::Up | PointerEventKind::Cancel
                                if held.is_some_and(|(id, _)| id == event.id) =>
                            {
                                held = None;
                            }
                            _ => {}
                        }
                    }
                })
                .await;
        });
    NoteCard(modifier, session, None, palette, vm, true);
}

#[composable]
fn NoteCard(
    modifier: Modifier,
    session: Session,
    thumb: Option<SharedBytes>,
    palette: CrangramPalette,
    vm: Handle<MediaPlayerViewModel>,
    floating: bool,
) {
    let diameter = if floating {
        NOTE_SIZE * 0.75
    } else {
        NOTE_SIZE
    };
    Column(
        modifier.width(NOTE_SIZE),
        ColumnSpec::new()
            .horizontal_alignment(cranpose::prelude::HorizontalAlignment::CenterHorizontally)
            .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let stream = session.source.stream.clone();
            let close = Callback::new(move || vm.get().on_stop_round(&stream));
            let disc = Modifier::empty()
                .size_points(diameter, diameter)
                .rounded_corners(diameter * 0.5)
                .background(palette.code_bg)
                .clip_to_bounds()
                .test_tag("round-video-active-surface")
                .report_window_rect_state(if floating {
                    session.detached
                } else {
                    session.inline
                });
            let frame = session.clone();
            let thumb = thumb.clone();
            Box(
                disc,
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    let chat = frame.source.stream.chat();
                    let message_id = frame.source.stream.message_id();
                    ThumbShutter(
                        chat,
                        message_id,
                        thumb.clone(),
                        "Video note".to_owned(),
                        ContentScale::Crop,
                    );
                },
            );
            RoundVideoControlBar(session.clone(), palette, close);
        },
    );
}

// One surface consumes the decoded frames for the full session. Relayout can move
// that surface while the decoder is paused and has no new picture to present.
#[cfg(feature = "video")]
#[composable]
fn NotePicture(frame: Session, palette: CrangramPalette) {
    let rect = if frame.floating {
        frame.detached
    } else {
        frame.inline
    }
    .get();
    let left = window_insets().safe_area.left;
    Box(
        Modifier::empty()
            .absolute_offset(rect.x - left, rect.y)
            .size_points(rect.width, rect.height)
            .rounded_corners(rect.width * 0.5)
            .clip_to_bounds()
            .test_tag("round-video-picture"),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            ContentFrame(
                frame.player.clone(),
                Modifier::empty().fill_max_size(),
                ContentScale::Crop,
                || {},
            );
            PlaybackNotice(rememberPlaybackStatus(&frame.player));
            let frac = rememberPlaybackTimeline(&frame.player, None).fraction();
            let accent = palette.accent;
            Canvas(Modifier::empty().fill_max_size(), move |scope| {
                let size = scope.size();
                let radius = size.width.min(size.height) * 0.5 - 3.0;
                if radius > 0.0 && frac > 0.0 {
                    scope.draw_arc(
                        Brush::solid(accent),
                        Point::new(size.width * 0.5, size.height * 0.5),
                        radius,
                        -FRAC_PI_2,
                        frac * TAU,
                        Stroke {
                            width: 3.5,
                            cap: StrokeCap::Round,
                            ..Stroke::default()
                        },
                    );
                }
            });
        },
    );
}

#[composable]
fn RoundVideoControlBar(session: Session, palette: CrangramPalette, close: Callback) {
    let spec = IconButtonSpec::round(Color::TRANSPARENT, palette.text_primary, 36.0);
    Row(
        crate::glass::panel(
            Modifier::empty().test_tag("round-video-controls"),
            spec.hit_size * 0.5,
            palette.code_bg,
        ),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            #[cfg(feature = "video")]
            {
                let player = &session.player;
                let play = rememberPlayPauseButtonState(player);
                let mute = rememberMuteButtonState(player);
                let speed = rememberPlaybackSpeedState(player);
                VectorIconButtonWithModifier(
                    if play.show_play() {
                        IconKind::Play
                    } else {
                        IconKind::Pause
                    },
                    spec,
                    Modifier::empty().test_tag("round-video-pause-btn"),
                    move || play.on_click(),
                );
                let muted = mute.is_muted();
                VectorIconButtonWithModifier(
                    if muted {
                        IconKind::Speaker
                    } else {
                        IconKind::Muted
                    },
                    spec,
                    Modifier::empty()
                        .test_tag("round-video-mute-btn")
                        .content_description(if muted { "Unmute" } else { "Mute" }),
                    move || mute.on_click(),
                );
                let value = speed.playback_speed();
                let label = format!("{value}×");
                Box(
                    Modifier::empty()
                        .size_points(spec.hit_size, spec.hit_size)
                        .test_tag("round-video-speed-btn")
                        .content_description(format!("Playback speed {value}×"))
                        .clickable(move |_| {
                            speed.update_playback_speed(next_round_video_speed(value));
                        }),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            label.clone(),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                    },
                );
            }
            #[cfg(not(feature = "video"))]
            let _ = &session;
            let stop = close.clone();
            VectorIconButtonWithModifier(
                IconKind::Close,
                spec,
                Modifier::empty()
                    .test_tag("round-video-stop-btn")
                    .content_description("Stop video note"),
                move || stop.call(),
            );
        },
    );
}

#[cfg(feature = "video")]
fn next_round_video_speed(speed: f32) -> f32 {
    if speed < 1.25 {
        1.5
    } else if speed < 1.75 {
        2.0
    } else {
        1.0
    }
}
