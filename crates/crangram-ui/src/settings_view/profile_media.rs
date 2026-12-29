//! Liquid Glass sheet for account usernames and profile photo/video history (`D06`).

use crangram_client::{
    ProfilePhotoEntry, ProfilePhotoVisibility, ProfileUsernameCheckState, PublicUsername,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment,
        composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{AppMessages, ProfileMediaViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, ConfirmActionRow, CrangramVerticalScrollbar, InputFieldSpec,
        PillButton, PillButtonEnabled, StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, PartialEq, Eq)]
struct PhotoHistoryViewData {
    photos: Vec<ProfilePhotoEntry>,
    loading: bool,
    has_more: bool,
    busy: bool,
}

#[composable]
pub(crate) fn ProfileMediaDialog(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    initial_username: Option<String>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let vm = viewModel((), move |scope| {
        ProfileMediaViewModel::new(scope, services.get().as_ref(), messages.get())
    });
    LaunchedEffect((), move |_| async move {
        vm.get().on_refresh_photos();
    });

    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let username_field =
        remember(|| TextFieldState::new(initial_username.unwrap_or_default())).with(|s| *s);
    let upload_visibility = rememberMutableStateOf(|| ProfilePhotoVisibility::Main);
    let confirm_delete_id = rememberMutableStateOf(|| None::<i64>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let dismiss_bg = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let view_state = state.clone();
            let close = on_close.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("profile-media-dialog")
                        .width_in(300.0, 460.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st = view_state.clone();
                    let close_col = close.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            let st = st.clone();
                            let close_hdr = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Usernames & Profile Media",
                                        Modifier::empty(),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let c = close_hdr.clone();
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || c.call(),
                                    );
                                },
                            );

                            if let Some(err) = st.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("profile-media-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = st.status_message.clone() {
                                Text(
                                    msg,
                                    Modifier::empty().test_tag("profile-media-status"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            UsernameSection(
                                username_field,
                                st.username_check.clone(),
                                st.usernames.clone(),
                                st.username_busy,
                                palette,
                                vm,
                            );

                            PhotoHistorySection(
                                PhotoHistoryViewData {
                                    photos: st.photos.clone(),
                                    loading: st.photos_loading,
                                    has_more: st.photos_has_more,
                                    busy: st.photo_busy,
                                },
                                upload_visibility,
                                confirm_delete_id,
                                palette,
                                vm,
                            );
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn UsernameSection(
    username_field: TextFieldState,
    check_state: ProfileUsernameCheckState,
    usernames: Vec<PublicUsername>,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<ProfileMediaViewModel>,
) {
    let draft = username_field.text();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Account Username",
                Modifier::empty(),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
            );
            StyledTextField(
                username_field,
                InputFieldSpec::single_line("username (leave blank to clear)"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("profile-username-input"),
                palette,
            );
            let check_draft = draft.clone();
            let save_draft = draft.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let cd = check_draft.clone();
                    let sd = save_draft.clone();
                    PillButtonEnabled(
                        "Check".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !busy && !cd.trim().is_empty(),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("profile-username-check"),
                        move || vm.get().on_check_username(cd.clone()),
                    );
                    PillButtonEnabled(
                        if busy { "Saving…" } else { "Save Username" }.to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("profile-username-save"),
                        move || vm.get().on_update_username(sd.clone()),
                    );
                },
            );

            match &check_state {
                ProfileUsernameCheckState::Idle => {}
                ProfileUsernameCheckState::Checking { username } => {
                    Text(
                        format!("Checking @{username}…"),
                        Modifier::empty().test_tag("profile-username-status"),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                    );
                }
                ProfileUsernameCheckState::Available { username } => {
                    Text(
                        format!("@{username} is available"),
                        Modifier::empty().test_tag("profile-username-status"),
                        text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                    );
                }
                ProfileUsernameCheckState::Unavailable { username, reason } => {
                    let label = if username.is_empty() {
                        reason.clone()
                    } else {
                        format!("@{username}: {reason}")
                    };
                    Text(
                        label,
                        Modifier::empty().test_tag("profile-username-status"),
                        text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                    );
                }
            }

            if !usernames.is_empty() {
                Text(
                    "Public Usernames",
                    Modifier::empty(),
                    text_style(13.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                );
                let total = usernames.len();
                let all_names: Vec<String> = usernames.iter().map(|u| u.username.clone()).collect();
                for (idx, item) in usernames.iter().cloned().enumerate() {
                    let uname = item.username.clone();
                    let active = item.active;
                    let editable = item.editable;
                    let names_up = all_names.clone();
                    let names_down = all_names.clone();
                    key(uname.clone(), move || {
                        let name_label = uname.clone();
                        let name_toggle = uname.clone();
                        let order_up = names_up.clone();
                        let order_down = names_down.clone();
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .background(palette.surface_elevated)
                                .rounded_corners(10.0)
                                .padding_symmetric(10.0, 6.0)
                                .test_tag(format!("profile-public-username-{name_label}")),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                let label = if editable {
                                    format!("@{name_label} · Primary")
                                } else {
                                    format!("@{name_label}")
                                };
                                TextWithOptions(
                                    label,
                                    Modifier::empty().weight(1.0),
                                    text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                                    single_line_options(),
                                );
                                if idx > 0 {
                                    let mut swapped = order_up.clone();
                                    swapped.swap(idx - 1, idx);
                                    PillButtonEnabled(
                                        "↑".to_owned(),
                                        palette.surface,
                                        palette.text_secondary,
                                        !busy,
                                        Modifier::empty()
                                            .test_tag(format!("profile-username-up-{name_label}")),
                                        move || vm.get().on_reorder_usernames(swapped.clone()),
                                    );
                                }
                                if idx + 1 < total {
                                    let mut swapped = order_down.clone();
                                    swapped.swap(idx, idx + 1);
                                    PillButtonEnabled(
                                        "↓".to_owned(),
                                        palette.surface,
                                        palette.text_secondary,
                                        !busy,
                                        Modifier::empty().test_tag(format!(
                                            "profile-username-down-{name_label}"
                                        )),
                                        move || vm.get().on_reorder_usernames(swapped.clone()),
                                    );
                                }
                                let toggle_name = name_toggle.clone();
                                PillButtonEnabled(
                                    if active { "Active" } else { "Hidden" }.to_owned(),
                                    if active {
                                        palette.accent
                                    } else {
                                        palette.surface
                                    },
                                    if active {
                                        palette.text_on_accent
                                    } else {
                                        palette.text_secondary
                                    },
                                    !busy,
                                    Modifier::empty()
                                        .test_tag(format!("profile-username-toggle-{name_label}")),
                                    move || {
                                        if active {
                                            vm.get()
                                                .on_deactivate_public_username(toggle_name.clone());
                                        } else {
                                            vm.get()
                                                .on_activate_public_username(toggle_name.clone());
                                        }
                                    },
                                );
                            },
                        );
                    });
                }
            }
        },
    );
}

