// How a message shows a file that loads to the disk.

use std::f32::consts::{FRAC_PI_2, TAU};

use crangram_client::model::ChatId;
use cranpose::{
    liquid::LiquidMotion,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Modifier, Point, Stroke, StrokeCap,
        composable,
    },
};
use cranpose_animation::animateFloatAsState;
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconKind, VectorIcon},
    presentation::ChatViewModel,
};

const RING_STROKE: f32 = 2.5;

/// The part of the file that is here, from 0 to 100. `None` before the first part comes.
#[composable]
pub(crate) fn rememberDownloadPercent(
    vm: Handle<ChatViewModel>,
    chat: ChatId,
    message_id: i64,
) -> Option<u8> {
    let files = vm.get().downloads().collectAsStateWithLifecycle().get();
    files
        .iter()
        .find(|file| {
            file.chat == chat
                && file.message_id == message_id
                && file.status == crangram_client::model::DownloadStatus::Loading
        })
        .map(|file| file.percent)
}

/// A ring that fills with the file around a cross, for a tap there stops the download.
#[composable]
pub(crate) fn DownloadRing(percent: Option<u8>, size: f32, color: Color) {
    let filled = f32::from(percent.unwrap_or(0)) / 100.0;
    let filled = animateFloatAsState(filled, LiquidMotion::smooth(), "downloaded part");
    Box(
        Modifier::empty().size_points(size, size),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Canvas(Modifier::empty().fill_max_size(), move |scope| {
                let radius = (size - RING_STROKE) * 0.5;
                let center = Point {
                    x: size * 0.5,
                    y: size * 0.5,
                };
                let track = Color(color.0, color.1, color.2, color.3 * 0.28);
                let stroke = Stroke::new(RING_STROKE).with_cap(StrokeCap::Round);
                scope.draw_circle_stroked(Brush::solid(track), center, radius, stroke);
                // A sliver at the top says that the download runs.
                let sweep = TAU * filled.get().clamp(0.04, 1.0);
                scope.draw_arc(
                    Brush::solid(color),
                    center,
                    radius,
                    -FRAC_PI_2,
                    sweep,
                    stroke,
                );
            });
            VectorIcon(IconKind::Close, color, size * 0.5);
        },
    );
}
