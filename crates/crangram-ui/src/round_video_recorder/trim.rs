//! Edit the frozen camera timeline. The frame buffer stays intact until Send.
use std::{cell::RefCell, time::Duration};

use crangram_client::camera_capture::RoundVideoCapture;
use cranpose::prelude::{ImageBitmap, MutableState, composable, key, remember};
use cranpose_coroflow::Handle;

use crate::{
    theme::CrangramPalette,
    voice_trim_controls::{NoteTrimRow, NoteTrimSpec, TrimEdge},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Cut {
    pub(super) first: usize,
    pub(super) end: usize,
    cursor: usize,
}

impl Cut {
    pub(super) fn full(count: usize) -> Self {
        Self {
            first: 0,
            end: count,
            cursor: count.saturating_sub(1),
        }
    }

    pub(super) fn duration(self, note: &RoundVideoCapture) -> Option<Duration> {
        Some(
            note.boundary(self.end)?
                .saturating_sub(note.boundary(self.first)?),
        )
    }
}

#[composable]
pub(super) fn TrimPreview(
    captured: Handle<RefCell<RoundVideoCapture>>,
    cut: Cut,
) -> Option<ImageBitmap> {
    key(cut.cursor, move || {
        remember(move || {
            let recording = captured.get();
            let note = recording.borrow();
            let frame = note.frame(cut.cursor)?;
            ImageBitmap::from_rgba8(frame.width, frame.height, frame.rgba.clone()).ok()
        })
        .with(Clone::clone)
    })
}

#[composable]
pub(super) fn TrimControls(
    captured: Handle<RefCell<RoundVideoCapture>>,
    selection: MutableState<Option<Cut>>,
    palette: CrangramPalette,
) {
    let count = captured.get().borrow().frame_count();
    if count < 2 {
        return;
    }
    let cut = selection.get().unwrap_or_else(|| Cut::full(count));
    let step = 1.0 / count as f32;
    let spec = NoteTrimSpec {
        start: cut.first as f32 / count as f32,
        end: cut.end as f32 / count as f32,
        min_span: step,
        step,
        step_label: "by one frame",
        kind: "video note",
        tags: ("round-trim-start", "round-trim-end"),
    };
    let index = move |p: f32| (p * count as f32).round() as usize;
    let time = move |p| {
        captured
            .get()
            .borrow()
            .boundary(index(p))
            .unwrap_or_default()
    };
    NoteTrimRow(TrimEdge::Start, spec, palette, time, move |next| {
        let first = index(next).min(cut.end - 1);
        selection.set(Some(Cut {
            first,
            cursor: first,
            ..cut
        }));
    });
    NoteTrimRow(TrimEdge::End, spec, palette, time, move |next| {
        let end = index(next).clamp(cut.first + 1, count);
        selection.set(Some(Cut {
            end,
            cursor: end - 1,
            ..cut
        }));
    });
}
