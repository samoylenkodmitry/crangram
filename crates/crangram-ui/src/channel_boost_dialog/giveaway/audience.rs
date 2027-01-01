//! Optional giveaway rules belong to the current, revision-keyed setup screen.
use crangram_client::{COUNTRIES, GiveawayChannel, GiveawayOptions, GiveawayTerms};
use cranpose::{MutableState, prelude::*};

use super::{Note, channels};
use crate::{
    country_picker::CountryPicker,
    payment_receipt::InvoiceDialog,
    theme::CrangramPalette,
    widgets::{Callback, InputFieldSpec, PillButton, StyledTextField},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Draft {
    pub(super) countries: MutableState<Vec<String>>,
    pub(super) channels: MutableState<Vec<GiveawayChannel>>,
    pub(super) description: TextFieldState,
}

#[composable]
pub(super) fn Fields(options: &GiveawayOptions, palette: CrangramPalette) -> Draft {
    let draft = remember(|| Draft {
        countries: mutableStateOf(Vec::new()),
        channels: mutableStateOf(Vec::new()),
        description: TextFieldState::new(""),
    })
    .with(|state| *state);
    let editing = rememberMutableStateOf(|| false);
    PillButton(
        "Eligibility and extra prize".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("giveaway-options"),
        move || editing.set(true),
    );
    if editing.get() {
        let options = options.clone();
        InvoiceDialog(
            "giveaway-options-panel",
            palette,
            Callback::new(move || editing.set(false)),
            move || {
                Countries(draft.countries, options.countries, palette);
                channels::Required(draft.channels, &options, palette);
                StyledTextField(
                    draft.description,
                    InputFieldSpec::single_line("Additional prize (optional)"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("giveaway-prize"),
                    palette,
                );
                Note("You must deliver any extra prize yourself.".into(), palette);
                PillButton(
                    "Done".into(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("giveaway-options-done"),
                    move || editing.set(false),
                );
            },
        );
    }
    draft
}

fn name(code: &str) -> &str {
    COUNTRIES
        .iter()
        .find(|c| c.iso == code)
        .map_or(code, |c| c.name)
}

#[composable]
fn Countries(selected: MutableState<Vec<String>>, limit: u32, palette: CrangramPalette) {
    let choosing = rememberMutableStateOf(|| false);
    let codes = selected.get();
    if codes.is_empty() {
        Note("All countries".into(), palette);
    } else {
        Note("Eligible countries".into(), palette);
    }
    for code in &codes {
        let entry = code.clone();
        PillButton(
            format!("Remove {}", name(code)),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("giveaway-country-{code}")),
            move || {
                let mut countries = selected.get();
                countries.retain(|s| s != &entry);
                selected.set(countries);
            },
        );
    }
    if codes.len() < limit as usize {
        PillButton(
            "Add country".into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("giveaway-add-country"),
            move || choosing.set(true),
        );
    }
    if choosing.get() {
        CountryPicker(
            palette,
            move |country| {
                let mut countries = selected.get();
                if countries.len() < limit as usize
                    && countries.iter().all(|code| code != country.iso)
                {
                    countries.push(country.iso.into());
                    selected.set(countries);
                }
                choosing.set(false);
            },
            move || choosing.set(false),
        );
    }
}

#[composable]
pub(super) fn Summary(terms: &GiveawayTerms, palette: CrangramPalette) {
    if terms.countries.is_empty() {
        Note("All countries".into(), palette);
    } else {
        let names = terms
            .countries
            .iter()
            .map(|code| name(code))
            .collect::<Vec<_>>()
            .join(", ");
        Note(format!("Eligible countries · {names}"), palette);
    }
    channels::Summary(&terms.channels, palette);
    if let Some(text) = &terms.prize_description {
        Note(format!("Extra prize from you · {text}"), palette);
    }
}
