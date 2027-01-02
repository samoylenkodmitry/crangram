//! GIF image files use the Cranpose frame decoder. Telegram MP4 loops keep the media player.
use coroflow::{Dispatchers, with_context};
use crangram_client::{
    model::{ChatId, SharedBytes},
    storage::load_cached_message_media,
};
use cranpose::{LaunchedEffect, prelude::*, widgets::DialogSpec};
use cranpose_coroflow::Handle;
use cranpose_services::{GifPlayback, ImageLoadState, rememberGifImage};

use super::{GifHint, ThumbShutter, VideoActions, player_background};
use crate::{
    media_gallery::zoomed_image,
    presentation::{ActiveVideo, MediaPlayerViewModel},
    theme::CrangramPalette,
};

pub(super) async fn cached(chat: ChatId, id: i64) -> Option<SharedBytes> {
    with_context(&Dispatchers::io(), async move {
        load_cached_message_media(chat, id)
    })
    .await
    .ok()
    .flatten()
}

#[composable]
pub(super) fn Inline(
    bytes: &SharedBytes,
    name: String,
    chat: ChatId,
    id: i64,
    thumb: Option<SharedBytes>,
    palette: CrangramPalette,
) {
    let playback = if crate::motion::local_autoplay().current().gifs {
        GifPlayback::Loop
    } else {
        GifPlayback::Still
    };
    match rememberGifImage(bytes.to_arc(), playback).value() {
        ImageLoadState::Ready(bitmap) => {
            Image(
                BitmapPainter(bitmap),
                Some(name),
                Modifier::empty()
                    .fill_max_size()
                    .test_tag(format!("gif-frame-{id}")),
                Alignment::CENTER,
                ContentScale::Crop,
                1.0,
                None,
            );
        }
        other => {
            ThumbShutter(chat, id, thumb, name, ContentScale::Crop);
            GifHint(
                if matches!(other, ImageLoadState::Loading) {
                    "Opening GIF…"
                } else {
                    "GIF preview unavailable"
                },
                palette,
            );
        }
    }
}

#[composable]
pub(super) fn Missing(
    chat: ChatId,
    id: i64,
    vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    if chat.is_secret() {
        GifHint("GIF unavailable", palette);
        return;
    }
    crate::widgets::PillButton(
        "Download GIF again".to_owned(),
        palette.surface_elevated,
        palette.text_primary,
        Modifier::empty().test_tag(format!("gif-redownload-{id}")),
        move || vm.get().on_retry_missing_gif(chat, id),
    );
}

#[derive(Clone, PartialEq)]
enum File {
    Loading,
    Ready(SharedBytes),
    Missing,
}

#[composable]
pub(super) fn Viewer(
    video: ActiveVideo,
    vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let chat = video.stream.chat();
    let id = video.stream.message_id();
    let file = rememberKeyed((chat, id), |_| mutableStateOf(File::Loading));
    LaunchedEffect((chat, id), async move |_| {
        file.set(cached(chat, id).await.map_or(File::Missing, File::Ready));
    });
    crate::glass::GlassDialog(
        DialogSpec::default().with_window_insets(false),
        move |_| vm.get().on_close_video(),
        move || {
            let title = video.title.clone();
            let play = rememberMutableStateOf(|| !crate::motion::is_motion_reduced());
            Box(
                player_background(),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    match file.get() {
                        File::Ready(bytes) => key((chat, id), || {
                            Picture(bytes, title.clone(), play.get(), palette);
                            crate::widgets::PillButton(
                                if play.get() { "Stop GIF" } else { "Play GIF" }.to_owned(),
                                palette.surface_elevated,
                                palette.text_primary,
                                Modifier::empty()
                                    .align(Alignment::BOTTOM_CENTER)
                                    .test_tag("gif-playback"),
                                move || play.set(!play.get_non_reactive()),
                            );
                        }),
                        File::Loading => GifHint("Opening GIF…", palette),
                        File::Missing => Missing(chat, id, vm, palette),
                    }
                    Row(
                        Modifier::empty().align(Alignment::TOP_END),
                        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                        move || VideoActions(chat, id, vm, palette),
                    );
                },
            );
        },
    );
}

#[composable]
fn Picture(bytes: SharedBytes, title: String, play: bool, palette: CrangramPalette) {
    let zoom = remember(ZoomState::new).with(|s| *s);
    let playback = if play {
        GifPlayback::Loop
    } else {
        GifPlayback::Still
    };
    let bitmap = match rememberGifImage(bytes.to_arc(), playback).value() {
        ImageLoadState::Ready(image) => image,
        ImageLoadState::Loading => return GifHint("Opening GIF…", palette),
        ImageLoadState::Failed(_) => return GifHint("Could not decode GIF", palette),
    };
    BoxWithConstraints(Modifier::empty().fill_max_size(), move |scope| {
        let bounds = scope.constraints();
        let viewport = Size::new(bounds.max_width, bounds.max_height);
        let pixels = Size::new(bitmap.width() as f32, bitmap.height() as f32);
        Image(
            BitmapPainter(bitmap.clone()),
            Some(title.clone()),
            zoomed_image(Some(zoom), viewport, pixels).test_tag("gif-fullscreen-frame"),
            Alignment::CENTER,
            ContentScale::Fit,
            1.0,
            None,
        );
    });
}
