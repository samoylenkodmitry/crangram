//! Additional memberships for one prepaid giveaway. Choosing a private chat
//! requires an explicit decision before it becomes part of the draft.

use std::sync::Arc;

use crangram_client::{GiveawayAccess, GiveawayChannel, GiveawayOptions};
use cranpose::{MutableState, prelude::*};

use super::Note;
use crate::{
    payment_receipt::InvoiceDialog,
    theme::CrangramPalette,
    widgets::{Callback, InputFieldSpec, PillButton, StyledTextField},
};

#[derive(Clone, PartialEq)]
enum Selection {
    Closed,
    Browsing,
    Confirm(GiveawayChannel),
}

#[derive(Clone, Copy, PartialEq)]
struct Picker {
    selected: MutableState<Vec<GiveawayChannel>>,
    selection: MutableState<Selection>,
    limit: usize,
}

impl Picker {
    fn dismiss(self) {
        self.selection.set(match self.selection.get_non_reactive() {
            Selection::Confirm(_) => Selection::Browsing,
            _ => Selection::Closed,
        });
    }

    fn choose(self, channel: &GiveawayChannel) {
        if self.selection.get_non_reactive() != Selection::Browsing {
            return;
        }
        if matches!(channel.access, GiveawayAccess::Public(_)) {
            self.add(channel);
        } else {
            self.selection.set(Selection::Confirm(channel.clone()));
        }
    }

    fn confirm(self, channel: &GiveawayChannel) {
        if matches!(self.selection.get_non_reactive(), Selection::Confirm(ref reviewed) if reviewed == channel)
        {
            self.add(channel);
        }
    }

    fn add(self, channel: &GiveawayChannel) {
        let mut selected = self.selected.get_non_reactive();
        if selected.len() < self.limit && !selected.iter().any(|entry| entry.id == channel.id) {
            selected.push(channel.clone());
            self.selected.set(selected);
        }
        self.selection.set(Selection::Closed);
    }
}

fn label(channel: &GiveawayChannel) -> String {
    match &channel.access {
        GiveawayAccess::Public(name) => format!("{} · @{name}", channel.title),
        GiveawayAccess::PrivateChannel => format!("Private channel · {}", channel.title),
        GiveawayAccess::PrivateGroup => format!("Private group · {}", channel.title),
    }
}

#[composable]
pub(super) fn Required(
    selected: MutableState<Vec<GiveawayChannel>>,
    options: &GiveawayOptions,
    palette: CrangramPalette,
) {
    let limit = options.channel_limit as usize;
    let picker = remember(move || Picker {
        selected,
        selection: mutableStateOf(Selection::Closed),
        limit,
    })
    .with(|state| *state);
    if picker.limit == 0 || options.channels.is_empty() {
        return;
    }
    let current = selected.get();
    Note(
        format!("Required chats · {} of {}", current.len(), picker.limit),
        palette,
    );
    for channel in &current {
        let id = channel.id;
        let name = match &channel.access {
            GiveawayAccess::Public(name) => format!("@{name}"),
            _ => channel.title.clone(),
        };
        PillButton(
            format!("Remove {name}"),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("giveaway-remove-{id}")),
            move || {
                let mut channels = selected.get_non_reactive();
                channels.retain(|c| c.id != id);
                selected.set(channels);
            },
        );
    }
    if current.len() >= options.channels.len().min(picker.limit) {
        return;
    }
    PillButton(
        "Require another channel or group".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("giveaway-add-channel"),
        move || picker.selection.set(Selection::Browsing),
    );
    if picker.selection.get() != Selection::Closed {
        let choices: Arc<[_]> = options
            .channels
            .iter()
            .filter(|entry| !current.iter().any(|chosen| chosen.id == entry.id))
            .cloned()
            .collect();
        InvoiceDialog(
            "giveaway-channel-picker",
            palette,
            Callback::new(move || picker.dismiss()),
            move || {
                let field = remember(|| TextFieldState::new("")).with(|state| *state);
                match picker.selection.get() {
                    Selection::Confirm(channel) => Confirm(picker, channel, palette),
                    Selection::Browsing => Results(picker, field, Arc::clone(&choices), palette),
                    Selection::Closed => {}
                }
            },
        );
    }
}

#[composable]
fn Confirm(picker: Picker, channel: GiveawayChannel, palette: CrangramPalette) {
    Note(label(&channel), palette);
    Note(
        "People who have not joined need an invite link. CranGram won’t create or share one."
            .into(),
        palette,
    );
    PillButton(
        "Require this chat".into(),
        palette.accent,
        palette.text_on_accent,
        Modifier::empty()
            .fill_max_width()
            .test_tag("giveaway-private-confirm"),
        move || picker.confirm(&channel),
    );
    PillButton(
        "Cancel".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("giveaway-private-cancel"),
        move || picker.dismiss(),
    );
}

#[composable]
fn Results(
    picker: Picker,
    field: TextFieldState,
    choices: Arc<[GiveawayChannel]>,
    palette: CrangramPalette,
) {
    StyledTextField(
        field,
        InputFieldSpec::single_line("Search channels and groups"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("giveaway-channel-search"),
        palette,
    );
    let query = field.with_text(|s| s.trim().trim_start_matches('@').to_lowercase());
    let found: Arc<[usize]> = choices.iter().enumerate().filter(|(_, entry)| {
        query.is_empty() || entry.title.to_lowercase().contains(&query)
            || matches!(&entry.access, GiveawayAccess::Public(name) if name.to_lowercase().contains(&query))
    }).map(|(index, _)| index).collect();
    if found.is_empty() {
        Note("No matching chats".into(), palette);
        return;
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
            let found = Arc::clone(&found);
            let choices = Arc::clone(&choices);
            scope.items(LazyItems::new(found.len()), move |index| {
                let channel = choices[found[index]].clone();
                PillButton(
                    label(&channel),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("giveaway-require-{}", channel.id)),
                    move || picker.choose(&channel),
                );
            });
        },
    );
}

#[composable]
pub(super) fn Summary(channels: &[GiveawayChannel], palette: CrangramPalette) {
    for channel in channels {
        Note(format!("Must join {}", label(channel)), palette);
    }
    if channels
        .iter()
        .any(|channel| !matches!(channel.access, GiveawayAccess::Public(_)))
    {
        Note(
            "New members need an invite link for each private chat.".into(),
            palette,
        );
    }
}
