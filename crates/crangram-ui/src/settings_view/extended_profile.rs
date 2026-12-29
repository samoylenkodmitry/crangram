//! Liquid Glass Settings modal for editing your own Extended Profile: birthday, personal channel,
//! saved profile music, accent/profile colors, and emoji status (`D07`).

use crangram_client::{
    ChatId, PeerColorTarget, PersonalChannelSummary, ProfileBirthday, ProfileMusicTrack,
    SelfExtendedProfileState,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, TextFieldState, VerticalAlignment, composable, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::ExtendedProfileViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButtonEnabled, StyledTextField,
        glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn ExtendedProfileDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let vm = viewModel((), move |scope| {
        ExtendedProfileViewModel::new(scope, services.get().as_ref())
    });
    LaunchedEffect((), move |_| async move {
        vm.get().on_refresh();
    });

    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let day_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let month_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let year_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let emoji_id_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let local_error = rememberMutableStateOf(|| None::<String>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let dismiss_bg = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let st = state.clone();
            let close = on_close.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("extended-profile-dialog")
                        .width_in(300.0, 470.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st_col = st.clone();
                    let close_col = close.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            let st = st_col.clone();
                            let close_hdr = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Extended Profile",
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

                            if let Some(err) = local_error.get().or_else(|| st.error.clone()) {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("extended-profile-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = st.status_message.clone() {
                                Text(
                                    msg,
                                    Modifier::empty().test_tag("extended-profile-status"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            if !st.loaded {
                                UnloadedExtendedCard(st.loading, palette, vm);
                                return;
                            }

                            BirthdayEditorCard(
                                st.birthday,
                                st.busy,
                                BirthdayFields {
                                    day: day_field,
                                    month: month_field,
                                    year: year_field,
                                },
                                local_error,
                                palette,
                                vm,
                            );

                            PersonalChannelCard(
                                st.personal_channel.clone(),
                                st.eligible_channels.clone(),
                                st.busy,
                                palette,
                                vm,
                            );

                            SavedMusicSettingsCard(st.saved_music.clone(), st.busy, palette, vm);

                            AppearanceSettingsCard(st, emoji_id_field, local_error, palette, vm);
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
fn UnloadedExtendedCard(
    loading: bool,
    palette: CrangramPalette,
    vm: Handle<ExtendedProfileViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(14.0)
            .test_tag("extended-profile-unloaded"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if loading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(18.0, 18.0),
                            palette.accent,
                            2.0,
                        );
                    }
                    Text(
                        if loading {
                            "Loading extended profile…"
                        } else {
                            "Extended profile details are not loaded yet."
                        },
                        Modifier::empty(),
                        text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            PillButtonEnabled(
                "Retry Load".to_owned(),
                palette.accent,
                palette.text_on_accent,
                !loading,
                Modifier::empty().fill_max_width(),
                move || vm.get().on_refresh(),
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct BirthdayFields {
    day: TextFieldState,
    month: TextFieldState,
    year: TextFieldState,
}

#[composable]
fn BirthdayEditorCard(
    current: Option<ProfileBirthday>,
    busy: bool,
    fields: BirthdayFields,
    local_error: cranpose::prelude::MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<ExtendedProfileViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                current.map_or_else(
                    || "Birthday (not set)".to_owned(),
                    |b| format!("Birthday: {}", b.format_label()),
                ),
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    StyledTextField(
                        fields.month,
                        InputFieldSpec::single_line("MM"),
                        Modifier::empty().weight(1.0).test_tag("ext-birthday-month"),
                        palette,
                    );
                    StyledTextField(
                        fields.day,
                        InputFieldSpec::single_line("DD"),
                        Modifier::empty().weight(1.0).test_tag("ext-birthday-day"),
                        palette,
                    );
                    StyledTextField(
                        fields.year,
                        InputFieldSpec::single_line("YYYY (opt)"),
                        Modifier::empty().weight(1.3).test_tag("ext-birthday-year"),
                        palette,
                    );
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButtonEnabled(
                        "Save Birthday".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty().weight(1.0).test_tag("ext-birthday-save"),
                        move || {
                            let Ok(month) = fields.month.text().trim().parse::<u8>() else {
                                local_error.set(Some("Enter a numeric month (1-12).".into()));
                                return;
                            };
                            let Ok(day) = fields.day.text().trim().parse::<u8>() else {
                                local_error.set(Some("Enter a numeric day (1-31).".into()));
                                return;
                            };
                            let year_raw = fields.year.text();
                            let year = if year_raw.trim().is_empty() {
                                None
                            } else {
                                match year_raw.trim().parse::<i32>() {
                                    Ok(y) => Some(y),
                                    Err(_) => {
                                        local_error.set(Some(
                                            "Enter a valid 4-digit year or leave blank.".into(),
                                        ));
                                        return;
                                    }
                                }
                            };
                            let bday = ProfileBirthday { day, month, year };
                            if let Err(reason) = bday.validate() {
                                local_error.set(Some(reason.to_owned()));
                                return;
                            }
                            local_error.set(None);
                            vm.get().on_save_birthday(Some(bday));
                        },
                    );
                    if current.is_some() {
                        PillButtonEnabled(
                            "Clear".to_owned(),
                            palette.surface_elevated,
                            palette.danger_red,
                            !busy,
                            Modifier::empty().test_tag("ext-birthday-clear"),
                            move || {
                                local_error.set(None);
                                vm.get().on_save_birthday(None);
                            },
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn PersonalChannelCard(
    current: Option<PersonalChannelSummary>,
    eligible: Vec<PersonalChannelSummary>,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<ExtendedProfileViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                current.as_ref().map_or_else(
                    || "Personal Channel (none)".to_owned(),
                    |ch| format!("Personal Channel: {}", ch.title),
                ),
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            if eligible.is_empty() {
                Text(
                    "No eligible broadcast channels found in your dialogs.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            } else {
                for ch in eligible.iter().cloned() {
                    if let ChatId::Channel(cid) = ch.chat {
                        let selected = current.as_ref().is_some_and(|c| c.chat == ch.chat);
                        PillButtonEnabled(
                            if selected {
                                format!("✓ {}", ch.title)
                            } else {
                                format!("Link {}", ch.title)
                            },
                            if selected {
                                palette.accent_soft
                            } else {
                                palette.surface_elevated
                            },
                            palette.accent_text,
                            !busy && !selected,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag(format!("ext-channel-{cid}")),
                            move || vm.get().on_save_personal_channel(Some(cid)),
                        );
                    }
                }
            }
            if current.is_some() {
                PillButtonEnabled(
                    "Remove Personal Channel".to_owned(),
                    palette.surface_elevated,
                    palette.danger_red,
                    !busy,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("ext-channel-clear"),
                    move || vm.get().on_save_personal_channel(None),
                );
            }
        },
    );
}

#[composable]
fn SavedMusicSettingsCard(
    tracks: Vec<ProfileMusicTrack>,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<ExtendedProfileViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                format!("Profile Music ({})", tracks.len()),
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            if tracks.is_empty() {
                Text(
                    "No saved profile music tracks yet.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            for track in tracks.iter().cloned() {
                let doc_id = track.doc_id;
                let access_hash = track.access_hash;
                let file_ref = track.file_reference.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            track.title.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                        );
                        let fref = file_ref.clone();
                        PillButtonEnabled(
                            "Remove".to_owned(),
                            palette.surface_elevated,
                            palette.danger_red,
                            !busy,
                            Modifier::empty().test_tag(format!("ext-music-remove-{doc_id}")),
                            move || vm.get().on_remove_music(doc_id, access_hash, fref.clone()),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn AppearanceSettingsCard(
    state: SelfExtendedProfileState,
    emoji_id_field: TextFieldState,
    local_error: cranpose::prelude::MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<ExtendedProfileViewModel>,
) {
    let busy = state.busy;
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Colors & Emoji Status",
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for color_id in 0..=6 {
                        PillButtonEnabled(
                            format!("Accent #{color_id}"),
                            palette.surface_elevated,
                            palette.accent_text,
                            !busy,
                            Modifier::empty().test_tag(format!("ext-name-color-{color_id}")),
                            move || {
                                vm.get()
                                    .on_save_color(PeerColorTarget::Name, Some(color_id), None);
                            },
                        );
                    }
                    PillButtonEnabled(
                        "Reset Profile Color".to_owned(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        !busy,
                        Modifier::empty().test_tag("ext-profile-color-reset"),
                        move || vm.get().on_save_color(PeerColorTarget::Profile, None, None),
                    );
                },
            );
            StyledTextField(
                emoji_id_field,
                InputFieldSpec::single_line("Custom emoji document ID (optional)"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("ext-emoji-status-input"),
                palette,
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButtonEnabled(
                        "Set Emoji Status".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("ext-emoji-status-save"),
                        move || {
                            let raw = emoji_id_field.text();
                            let Ok(doc_id) = raw.trim().parse::<i64>() else {
                                local_error.set(Some("Enter a numeric custom emoji ID.".into()));
                                return;
                            };
                            local_error.set(None);
                            vm.get().on_save_emoji_status(Some(doc_id));
                        },
                    );
                    PillButtonEnabled(
                        "Clear Status".to_owned(),
                        palette.surface_elevated,
                        palette.danger_red,
                        !busy,
                        Modifier::empty().test_tag("ext-emoji-status-clear"),
                        move || {
                            local_error.set(None);
                            vm.get().on_save_emoji_status(None);
                        },
                    );
                },
            );
        },
    );
}
