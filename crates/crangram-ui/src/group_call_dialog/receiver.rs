//! Pick one advertised remote camera or presentation for the current visit.
use crangram_client::{ChatId, ConferenceSource, ConferenceVideo, GroupCallParticipantView};
use cranpose::{
    prelude::{
        BoxWithConstraints, BoxWithConstraintsScope, ContentScale, Modifier, Text, composable, key,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    call_view::RemoteCallSurface,
    presentation::GroupCallViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButtonEnabled,
};

pub(super) fn choices(people: &[GroupCallParticipantView]) -> Vec<(ConferenceSource, String)> {
    let mut sources = Vec::new();
    for p in people {
        if p.is_self || !matches!(p.peer, ChatId::User(user) if user > 0) {
            continue;
        }
        if p.camera_endpoint.is_some() {
            sources.push((
                ConferenceSource::Camera(p.peer),
                format!("{} · Camera", p.display_name),
            ));
        }
        if p.presentation_endpoint.is_some() {
            sources.push((
                ConferenceSource::Screen(p.peer),
                format!("{} · Screen", p.display_name),
            ));
        }
    }
    sources
}

#[composable]
pub(super) fn ParticipantVideo(
    choices: Vec<(ConferenceSource, String)>,
    visit: u64,
    video: Option<ConferenceVideo>,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let selected = video.as_ref().map(|v| v.source);
    if choices.is_empty() && selected.is_none() {
        return;
    }
    Text(
        "Watch video",
        Modifier::empty(),
        text_style(13.0, FontWeight::BOLD, palette.text_primary),
    );
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for (source, label) in &choices {
                let source = *source;
                let watching = Some(source) == selected;
                PillButtonEnabled(
                    label.clone(),
                    if watching {
                        palette.accent
                    } else {
                        palette.surface_elevated
                    },
                    if watching {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    },
                    !watching,
                    Modifier::empty().test_tag(match source {
                        ConferenceSource::Camera(_) => "conference-watch-camera",
                        ConferenceSource::Screen(_) => "conference-watch-screen",
                    }),
                    move || vm.get().on_watch_conference(visit, Some(source)),
                );
            }
            if selected.is_some() {
                PillButtonEnabled(
                    "Stop watching".to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    true,
                    Modifier::empty().test_tag("conference-stop-watching"),
                    move || vm.get().on_watch_conference(visit, None),
                );
            }
        },
    );
    let Some(video) = video else {
        return;
    };
    let Some(stream) = video.stream else {
        Text(
            "Waiting for video…",
            Modifier::empty(),
            text_style(13.0, FontWeight::NORMAL, palette.text_primary),
        );
        return;
    };
    key((visit, video.source), move || {
        let size = rememberMutableStateOf(|| None::<(u32, u32)>);
        let frames = stream.frames();
        BoxWithConstraints(Modifier::empty().fill_max_width(), move |scope| {
            let width = scope.max_width().0;
            let height = size
                .get()
                .filter(|&(w, h)| w > 0 && h > 0)
                .map_or(width, |(w, h)| width * h as f32 / w as f32);
            let frames = frames.clone();
            cranpose::prelude::Box(
                Modifier::empty()
                    .fill_max_width()
                    .height(height)
                    .clip_to_bounds()
                    .test_tag("conference-remote-video"),
                cranpose::prelude::BoxSpec::new(),
                move || RemoteCallSurface(frames.clone(), ContentScale::Fit, size),
            );
        });
    });
}
