//! The notice that floats over every screen and goes by itself.

use std::time::Duration;

use crangram_client::ClientCommand;
use cranpose::{
    prelude::*,
    text::FontWeight,
    widgets::{Popup, local_popup_viewport},
};
use cranpose_animation::animateFloatAsState;
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    motion::{colour_shift, rememberLatest},
    theme::{CrangramPalette, text_style},
};

const WIDEST: f32 = 440.0;
const SIDE: f32 = 16.0;
const RADIUS: f32 = 22.0;
// How far above its place the notice comes from.
const RISE: f32 = 16.0;
const GONE: f32 = 0.004;

// The time a person needs to see a notice and to read it.
fn reading_time(message: &str) -> Duration {
    const TO_SEE: Duration = Duration::from_millis(3200);
    const PER_LETTER: Duration = Duration::from_millis(45);
    TO_SEE + PER_LETTER * message.chars().count().min(120) as u32
}

/// Shows the newest notice `top` under the upper edge of the window, over all screens and dialogs.
/// A tap sends it away.
#[composable]
pub(crate) fn NoticeSlot(services: Handle<AppServices>, top: f32, palette: CrangramPalette) {
    let message = services
        .get()
        .telegram
        .banner()
        .collectAsStateWithLifecycle()
        .get();
    let dismiss = move || {
        services
            .get()
            .telegram
            .dispatch(ClientCommand::DismissBanner);
    };
    let last = rememberLatest(message.clone());
    let presence = animateFloatAsState(
        f32::from(message.is_some()),
        colour_shift(),
        "notice presence",
    );
    let is_seen = derivedStateOf(move || presence.get() > GONE).get();
    let is_due = message.is_some();
    LaunchedEffect(message.clone(), async move |_| {
        if let Some(message) = message {
            delay(reading_time(&message)).await;
            dismiss();
        }
    });
    let Some(words) = last.filter(|_| is_due || is_seen) else {
        return;
    };
    let width = local_popup_viewport().current().get().width;
    let place = Rect {
        x: 0.0,
        y: top,
        width,
        height: 0.0,
    };
    Popup(place, Point::new(0.0, 0.0), move || {
        let words = words.clone();
        Box(
            Modifier::empty().width(width).padding_symmetric(SIDE, 0.0),
            BoxSpec::new().content_alignment(Alignment::TOP_CENTER),
            move || {
                let words = words.clone();
                let card = Modifier::empty()
                    .test_tag("notice")
                    .width_in(0.0, WIDEST)
                    .graphics_layer(move || {
                        let presence = presence.get();
                        GraphicsLayer {
                            alpha: presence,
                            translation_y: RISE * (presence - 1.0),
                            ..Default::default()
                        }
                    });
                Box(
                    crate::glass::raised(card, RADIUS, palette)
                        .clickable(move |_| dismiss())
                        .padding_symmetric(18.0, 11.0),
                    BoxSpec::new(),
                    move || {
                        Text(
                            words.clone(),
                            Modifier::empty(),
                            text_style(13.5, FontWeight::MEDIUM, palette.text_primary),
                        );
                    },
                );
            },
        );
    });
}
