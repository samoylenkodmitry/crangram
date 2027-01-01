//! A paid post shares one Telegram message ID across its files.
use crangram_client::{PaidAlbum, PaidAlbumItem, PaidItem, PaidPhoto, PaidPhotoState};
use cranpose::{AsyncImage, DisposableEffect, prelude::*, text::FontWeight};
use cranpose_coroflow::{Handle, StateFlowCollect};

use super::{GalleryDialog, GalleryItem, GalleryPage};
use crate::{
    icons::{IconKind, VectorIcon},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, format_duration},
};

#[composable]
pub(crate) fn PaidAlbumCard(
    album: PaidAlbum,
    max_width: f32,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let selected = rememberMutableStateOf(|| None::<PaidItem>);
    let grid = album.clone();
    Column(
        Modifier::empty().width_in(0.0, max_width).fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            for pair in grid.pages().chunks(2) {
                let tiles = pair.to_vec();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        for tile in &tiles {
                            PaidTile(tile.clone(), selected, palette);
                        }
                    },
                );
            }
        },
    );
    if let Some(item) = selected.get() {
        let items = album
            .pages()
            .iter()
            .map(|page| GalleryItem {
                chat: page.key.chat,
                message_id: page.key.message_id,
                paid: Some(page.clone()),
                bytes: page.thumbnail.clone(),
                width: page.width,
                height: page.height,
                sender_name: "Album".into(),
                time_label: String::new(),
                caption: String::new(),
                still: crangram_client::PhotoStill::Preview,
                protected: true,
                covered: page.spoiler,
            })
            .collect();
        GalleryDialog(
            items,
            (item.chat, item.message_id, Some(item)),
            palette,
            Callback::new(move || selected.set(None)),
            Some(vm),
        );
    }
}

#[composable]
fn PaidTile(
    tile: PaidAlbumItem,
    selected: MutableState<Option<PaidItem>>,
    palette: CrangramPalette,
) {
    let id = tile.key;
    Box(
        Modifier::empty()
            .weight(1.0)
            .height(128.0)
            .rounded_corners(10.0)
            .clip_to_bounds()
            .background(palette.code_bg)
            .test_tag(format!("paid-tile-{}-{}", id.message_id, id.index))
            .clickable(move |_: Point| selected.set(Some(id))),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if tile.spoiler {
                VectorIcon(IconKind::EyeOff, palette.text_primary, 26.0);
            } else {
                if let Some(bytes) = tile.thumbnail.as_ref().filter(|b| !b.is_empty()) {
                    AsyncImage(
                        crate::photo_request(id.chat, id.message_id, bytes),
                        Some("Album preview".to_owned()),
                        Modifier::empty().fill_max_size(),
                        ContentScale::Crop,
                        || {},
                        |_| {},
                    );
                } else if tile.video.is_none() {
                    VectorIcon(IconKind::Photo, palette.text_primary, 26.0);
                }
                if let Some(video) = &tile.video {
                    VectorIcon(IconKind::Play, palette.text_primary, 30.0);
                    Text(
                        format_duration(video.seconds.max(0) as u32),
                        Modifier::empty()
                            .align(Alignment::BOTTOM_END)
                            .background(palette.code_bg)
                            .padding(4.0),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
                    );
                }
            }
        },
    );
}

#[composable(no_skip)]
pub(super) fn PaidPage(
    mut photo: GalleryItem,
    item: PaidItem,
    zoom: Option<ZoomState>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let attempt = rememberMutableStateOf(|| 0u64);
    let request = key(attempt.get(), || {
        remember(|| PaidPhoto::new(item)).with(Clone::clone)
    });
    let status = request.state().collectAsStateWithLifecycle().get();
    DisposableEffect((item, attempt.get()), move |scope| {
        vm.get().on_open_paid_photo(request.clone());
        scope.on_dispose(move || vm.get().on_close_paid_photo(request))
    });
    match status {
        PaidPhotoState::Ready(bytes) => photo.bytes = Some(bytes),
        PaidPhotoState::Loading => photo.still = crangram_client::PhotoStill::Downloading,
        PaidPhotoState::Unavailable => {
            Box(
                Modifier::empty().fill_max_size(),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        "Retry photo",
                        Modifier::empty()
                            .test_tag("paid-photo-retry")
                            .clickable(move |_: Point| {
                                attempt.set(attempt.get_non_reactive().wrapping_add(1));
                            })
                            .padding(12.0),
                        text_style(16.0, FontWeight::MEDIUM, palette.accent_text),
                    );
                },
            );
            return;
        }
    }
    GalleryPage(photo, zoom, palette, None);
}
