//! An invoice image is independent of the order and receipt controls.

use crangram_client::{ChatId, InvoicePhoto, InvoicePhotoState, browser_display_host};
use cranpose::{
    AsyncImage,
    prelude::{
        ContentScale, ImageRequest, Modifier, Text, composable, key, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, content_image_key},
};

#[composable]
pub(crate) fn InvoicePicture(
    photo: InvoicePhoto,
    title: String,
    chat: ChatId,
    source: i64,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let control = Modifier::empty().test_tag(format!("invoice-photo-load-{source}"));
    if let Some(url) = photo.direct_url() {
        key((chat, source, url.to_owned()), || {
            let allowed = rememberMutableStateOf(|| false);
            if allowed.get() {
                ProductImage(ImageRequest::new(url), title, source, palette);
            } else {
                PillButton(
                    format!("Load photo from {}", browser_display_host(url)),
                    palette.surface_elevated,
                    palette.accent_text,
                    control,
                    move || allowed.set(true),
                );
            }
        });
        return;
    }
    match photo.state() {
        InvoicePhotoState::Loaded(bytes) => ProductImage(
            ImageRequest::bytes(content_image_key("invoice", bytes), bytes.to_arc()),
            title,
            source,
            palette,
        ),
        InvoicePhotoState::Loading => PhotoStatus("Loading photo…", palette),
        state => {
            let label = if *state == InvoicePhotoState::Retry {
                "Retry photo"
            } else {
                "View product photo"
            };
            PillButton(
                label.into(),
                palette.surface_elevated,
                palette.accent_text,
                control,
                move || vm.get().on_load_invoice_photo(chat, source),
            );
        }
    }
}

#[composable]
fn ProductImage(image: ImageRequest, title: String, source: i64, palette: CrangramPalette) {
    AsyncImage(
        image,
        Some(title),
        Modifier::empty()
            .fill_max_width()
            .height(150.)
            .rounded_corners(10.)
            .clip_to_bounds()
            .test_tag(format!("invoice-photo-{source}")),
        ContentScale::Fit,
        move || PhotoStatus("Loading photo…", palette),
        move |_| PhotoStatus("Photo unavailable", palette),
    );
}

#[composable]
fn PhotoStatus(label: &'static str, palette: CrangramPalette) {
    Text(
        label,
        Modifier::empty(),
        text_style(13., FontWeight::NORMAL, palette.text_secondary),
    );
}