#[composable]
fn PhotoHistorySection(
    data: PhotoHistoryViewData,
    upload_visibility: cranpose::prelude::MutableState<ProfilePhotoVisibility>,
    confirm_delete_id: cranpose::prelude::MutableState<Option<i64>>,
    palette: CrangramPalette,
    vm: Handle<ProfileMediaViewModel>,
) {
    let PhotoHistoryViewData {
        photos,
        loading,
        has_more,
        busy,
    } = data;
    let selected_vis = upload_visibility.get();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Profile Photos & Videos",
                        Modifier::empty(),
                        text_style(14.0, FontWeight::BOLD, palette.text_primary),
                    );
                    PillButtonEnabled(
                        "Refresh".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !loading,
                        Modifier::empty().test_tag("profile-photos-refresh"),
                        move || vm.get().on_refresh_photos(),
                    );
                },
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    for vis in [
                        ProfilePhotoVisibility::Main,
                        ProfilePhotoVisibility::PublicFallback,
                    ] {
                        let active = selected_vis == vis;
                        let tag = match vis {
                            ProfilePhotoVisibility::Main => "profile-vis-main",
                            ProfilePhotoVisibility::PublicFallback => "profile-vis-fallback",
                        };
                        PillButton(
                            vis.label().to_owned(),
                            if active {
                                palette.accent
                            } else {
                                palette.surface_elevated
                            },
                            if active {
                                palette.text_on_accent
                            } else {
                                palette.text_secondary
                            },
                            Modifier::empty().weight(1.0).test_tag(tag),
                            move || upload_visibility.set(vis),
                        );
                    }
                },
            );

            Text(
                match selected_vis {
                    ProfilePhotoVisibility::Main => {
                        "Main photo follows your Profile Photo privacy rules."
                    }
                    ProfilePhotoVisibility::PublicFallback => {
                        "Public fallback photo is shown to people restricted from your main photo."
                    }
                },
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PillButtonEnabled(
                        "Upload Photo".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("profile-upload-photo"),
                        move || vm.get().on_pick_profile_photo(selected_vis),
                    );
                    PillButtonEnabled(
                        "Upload Video".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !busy,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("profile-upload-video"),
                        move || vm.get().on_pick_profile_video(selected_vis),
                    );
                },
            );

            if loading && photos.is_empty() {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .padding_symmetric(0.0, 8.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(18.0, 18.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            "Loading profile photo history…",
                            Modifier::empty(),
                            text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                        );
                    },
                );
            } else if photos.is_empty() {
                Text(
                    "No profile photos yet.",
                    Modifier::empty().test_tag("profile-photos-empty"),
                    text_style(12.5, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                for entry in photos.iter().cloned() {
                    let photo_id = entry.id;
                    let is_active = entry.is_active;
                    let is_video = entry.is_video;
                    let thumb = entry.thumb_bytes;
                    let confirming = confirm_delete_id.get() == Some(photo_id);
                    key(photo_id, move || {
                        let thumb_row = thumb.clone();
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .background(palette.surface_elevated)
                                .rounded_corners(12.0)
                                .padding(10.0)
                                .test_tag(format!("profile-photo-card-{photo_id}")),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                            move || {
                                let thumb_av = thumb_row.clone();
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        Avatar(
                                            if is_video { "VID" } else { "PIC" }.to_owned(),
                                            AvatarSpec {
                                                color_index: (photo_id.unsigned_abs() % 8) as u8,
                                                size: 42.0,
                                                online: is_active,
                                                is_secret: false,
                                                ring_color: palette.surface_elevated,
                                                cache_key: Some(format!(
                                                    "profile-history-{photo_id}"
                                                )),
                                                image_bytes: thumb_av.clone(),
                                            },
                                            palette,
                                        );
                                        let title = match (is_active, is_video) {
                                            (true, true) => "Active Profile Video",
                                            (true, false) => "Active Profile Photo",
                                            (false, true) => "Profile Video",
                                            (false, false) => "Profile Photo",
                                        };
                                        Column(
                                            Modifier::empty().weight(1.0),
                                            ColumnSpec::new().vertical_arrangement(
                                                LinearArrangement::SpacedBy(2.0),
                                            ),
                                            move || {
                                                Text(
                                                    title,
                                                    Modifier::empty(),
                                                    text_style(
                                                        13.0,
                                                        FontWeight::SEMI_BOLD,
                                                        palette.text_primary,
                                                    ),
                                                );
                                                Text(
                                                    format!("Photo #{photo_id}"),
                                                    Modifier::empty(),
                                                    text_style(
                                                        11.5,
                                                        FontWeight::NORMAL,
                                                        palette.text_secondary,
                                                    ),
                                                );
                                            },
                                        );
                                    },
                                );
                                if confirming {
                                    ConfirmActionRow(
                                        "Delete this profile photo?",
                                        "Confirm Delete",
                                        palette,
                                        move || {
                                            vm.get().on_delete_photo(photo_id);
                                            confirm_delete_id.set(None);
                                        },
                                        move || confirm_delete_id.set(None),
                                    );
                                } else {
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                6.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            if !is_active {
                                                PillButtonEnabled(
                                                    "Set Main".to_owned(),
                                                    palette.accent,
                                                    palette.text_on_accent,
                                                    !busy,
                                                    Modifier::empty().test_tag(format!(
                                                        "profile-photo-set-main-{photo_id}"
                                                    )),
                                                    move || {
                                                        vm.get().on_set_active_photo(
                                                            photo_id,
                                                            ProfilePhotoVisibility::Main,
                                                        );
                                                    },
                                                );
                                            }
                                            PillButtonEnabled(
                                                "Fallback".to_owned(),
                                                palette.surface,
                                                palette.accent_text,
                                                !busy,
                                                Modifier::empty().test_tag(format!(
                                                    "profile-photo-set-fallback-{photo_id}"
                                                )),
                                                move || {
                                                    vm.get().on_set_active_photo(
                                                        photo_id,
                                                        ProfilePhotoVisibility::PublicFallback,
                                                    );
                                                },
                                            );
                                            PillButtonEnabled(
                                                "Delete".to_owned(),
                                                palette.surface,
                                                palette.danger_red,
                                                !busy,
                                                Modifier::empty().test_tag(format!(
                                                    "profile-photo-delete-{photo_id}"
                                                )),
                                                move || confirm_delete_id.set(Some(photo_id)),
                                            );
                                        },
                                    );
                                }
                            },
                        );
                    });
                }
                if has_more {
                    PillButtonEnabled(
                        if loading {
                            "Loading…"
                        } else {
                            "Load Older Photos"
                        }
                        .to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !loading,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("profile-photos-more"),
                        move || vm.get().on_load_more_photos(),
                    );
                }
            }
        },
    );
}
