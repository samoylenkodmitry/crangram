//! Select cameras independently and keep shared screens at the full panel width.
use std::sync::Arc;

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
    videos: Vec<ConferenceVideo>,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    if choices.is_empty() && videos.is_empty() {
        return;
    }
    let selected: Vec<_> = videos.iter().map(|video| video.source).collect();
    let mut cameras = Vec::new();
    let mut screens = Vec::new();
    for video in videos {
        let label = choices
            .iter()
            .find(|(source, _)| *source == video.source)
            .map(|(_, title)| title.to_owned())
            .unwrap_or_default();
        match video.source {
            ConferenceSource::Camera(_) => cameras.push((video, label)),
            ConferenceSource::Screen(_) => screens.push((video, label)),
        }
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
                let watching = selected.contains(&source);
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
                    true,
                    Modifier::empty()
                        .semantics(move |config| config.selected = Some(watching))
                        .test_tag(match source {
                            ConferenceSource::Camera(_) => "conference-watch-camera",
                            ConferenceSource::Screen(_) => "conference-watch-screen",
                        }),
                    move || {
                        if watching {
                            vm.get().on_unwatch_conference(visit, source);
                        } else {
                            vm.get().on_watch_conference(visit, Some(source));
                        }
                    },
                );
            }
            if !selected.is_empty() {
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
    for (video, label) in screens {
        VideoTile(
            visit,
            video,
            label,
            Modifier::empty().fill_max_width(),
            palette,
        );
    }
    if !cameras.is_empty() {
        CameraGrid(visit, cameras.into(), palette);
    }
}

#[composable]
fn CameraGrid(visit: u64, cameras: Arc<[(ConferenceVideo, String)]>, palette: CrangramPalette) {
    const GAP: f32 = 6.0;
    const MIN_TILE_WIDTH: f32 = 144.0;
    BoxWithConstraints(
        Modifier::empty()
            .fill_max_width()
            .test_tag("conference-camera-grid"),
        move |scope| {
            let available = scope.max_width().0;
            let fit = ((available + GAP) / (MIN_TILE_WIDTH + GAP)).floor() as usize;
            let columns = (cameras.len().saturating_sub(1).isqrt() + 1).min(fit.max(1));
            let width = ((available + GAP) / columns as f32 - GAP).max(0.0);
            let cameras = Arc::clone(&cameras);
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(GAP)
                    .cross_axis_spacing(GAP),
                move || {
                    for (video, label) in cameras.iter() {
                        VideoTile(
                            visit,
                            video.clone(),
                            label.clone(),
                            Modifier::empty().width(width),
                            palette,
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn VideoTile(
    visit: u64,
    video: ConferenceVideo,
    label: String,
    modifier: Modifier,
    palette: CrangramPalette,
) {
    use cranpose::prelude::{Column, ColumnSpec};
    key((visit, video.source), move || {
        let video = video.clone();
        let label = label.clone();
        Column(modifier.clone(), ColumnSpec::new(), move || {
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
            );
            VideoSurface(video.clone(), palette);
        });
    });
}

#[composable]
fn VideoSurface(video: ConferenceVideo, palette: CrangramPalette) {
    let Some(stream) = video.stream else {
        Text(
            "Waiting for video…",
            Modifier::empty(),
            text_style(13.0, FontWeight::NORMAL, palette.text_primary),
        );
        return;
    };
    let size = rememberMutableStateOf(|| None::<(u32, u32)>);
    let frames = stream.into_frames();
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
}
