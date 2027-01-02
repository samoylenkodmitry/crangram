//! A one-time photo must never enter the shared image cache.
use crangram_client::SharedBytes;
use cranpose::{
    LaunchedEffect,
    prelude::{
        Alignment, BitmapPainter, Box, BoxSpec, ContentScale, Image, Modifier, Text, composable,
        mutableStateOf, rememberKeyed,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_services::{
    ImageCacheLimits, ImageLoadState, ImageLoader, ImageRequest, local_http_client,
};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::content_image_key,
};

#[composable]
pub(super) fn EphemeralPhoto(bytes: SharedBytes, palette: CrangramPalette) {
    let request = ImageRequest::bytes(content_image_key("ephemeral", &bytes), bytes.to_arc());
    let decoded = rememberKeyed(request.clone(), |_| mutableStateOf(ImageLoadState::Loading));
    let client = local_http_client().current();
    LaunchedEffect(request.clone(), async move |_| {
        let loader = ImageLoader::new(
            ImageCacheLimits {
                memory_bytes: 0,
                disk_bytes: 0,
            },
            None,
        );
        decoded.set(match loader.load(client, &request).await {
            Ok(image) => ImageLoadState::Ready(image),
            Err(error) => ImageLoadState::Failed(error),
        });
    });
    Box(
        Modifier::empty()
            .fill_max_width()
            .height(260.0)
            .rounded_corners(14.0)
            .background(palette.surface)
            .clip_to_bounds()
            .test_tag("ephemeral-viewer-photo"),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || match decoded.get() {
            ImageLoadState::Loading => {
                CircularProgressIndicator(
                    Modifier::empty()
                        .size_points(28.0, 28.0)
                        .content_description("Opening photo"),
                    palette.accent,
                    3.0,
                );
            }
            ImageLoadState::Ready(bitmap) => {
                Image(
                    BitmapPainter(bitmap),
                    Some("One-time photo".to_owned()),
                    Modifier::empty().fill_max_size(),
                    Alignment::CENTER,
                    ContentScale::Fit,
                    1.0,
                    None,
                );
            }
            ImageLoadState::Failed(_) => {
                Text(
                    "Could not display this photo",
                    Modifier::empty().test_tag("ephemeral-photo-error"),
                    text_style(13.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
        },
    );
}
