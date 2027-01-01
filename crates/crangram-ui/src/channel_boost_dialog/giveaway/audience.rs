//! Optional giveaway rules belong to the current, revision-keyed setup screen.
use crangram_client::{COUNTRIES, GiveawayChannel, GiveawayOptions, GiveawayTerms};
use cranpose::{MutableState, prelude::*};

use super::Note;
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
    let draft = Draft {
        countries: rememberMutableStateOf(Vec::new),
        channels: rememberMutableStateOf(Vec::new),
        description: remember(|| TextFieldState::new("")).with(|field| *field),
    };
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
                Channels(draft.channels, &options.channels, palette);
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
fn Channels(
    selected: MutableState<Vec<GiveawayChannel>>,
    choices: &[GiveawayChannel],
    palette: CrangramPalette,
) {
    let choosing = rememberMutableStateOf(|| false);
    let current = selected.get();
    for channel in &current {
        let id = channel.id;
        PillButton(
            format!("Remove @{}", channel.username),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("giveaway-remove-{id}")),
            move || {
                let mut channels = selected.get();
                channels.retain(|c| c.id != id);
                selected.set(channels);
            },
        );
    }
    if choices.len() > current.len() {
        PillButton(
            "Require another channel or group".into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("giveaway-add-channel"),
            move || choosing.set(true),
        );
    }
    if choosing.get() {
        let remaining: Vec<_> = choices
            .iter()
            .filter(|entry| !current.contains(entry))
            .cloned()
            .collect();
        InvoiceDialog(
            "giveaway-channel-picker",
            palette,
            Callback::new(move || choosing.set(false)),
            move || {
                let field = remember(|| TextFieldState::new("")).with(|field| *field);
                StyledTextField(
                    field,
                    InputFieldSpec::single_line("Search public chats"),
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("giveaway-channel-search"),
                    palette,
                );
                let query = field.with_text(|s| s.trim().trim_start_matches('@').to_lowercase());
                let found: Vec<_> = remaining
                    .iter()
                    .filter(|entry| {
                        entry.title.to_lowercase().contains(&query)
                            || entry.username.to_lowercase().contains(&query)
                    })
                    .cloned()
                    .collect();
                if found.is_empty() {
                    Note("No matching chats".into(), palette);
                }
                let list = rememberLazyListState();
                LazyColumn(
                    Modifier::empty()
                        .fill_max_width()
                        .height(280.)
                        .clip_to_bounds(),
                    list,
                    LazyColumnSpec::new(),
                    move |scope| {
                        let found = found.clone();
                        scope.items(LazyItems::new(found.len()), move |index| {
                            let channel = found[index].clone();
                            PillButton(
                                format!("{} · @{}", channel.title, channel.username),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag(format!("giveaway-require-{}", channel.id)),
                                move || {
                                    let mut channels = selected.get();
                                    if !channels.contains(&channel) {
                                        channels.push(channel.clone());
                                        selected.set(channels);
                                    }
                                    choosing.set(false);
                                },
                            );
                        });
                    },
                );
            },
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
    for channel in &terms.channels {
        Note(
            format!("Must join {} · @{}", channel.title, channel.username),
            palette,
        );
    }
    if let Some(text) = &terms.prize_description {
        Note(format!("Extra prize from you · {text}"), palette);
    }
}
