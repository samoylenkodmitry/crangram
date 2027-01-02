//! Keep selected media local until the user confirms this preview and audience.
use std::sync::Arc;

use coroflow::{Dispatchers, with_context};
use crangram_client::{MAX_PROFILE_MEDIA_BYTES, ProfilePhotoVisibility};
use cranpose::{
    prelude::{
        Alignment, BitmapPainter, Box, BoxSpec, Column, ColumnSpec, ContentScale,
        FilePickerOptions, Image, ImageRequest, LinearArrangement, Modifier, ScrollState, Text,
        TextWithOptions, composable, key, remember, rememberMutableStateOf,
        rememberOpenFileLauncher,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, rememberCoroutineScope};
use cranpose_services::{ImageLoadState, rememberAsyncImage};

use crate::{
    attachment_picker::media_filter,
    list_actions::ActionDialog,
    presentation::{ProfileMediaViewModel, ProfilePick, ProfilePreview, ProfileSource},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, PillButton, PillButtonEnabled, content_image_key, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(super) fn UploadControls(
    visibility: ProfilePhotoVisibility,
    blocked: bool,
    palette: CrangramPalette,
    vm: Handle<ProfileMediaViewModel>,
) {
    let scope = std::rc::Rc::downgrade(&rememberCoroutineScope().get());
    let picking = rememberMutableStateOf(|| None::<ProfilePick>);
    let reading = rememberMutableStateOf(|| false);
    let error = rememberMutableStateOf(|| None::<&'static str>);
    let launcher = rememberOpenFileLauncher("crangram.profile-media", move |picked| {
        let Some(scope) = scope.upgrade() else {
            return;
        };
        let Some(request) = picking.update(Option::take).filter(|r| vm.get().accepts(r)) else {
            return;
        };
        let handle = match picked {
            Ok(Some(handle)) => handle,
            Ok(None) => return,
            Err(_) => {
                error.set(Some("Could not open this file. Choose it again."));
                return;
            }
        };
        reading.set(true);
        scope.launch(async move {
            let name = handle.metadata().name;
            let result = crate::upload_content::read_bounded(
                handle,
                MAX_PROFILE_MEDIA_BYTES,
                "Profile media must be 20 MB or smaller.",
                "CranGram could not read this file.",
                || vm.get().accepts(&request),
            )
            .await;
            let result = match result {
                Ok(bytes) => {
                    let pick = request.clone();
                    with_context(&Dispatchers::default_pool(), async move {
                        ProfilePreview::prepare(pick, name, bytes)
                    })
                    .await
                    .unwrap_or(Err("Could not prepare this preview."))
                }
                Err(reason) => Err(reason),
            };
            reading.set(false);
            if vm.get().accepts(&request) {
                match result {
                    Ok(preview) => vm.get().on_preview(preview),
                    Err(reason) => error.set(Some(reason)),
                }
            }
        });
    });
    let preview = vm.get().preview().collectAsStateWithLifecycle().get();
    let preview = preview.filter(|p| vm.get().accepts(&p.pick));
    let enabled = !blocked && !reading.get() && preview.is_none();
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(6.0),
        move || {
            for (source, label, tag) in [
                (ProfileSource::Photo, "Upload Photo", "profile-upload-photo"),
                (ProfileSource::Video, "Upload Video", "profile-upload-video"),
            ] {
                let video = source == ProfileSource::Video;
                let launcher = launcher.clone();
                PillButtonEnabled(
                    label.into(),
                    if video {
                        palette.surface_elevated
                    } else {
                        palette.accent
                    },
                    if video {
                        palette.accent_text
                    } else {
                        palette.text_on_accent
                    },
                    enabled,
                    Modifier::empty().test_tag(tag),
                    move || {
                        if launcher.is_in_flight() || reading.get_non_reactive() {
                            return;
                        }
                        let Some(request) = vm.get().pick(source, visibility) else {
                            return;
                        };
                        let (title, filter) = if video {
                            (
                                "Choose profile video",
                                media_filter("Videos", &["mp4", "mov"]),
                            )
                        } else {
                            (
                                "Choose profile photo",
                                media_filter("Images", &["jpg", "jpeg", "png", "webp"]),
                            )
                        };
                        error.set(None);
                        picking.set(Some(request));
                        launcher.launch(
                            FilePickerOptions::default()
                                .with_title(title)
                                .with_filter(filter),
                        );
                    },
                );
            }
        },
    );
    if reading.get() {
        Text(
            "Preparing preview…",
            Modifier::empty(),
            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
        );
    } else if let Some(reason) = error.get() {
        Text(
            reason,
            Modifier::empty().test_tag("profile-preview-error"),
            text_style(14.0, FontWeight::MEDIUM, palette.danger_red),
        );
    }
    if let Some(shown) = preview {
        key(shown.bytes.fingerprint(), move || {
            Review(shown, vm, palette, blocked)
        });
    }
}

#[composable]
fn Review(
    shown: Arc<ProfilePreview>,
    vm: Handle<ProfileMediaViewModel>,
    palette: CrangramPalette,
    blocked: bool,
) {
    const PREVIEW_HEIGHT: f32 = 184.0;
    const PANEL_WIDTH: f32 = 420.0;
    let frame = rememberMutableStateOf(|| 0_usize);
    let photo = if shown.pick.source == ProfileSource::Video {
        None
    } else {
        let scale = cranpose::prelude::density().density();
        let request = ImageRequest::bytes(
            content_image_key("profile-preview", &shown.bytes),
            shown.bytes.to_arc(),
        )
        .max_size(
            (PANEL_WIDTH * scale).ceil() as u32,
            (PREVIEW_HEIGHT * scale).ceil() as u32,
        );
        Some(rememberAsyncImage(request).value())
    };
    let ready = !blocked && matches!(&photo, None | Some(ImageLoadState::Ready(_)));
    let close = move || vm.get().on_dismiss();
    ActionDialog(Callback::new(close), move |place| {
        let shown = shown.clone();
        let photo = photo.clone();
        let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
        Column(
            glass_modal_modifier(
                place
                    .padding(16.0)
                    .width_in(0.0, PANEL_WIDTH)
                    .test_tag("profile-preview"),
                22.0,
                palette,
            )
            .padding(16.0)
            .vertical_scroll(scroll, false),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                let public = shown.pick.visibility.is_fallback();
                let title = match (public, shown.pick.source == ProfileSource::Video) {
                    (true, true) => "Public profile video",
                    (false, true) => "Main profile video",
                    (true, false) => "Public profile photo",
                    (false, false) => "Main profile photo",
                };
                Text(
                    title,
                    Modifier::empty(),
                    text_style(18.0, FontWeight::BOLD, palette.text_primary),
                );
                if !shown.name.is_empty() {
                    TextWithOptions(
                        shown.name.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                }
                let source = shown.clone();
                let photo = photo.clone();
                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .height(PREVIEW_HEIGHT)
                        .rounded_corners(14.0)
                        .clip_to_bounds(),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || match &photo {
                        None => super::video_cover::Preview(source.clone(), frame.get(), palette),
                        Some(ImageLoadState::Ready(bitmap)) => {
                            Image(
                                BitmapPainter(bitmap.clone()),
                                Some("Selected profile photo".to_owned()),
                                Modifier::empty().fill_max_size(),
                                Alignment::CENTER,
                                ContentScale::Fit,
                                1.0,
                                None,
                            );
                        }
                        Some(ImageLoadState::Loading) => {
                            Text(
                                "Loading photo…",
                                Modifier::empty(),
                                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                            );
                        }
                        Some(ImageLoadState::Failed(_)) => {
                            Text(
                                "Could not display this photo.",
                                Modifier::empty(),
                                text_style(14.0, FontWeight::MEDIUM, palette.danger_red),
                            );
                        }
                    },
                );
                if shown.pick.source == ProfileSource::Video {
                    super::video_cover::Controls(&shown.frames, frame, palette);
                }
                Text(
                    if public {
                        "People who cannot see your main photo will see this instead. This replaces your public image."
                    } else {
                        "Your profile photo privacy rules apply."
                    },
                    Modifier::empty().test_tag("profile-audience-warning"),
                    text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                );
                let selected = shown.clone();
                PillButtonEnabled(
                    if public {
                        "Set public image".into()
                    } else {
                        "Set profile image".into()
                    },
                    palette.accent,
                    palette.text_on_accent,
                    ready,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("profile-preview-publish"),
                    move || vm.get().on_publish(&selected, frame.get_non_reactive()),
                );
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("profile-preview-cancel"),
                    close,
                );
            },
        );
    });
}
