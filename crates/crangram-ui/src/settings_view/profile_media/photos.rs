//! A public image reaches people excluded from the main profile photo.
use crangram_client::{ProfilePhotoEntry, ProfilePhotoVisibility};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, MutableState, Row, RowSpec, Text,
        VerticalAlignment, composable, key,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ProfileMediaViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Avatar, AvatarSpec, PillButtonEnabled, format_date_divider},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    Photo,
    Video,
    Publish(i64),
    Delete(i64),
    RemovePublic(i64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    Public { shared: bool },
    History { shared: bool },
}

type Pending = MutableState<Option<Change>>;

#[composable]
pub(super) fn UploadControls(
    visibility: ProfilePhotoVisibility,
    pending: Pending,
    blocked: bool,
    palette: CrangramPalette,
    vm: Handle<ProfileMediaViewModel>,
) {
    if let Some(change @ (Change::Photo | Change::Video)) = pending.get() {
        ConfirmChange(change, false, pending, palette, vm);
        return;
    }
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(6.0),
        move || {
            for (video, label, tag) in [
                (false, "Upload Photo", "profile-upload-photo"),
                (true, "Upload Video", "profile-upload-video"),
            ] {
                PillButtonEnabled(
                    label.to_owned(),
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
                    !blocked,
                    Modifier::empty().test_tag(tag),
                    move || {
                        if visibility.is_fallback() {
                            pending.set(Some(if video { Change::Video } else { Change::Photo }));
                        } else if video {
                            vm.get().on_pick_profile_video(visibility);
                        } else {
                            vm.get().on_pick_profile_photo(visibility);
                        }
                    },
                );
            }
        },
    );
}

#[composable]
pub(super) fn PhotoCard(
    entry: &ProfilePhotoEntry,
    slot: Slot,
    pending: Pending,
    blocked: bool,
    palette: CrangramPalette,
    vm: Handle<ProfileMediaViewModel>,
) {
    let public = matches!(slot, Slot::Public { .. });
    let shared = match slot {
        Slot::Public { shared } | Slot::History { shared } => shared,
    };
    let id = entry.id;
    let video = entry.is_video;
    let active = entry.is_active;
    let thumb = entry.thumb_bytes.clone();
    let uploaded = format_date_divider(entry.date, cranpose_services::unix_time_secs() as i64);
    let title = match (public, active, video) {
        (true, _, true) => "Public profile video",
        (true, _, false) => "Public profile photo",
        (false, true, true) => "Active Profile Video",
        (false, true, false) => "Active Profile Photo",
        (false, false, true) => "Profile Video",
        (false, false, false) => "Profile Photo",
    };
    key((public, id), move || {
        let thumb = thumb.clone();
        let uploaded = uploaded.clone();
        let tag = if public {
            "profile-public-photo".to_owned()
        } else {
            format!("profile-photo-card-{id}")
        };
        Column(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface_elevated)
                .rounded_corners(12.0)
                .padding(10.0)
                .test_tag(tag),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                let thumb = thumb.clone();
                let uploaded = uploaded.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Avatar(
                            title.to_owned(),
                            AvatarSpec {
                                color_index: (id.unsigned_abs() % 8) as u8,
                                size: 42.0,
                                online: false,
                                is_secret: false,
                                ring_color: palette.surface_elevated,
                                cache_key: Some(format!("profile-history-{id}")),
                                image_bytes: thumb.clone(),
                            },
                            palette,
                        );
                        let date = uploaded.clone();
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new(),
                            move || {
                                Text(
                                    title,
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                );
                                Text(
                                    date.clone(),
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                                );
                            },
                        );
                    },
                );
                let remove = if public {
                    Change::RemovePublic(id)
                } else {
                    Change::Delete(id)
                };
                if let Some(change) = pending.get().filter(|choice| {
                    *choice == remove || (!public && *choice == Change::Publish(id))
                }) {
                    ConfirmChange(change, shared, pending, palette, vm);
                } else {
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            if !public && !active {
                                PillButtonEnabled(
                                    "Set Main".to_owned(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    !blocked,
                                    Modifier::empty()
                                        .test_tag(format!("profile-photo-set-main-{id}")),
                                    move || {
                                        vm.get()
                                            .on_set_active_photo(id, ProfilePhotoVisibility::Main)
                                    },
                                );
                            }
                            if !public && !shared {
                                PillButtonEnabled(
                                    "Set public".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    !blocked,
                                    Modifier::empty()
                                        .test_tag(format!("profile-photo-set-fallback-{id}")),
                                    move || pending.set(Some(Change::Publish(id))),
                                );
                            }
                            let (label, tag) = if public {
                                ("Remove public photo", "profile-public-remove".to_owned())
                            } else {
                                ("Delete", format!("profile-photo-delete-{id}"))
                            };
                            PillButtonEnabled(
                                label.to_owned(),
                                palette.surface,
                                palette.danger_red,
                                !blocked,
                                Modifier::empty().test_tag(tag),
                                move || pending.set(Some(remove)),
                            );
                        },
                    );
                }
            },
        );
    });
}

#[composable]
fn ConfirmChange(
    change: Change,
    shared: bool,
    pending: Pending,
    palette: CrangramPalette,
    vm: Handle<ProfileMediaViewModel>,
) {
    let (prompt, label) = match change {
        Change::Photo => (
            "People who cannot see your main photo will see the photo you choose next.",
            "Choose public photo",
        ),
        Change::Video => (
            "People who cannot see your main photo will see the video you choose next.",
            "Choose public video",
        ),
        Change::Publish(_) => (
            "People who cannot see your main photo will see this image. This replaces your public photo.",
            "Set public photo",
        ),
        Change::RemovePublic(_) | Change::Delete(_) if shared => (
            "This image is also in your main photo history. Deletion affects both places.",
            "Delete from both",
        ),
        Change::RemovePublic(_) => (
            "Remove this public photo from your profile?",
            "Confirm removal",
        ),
        Change::Delete(_) => ("Delete this profile photo?", "Confirm Delete"),
    };
    let deleting = matches!(change, Change::Delete(_) | Change::RemovePublic(_));
    Text(
        prompt,
        Modifier::empty().test_tag("profile-audience-warning"),
        text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
    );
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(6.0),
        move || {
            PillButtonEnabled(
                "Cancel".to_owned(),
                palette.surface,
                palette.text_secondary,
                true,
                Modifier::empty().test_tag("profile-photo-cancel"),
                move || pending.set(None),
            );
            PillButtonEnabled(
                label.to_owned(),
                palette.surface,
                if deleting {
                    palette.danger_red
                } else {
                    palette.accent_text
                },
                true,
                Modifier::empty().test_tag("profile-photo-confirm"),
                move || {
                    if pending.get() != Some(change) {
                        return;
                    }
                    pending.set(None);
                    let visibility = ProfilePhotoVisibility::PublicFallback;
                    match change {
                        Change::Photo => vm.get().on_pick_profile_photo(visibility),
                        Change::Video => vm.get().on_pick_profile_video(visibility),
                        Change::Publish(id) => vm.get().on_set_active_photo(id, visibility),
                        Change::RemovePublic(id) | Change::Delete(id) => {
                            vm.get().on_delete_photo(id)
                        }
                    }
                },
            );
        },
    );
}
