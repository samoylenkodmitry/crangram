//! A shared editor for finite Telegram mutes.
use crangram_client::MuteInterval;
use cranpose::{
    prelude::{
        Column, ColumnSpec, ImeAction, KeyboardOptions, KeyboardType, LinearArrangement, Modifier,
        Text, TextFieldState, composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};

use crate::{
    list_actions::QuickMenu,
    tab_lens::{Segment, SegmentedChoice},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField},
};

#[composable]
pub(crate) fn CustomMute(
    prefix: &'static str,
    palette: CrangramPalette,
    enabled: bool,
    on_confirm: impl Fn(MuteInterval) + Clone + 'static,
) {
    let editing = rememberMutableStateOf(|| false);
    PillButtonEnabled(
        "Custom duration".into(),
        palette.surface_elevated,
        palette.accent_text,
        enabled,
        Modifier::empty()
            .fill_max_width()
            .test_tag(format!("{prefix}-custom")),
        move || editing.set(true),
    );
    if !editing.get() {
        return;
    }
    let field = remember(|| TextFieldState::new("")).with(|state| *state);
    let unit = rememberMutableStateOf(|| 0usize);
    let cancel = Callback::new(move || editing.set(false));
    QuickMenu("Mute for".into(), palette, cancel.clone(), move || {
        let cancel = cancel.clone();
        let on_confirm = on_confirm.clone();
        Column(
            Modifier::empty().fill_max_width().padding(6.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
            move || {
                const UNITS: [(&str, u32); 3] = [("Minutes", 1), ("Hours", 60), ("Days", 24 * 60)];
                let index = unit.get();
                let (label, scale) = UNITS[index];
                StyledTextField(
                    field,
                    InputFieldSpec::single_line(label).with_keyboard(KeyboardOptions {
                        keyboard_type: KeyboardType::Number,
                        ime_action: ImeAction::Done,
                        auto_correct: false,
                        ..KeyboardOptions::default()
                    }),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("{prefix}-amount")),
                    palette,
                );
                SegmentedChoice(
                    UNITS
                        .iter()
                        .map(|(name, _)| {
                            Segment::tagged(*name, format!("{prefix}-{}", name.to_lowercase()))
                        })
                        .collect(),
                    Some(index),
                    palette,
                    move |next| unit.set(next),
                );
                let text = field.text();
                let digits = text.trim();
                let count = digits.parse::<u32>().ok().filter(|&v| v > 0);
                let duration = count
                    .and_then(|v| v.checked_mul(scale))
                    .and_then(MuteInterval::from_minutes);
                if duration.is_none() && !digits.is_empty() {
                    Text(
                        if count.is_some() {
                            "Choose a shorter duration."
                        } else {
                            "Enter a positive whole number."
                        },
                        Modifier::empty().test_tag(format!("{prefix}-error")),
                        text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                    );
                }
                let confirm = on_confirm.clone();
                let caption = match (count, duration) {
                    (Some(value), Some(_)) => {
                        let name = if value == 1 {
                            label.trim_end_matches('s')
                        } else {
                            label
                        };
                        format!("Mute for {value} {}", name.to_lowercase())
                    }
                    _ => "Mute".into(),
                };
                PillButtonEnabled(
                    caption,
                    palette.accent,
                    palette.text_on_accent,
                    enabled && duration.is_some(),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("{prefix}-confirm")),
                    move || {
                        if enabled
                            && editing.get()
                            && let Some(value) = duration
                        {
                            editing.set(false);
                            confirm(value);
                        }
                    },
                );
                let close = cancel.clone();
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("{prefix}-cancel")),
                    move || close.call(),
                );
            },
        );
    });
}
