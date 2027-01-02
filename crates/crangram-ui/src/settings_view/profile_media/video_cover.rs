//! Choose an actual presentation timestamp. The decoder stays muted and paused.
use std::{sync::Arc, time::Duration};

use cranpose::{
    prelude::{
        Brush, Canvas, CornerRadii, LinearArrangement, Modifier, MutableState, Point, Rect, Row,
        RowSpec, Size, Slider, SliderSpec, Text, VerticalAlignment, composable,
    },
    text::FontWeight,
};

use crate::{
    presentation::ProfilePreview,
    theme::{CrangramPalette, text_style},
    widgets::PillButtonEnabled,
};

#[composable]
pub(super) fn Preview(shown: Arc<ProfilePreview>, index: usize, palette: CrangramPalette) {
    #[cfg(feature = "video")]
    {
        use cranpose::prelude::{ContentFrame, ContentScale, LaunchedEffect, rememberPlayerWith};
        use cranpose_services::{AudioRole, MediaItem, rememberPlayerError};

        let player = rememberPlayerWith(|builder| builder.with_audio_role(AudioRole::Muted));
        let decoder = player.clone();
        let position = shown.frames[index];
        LaunchedEffect((player.id(), position), async move |_| {
            if decoder.media_item_count() == 0 {
                let item = MediaItem::from_bytes(shown.bytes.to_arc(), shown.mime);
                decoder.set_muted(true);
                decoder.set_media_items(vec![item], 0, position);
                decoder.prepare();
            } else {
                decoder.seek_to(position);
            }
        });
        let error = rememberPlayerError(&player);
        ContentFrame(
            player,
            Modifier::empty()
                .fill_max_size()
                .content_description("Selected profile video frame"),
            ContentScale::Fit,
            move || {
                let notice = if error.read(Option::is_some) {
                    "Video preview unavailable"
                } else {
                    "Loading frame…"
                };
                Text(
                    notice,
                    Modifier::empty(),
                    text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            },
        );
    }
    #[cfg(not(feature = "video"))]
    {
        let _ = (shown, index);
        Text(
            "Video preview unavailable. Choose the cover by frame number.",
            Modifier::empty(),
            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
        );
    }
}

#[composable]
pub(super) fn Controls(
    frames: &[Duration],
    selected: MutableState<usize>,
    palette: CrangramPalette,
) {
    let count = frames.len();
    let current = selected.get();
    let Some(time) = frames.get(current) else {
        return;
    };
    let label = format!(
        "Cover frame {} of {count} · {:.3} s",
        current + 1,
        time.as_secs_f64()
    );
    Text(
        label.clone(),
        Modifier::empty().test_tag("profile-cover-time"),
        text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
    );
    if count < 2 {
        return;
    }
    let last = count - 1;
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .vertical_alignment(VerticalAlignment::CenterVertically)
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            PillButtonEnabled(
                "−".into(),
                palette.surface_elevated,
                palette.accent_text,
                current > 0,
                Modifier::empty()
                    .test_tag("profile-cover-previous")
                    .content_description("Previous frame"),
                move || selected.update(|i| *i = i.saturating_sub(1)),
            );
            const THUMB: f32 = 14.0;
            Slider(
                Modifier::empty()
                    .weight(1.0)
                    .height(44.0)
                    .test_tag("profile-cover-slider")
                    .content_description(label.clone()),
                current as f32 / last as f32,
                move |next| selected.set(((next * last as f32).round() as usize).min(last)),
                || {},
                SliderSpec::new()
                    .thumb_extent(THUMB)
                    .rotary_step(1.0 / last as f32),
                move |track| {
                    let fraction = track.value();
                    Canvas(Modifier::empty().fill_max_size(), move |canvas| {
                        let size = canvas.size();
                        let y = size.height * 0.5;
                        let diameter = THUMB.min(size.width);
                        let offset = (size.width - diameter) * fraction;
                        canvas.draw_round_rect_at(
                            Rect::from_origin_size(
                                Point::new(0.0, y - 2.0),
                                Size::new(size.width, 4.0),
                            ),
                            Brush::solid(palette.surface_elevated),
                            CornerRadii::uniform(2.0),
                        );
                        canvas.draw_round_rect_at(
                            Rect::from_origin_size(
                                Point::new(offset, y - diameter * 0.5),
                                Size::new(diameter, diameter),
                            ),
                            Brush::solid(palette.accent),
                            CornerRadii::uniform(diameter * 0.5),
                        );
                    });
                },
            );
            PillButtonEnabled(
                "+".into(),
                palette.surface_elevated,
                palette.accent_text,
                current < last,
                Modifier::empty()
                    .test_tag("profile-cover-next")
                    .content_description("Next frame"),
                move || selected.update(|i| *i = (*i + 1).min(last)),
            );
        },
    );
}
