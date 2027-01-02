//! Only fullscreen playback time counts toward Telegram's next card boundary.
use std::sync::Arc;

use crangram_client::ChatId;
use cranpose::prelude::{
    Alignment, BoxWithConstraints, BoxWithConstraintsScope, Column, ColumnSpec, DisposableEffect,
    LaunchedEffect, LifecycleState, Modifier, Rect, ScrollState, composable, key,
    local_lifecycle_state, remember, rememberMutableStateOf,
};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{Player, rememberIsPlaying};

use crate::{
    presentation::MediaPlayerViewModel,
    sponsored::{PlayerOffer, Viewport},
    theme::CrangramPalette,
    widgets::PillButton,
};

#[composable]
pub(super) fn Session(
    player: &Player,
    video: &super::ActiveVideo,
    pip: bool,
    vm: Handle<MediaPlayerViewModel>,
) {
    let chat = video.stream.chat();
    if !matches!(chat, ChatId::Channel(_)) || video.animation.is_some() {
        return;
    }
    let id = video.stream.message_id();
    let playing = rememberIsPlaying(player).get()
        && !pip
        && local_lifecycle_state().current() == LifecycleState::Resumed;
    DisposableEffect(chat, move |scope| {
        scope.on_dispose(move || vm.get().sponsorship.close())
    });
    LaunchedEffect((chat, id, playing), async move |_| {
        vm.get()
            .sponsorship
            .on_playback(chat, playing.then_some(id));
    });
}

#[composable]
pub(super) fn Overlay(chat: ChatId, vm: Handle<MediaPlayerViewModel>, palette: CrangramPalette) {
    let window = vm
        .get()
        .sponsorship
        .visible()
        .collectAsStateWithLifecycle()
        .get();
    let Some(card) = window.card.filter(|c| c.key.chat == chat) else {
        return;
    };
    let resumed = local_lifecycle_state().current() == LifecycleState::Resumed;
    key(card.key.clone(), move || {
        let pane = rememberMutableStateOf(|| Rect::EMPTY);
        let scroll = remember(|| ScrollState::new(0.)).with(|s| *s);
        let card = Arc::clone(&card);
        BoxWithConstraints(
            Modifier::empty().align(Alignment::BOTTOM_END).padding(12.),
            move |outer| {
                let height = outer.constraints().max_height;
                let area = Viewport {
                    pane,
                    visible: resumed,
                    top: 0.,
                    bottom: 0.,
                };
                let card = Arc::clone(&card);
                Column(
                    Modifier::empty()
                        .width_in(0., 340.)
                        .fill_max_width()
                        .height_in(0., height * 0.55)
                        .test_tag("video-offer")
                        .report_window_rect_state(pane)
                        .vertical_scroll(scroll, false),
                    ColumnSpec::new(),
                    move || {
                        if window.dismissible {
                            let target = card.key.clone();
                            PillButton(
                                "Hide".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty().test_tag("video-offer-hide"),
                                move || vm.get().sponsorship.dismiss(&target),
                            );
                        }
                        PlayerOffer(Arc::clone(&card), area, palette, vm);
                    },
                );
            },
        );
    });
}
