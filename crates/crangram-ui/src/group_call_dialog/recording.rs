//! The controls belong to this room and the recording visible when opened.
use crangram_client::{GroupCallRecordAction, GroupCallRef, VideoOrientation};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Text, TextFieldState, composable,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::GroupCallViewModel,
    switch_row::ChoiceRow,
    tab_lens::Segment,
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButtonEnabled, StyledTextField},
};

#[composable]
pub(super) fn Controls(
    call: GroupCallRef,
    started: Option<i32>,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let expanded = rememberMutableStateOf(|| false);
    if !expanded.get() {
        PillButtonEnabled(
            if started.is_some() {
                "Stop recording…"
            } else {
                "Record…"
            }
            .into(),
            palette.surface_elevated,
            if started.is_some() {
                palette.danger_red
            } else {
                palette.accent_text
            },
            !busy,
            Modifier::empty().test_tag("group-call-record-toggle"),
            move || expanded.set(true),
        );
        return;
    }
    let name = remember(|| TextFieldState::new("")).with(|field| *field);
    let video = rememberMutableStateOf(|| None::<VideoOrientation>);
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("group-call-record-options"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                if started.is_some() {
                    "Stop this recording? The room will stay open."
                } else {
                    "Telegram sends the recording to Saved Messages."
                },
                Modifier::empty(),
                text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
            );
            if started.is_none() {
                StyledTextField(
                    name,
                    InputFieldSpec::single_line("Recording title (optional)"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("group-call-record-title"),
                    palette,
                );
                ChoiceRow(
                    vec![
                        (
                            false,
                            Segment::tagged("Audio only", "group-call-record-audio"),
                        ),
                        (
                            true,
                            Segment::tagged("Video and audio", "group-call-record-video"),
                        ),
                    ],
                    video.get().is_some(),
                    palette,
                    move |selected| {
                        video.set(if selected {
                            Some(
                                video
                                    .get_non_reactive()
                                    .unwrap_or(VideoOrientation::Landscape),
                            )
                        } else {
                            None
                        })
                    },
                );
                if let Some(orientation) = video.get() {
                    ChoiceRow(
                        vec![
                            (
                                VideoOrientation::Landscape,
                                Segment::tagged("Landscape", "group-call-record-landscape"),
                            ),
                            (
                                VideoOrientation::Portrait,
                                Segment::tagged("Portrait", "group-call-record-portrait"),
                            ),
                        ],
                        orientation,
                        palette,
                        move |choice| video.set(Some(choice)),
                    );
                }
            }
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButtonEnabled(
                        if started.is_some() {
                            "Stop recording"
                        } else {
                            "Start recording"
                        }
                        .into(),
                        if started.is_some() {
                            palette.danger_red
                        } else {
                            palette.accent
                        },
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty().test_tag("group-call-record-confirm"),
                        move || {
                            let action = if started.is_some() {
                                GroupCallRecordAction::Stop
                            } else {
                                let title = name.text().trim().to_owned();
                                let title = (!title.is_empty()).then_some(title);
                                match video.get_non_reactive() {
                                    None => GroupCallRecordAction::StartAudio { title },
                                    Some(orientation) => {
                                        GroupCallRecordAction::StartVideo { title, orientation }
                                    }
                                }
                            };
                            vm.get().on_toggle_record(call, started, action);
                        },
                    );
                    PillButtonEnabled(
                        "Cancel".into(),
                        palette.surface_elevated,
                        palette.text_primary,
                        !busy,
                        Modifier::empty().test_tag("group-call-record-cancel"),
                        move || expanded.set(false),
                    );
                },
            );
        },
    );
}
