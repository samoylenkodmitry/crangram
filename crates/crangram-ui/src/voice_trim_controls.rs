use crangram_client::clamp_voice_trim_range;
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

const TRIM_STEP: f32 = 0.1;

#[composable]
pub(crate) fn VoiceTrimControls(
    trim_start: f32,
    trim_end: f32,
    total_secs: u32,
    trimmed_secs: u32,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let (start, end) = clamp_voice_trim_range(trim_start, trim_end);
    let is_trimmed = start > 0.005 || end < 0.995;
    let start_pct = (start * 100.0).round() as u32;
    let end_pct = (end * 100.0).round() as u32;
    let summary = if is_trimmed {
        format!("Trimmed {start_pct}%–{end_pct}% · final {trimmed_secs}s (of {total_secs}s)")
    } else {
        format!("Trim range {start_pct}%–{end_pct}% · {trimmed_secs}s")
    };

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(10.0)
            .padding_symmetric(8.0, 6.0)
            .test_tag("voice-trim-controls"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                summary.clone(),
                Modifier::empty().test_tag("voice-trim-summary"),
                text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PillButton(
                        "Start -".to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        Modifier::empty().test_tag("voice-trim-start-minus"),
                        move || {
                            let (s, e) = clamp_voice_trim_range(start - TRIM_STEP, end);
                            vm.get().on_set_voice_recording_trim(s, e);
                        },
                    );
                    PillButton(
                        "Start +".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty().test_tag("voice-trim-start-plus"),
                        move || {
                            let (s, e) = clamp_voice_trim_range(start + TRIM_STEP, end);
                            vm.get().on_set_voice_recording_trim(s, e);
                        },
                    );
                    PillButton(
                        "End -".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty().test_tag("voice-trim-end-minus"),
                        move || {
                            let (s, e) = clamp_voice_trim_range(start, end - TRIM_STEP);
                            vm.get().on_set_voice_recording_trim(s, e);
                        },
                    );
                    PillButton(
                        "End +".to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        Modifier::empty().test_tag("voice-trim-end-plus"),
                        move || {
                            let (s, e) = clamp_voice_trim_range(start, end + TRIM_STEP);
                            vm.get().on_set_voice_recording_trim(s, e);
                        },
                    );
                    if is_trimmed {
                        PillButton(
                            "Reset".to_owned(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty().test_tag("voice-trim-reset"),
                            move || vm.get().on_set_voice_recording_trim(0.0, 1.0),
                        );
                    }
                },
            );
        },
    );
}
