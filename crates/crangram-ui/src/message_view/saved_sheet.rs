//! Browse messages by the peer from which the account saved them.
use std::sync::Arc;

use crangram_client::{
    SavedAction, SavedBrowser, SavedFilter, SavedHistory, SavedReaction, SavedSource, SavedTag,
    SearchPhase,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Point, Row, RowSpec, Text, TextWithOptions, VerticalAlignment,
        composable, rememberLazyListState,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, GlassHairline, PillButton, PillButtonEnabled, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(crate) fn SavedButton(vm: Handle<ChatViewModel>, palette: CrangramPalette) {
    PillButton(
        "View by chat".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 4.0)
            .test_tag("saved-by-chat"),
        move || vm.get().on_saved(SavedAction::Browse),
    );
}

#[composable]
pub(crate) fn SavedSheet(
    browser: SavedBrowser,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
) {
    let has_parent = browser.history.is_some() || browser.tags.is_some();
    let back = move || {
        if has_parent {
            SavedAction::Back
        } else {
            SavedAction::Close
        }
    };
    crate::list_actions::ActionDialog(
        Callback::new(move || vm.get().on_saved(back())),
        move |place| {
            let data = browser.clone();
            LiquidTheme(palette.liquid_theme(), move || {
                let screen = data.clone();
                Column(
                    glass_modal_modifier(
                        place
                            .clone()
                            .padding(12.0)
                            .width_in(0.0, 480.0)
                            .fill_max_size(),
                        24.0,
                        palette,
                    )
                    .keep_taps()
                    .padding(14.0)
                    .test_tag("saved-browser"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                    move || {
                        let selected = screen.history.as_ref();
                        let title = heading(&screen);
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new()
                                .vertical_alignment(VerticalAlignment::CenterVertically)
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                            move || {
                                TextWithOptions(
                                    title.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(18.0, FontWeight::BOLD, palette.text_primary),
                                    single_line_options(),
                                );
                                PillButton(
                                    if has_parent { "Back" } else { "Close" }.to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("saved-back"),
                                    move || vm.get().on_saved(back()),
                                );
                            },
                        );
                        let busy = screen.phase == SearchPhase::Loading;
                        if let Some(h) = selected {
                            SavedRows(h.clone(), vm, palette);
                        } else if let Some(tags) = &screen.tags {
                            TagRows(Arc::clone(tags), busy, vm, palette);
                        } else {
                            PillButtonEnabled(
                                "View tags".into(),
                                palette.surface,
                                palette.accent_text,
                                !busy,
                                Modifier::empty().fill_max_width().test_tag("saved-tags"),
                                move || vm.get().on_saved(SavedAction::Tags),
                            );
                            SourceRows(Arc::clone(&screen.sources), busy, vm, palette);
                        }
                        SavedFooter(screen.clone(), vm, palette);
                    },
                );
            });
        },
    );
}

#[composable]
fn SavedFooter(browser: SavedBrowser, vm: Handle<ChatViewModel>, palette: CrangramPalette) {
    let (empty, more) = browser.history.as_ref().map_or_else(
        || {
            browser.tags.as_ref().map_or_else(
                || (browser.sources.is_empty(), browser.next.is_some()),
                |tags| (tags.is_empty(), false),
            )
        },
        |h| (h.rows.is_empty(), h.next.is_some()),
    );
    let message = match browser.phase {
        SearchPhase::Loading => Some("Loading…"),
        SearchPhase::Offline => Some("You’re offline"),
        SearchPhase::Failed => Some("Could not load saved messages"),
        SearchPhase::Ready if browser.pin_failed => {
            Some("Telegram did not confirm the pin change.")
        }
        SearchPhase::Ready if empty && browser.tags.is_some() && browser.history.is_none() => {
            Some("No saved tags. Telegram Premium lets you tag saved messages with reactions.")
        }
        SearchPhase::Ready if empty => Some("No saved messages"),
        SearchPhase::Ready => None,
    };
    if let Some(message) = message {
        Text(
            message,
            Modifier::empty(),
            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
        );
    }
    let retry = matches!(browser.phase, SearchPhase::Offline | SearchPhase::Failed);
    if retry || (more && browser.phase == SearchPhase::Ready) {
        PillButton(
            if retry { "Retry" } else { "Load more" }.to_owned(),
            palette.surface,
            palette.accent_text,
            Modifier::empty().fill_max_width().test_tag("saved-more"),
            move || vm.get().on_saved(SavedAction::More),
        );
    }
}

#[composable]
fn SourceRows(
    sources: Arc<Vec<SavedSource>>,
    busy: bool,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
) {
    let scroll = rememberLazyListState();
    LazyColumn(
        Modifier::empty().weight(1.0).fill_max_width(),
        scroll,
        LazyColumnSpec::new(),
        move |scope| {
            let keys = Arc::clone(&sources);
            let rows = Arc::clone(&sources);
            scope.items(
                LazyItems::new(rows.len()).key(move |i| keys[i].peer.stable_key().cast_unsigned()),
                move |i| {
                    let row = &rows[i];
                    let peer = row.peer;
                    let pinned = row.pinned;
                    let title = row.name.clone();
                    let preview = row
                        .latest
                        .as_ref()
                        .map_or_else(String::new, |h| h.preview.clone());
                    Row(
                        Modifier::empty()
                            .fill_max_width()
                            .padding_symmetric(0.0, 7.0),
                        RowSpec::new()
                            .vertical_alignment(VerticalAlignment::CenterVertically)
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            let item = Modifier::empty()
                                .weight(1.0)
                                .test_tag(format!("saved-source-{}", peer.stable_key()))
                                .content_description(format!("Saved from {title}"));
                            let item = if busy {
                                item
                            } else {
                                item.clickable(move |_: Point| {
                                    vm.get().on_saved(SavedAction::Select(peer));
                                })
                            };
                            SavedLabel(title.clone(), preview.clone(), item, palette);
                            PillButtonEnabled(
                                if pinned { "Unpin" } else { "Pin" }.to_owned(),
                                palette.surface,
                                palette.accent_text,
                                !busy,
                                Modifier::empty()
                                    .test_tag(format!("saved-pin-{}", peer.stable_key()))
                                    .content_description(format!(
                                        "{} {title}",
                                        if pinned { "Unpin" } else { "Pin" }
                                    )),
                                move || {
                                    vm.get().on_saved(SavedAction::Pin {
                                        peer,
                                        pinned: !pinned,
                                    });
                                },
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);
                },
            );
        },
    );
}

#[composable]
fn SavedRows(history: SavedHistory, vm: Handle<ChatViewModel>, palette: CrangramPalette) {
    let scroll = rememberLazyListState();
    LazyColumn(
        Modifier::empty().weight(1.0).fill_max_width(),
        scroll,
        LazyColumnSpec::new(),
        move |scope| {
            let keys = Arc::clone(&history.rows);
            let rows = Arc::clone(&history.rows);
            scope.items(
                LazyItems::new(rows.len()).key(move |i| keys[i].message_id.cast_unsigned()),
                move |i| {
                    let row = &rows[i];
                    let id = row.message_id;
                    SavedLabel(
                        row.time_label.clone(),
                        row.preview.clone(),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("saved-message-{id}"))
                            .clickable(move |_: Point| vm.get().on_saved(SavedAction::Jump(id)))
                            .padding_symmetric(0.0, 7.0),
                        palette,
                    );
                    GlassHairline(palette, 0.0, 0.0);
                },
            );
        },
    );
}

#[composable]
fn SavedLabel(title: String, preview: String, modifier: Modifier, palette: CrangramPalette) {
    Column(
        modifier.padding_symmetric(2.0, 5.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            TextWithOptions(
                title.clone(),
                Modifier::empty(),
                text_style(15.0, FontWeight::SEMI_BOLD, palette.accent_text),
                single_line_options(),
            );
            TextWithOptions(
                preview.clone(),
                Modifier::empty(),
                text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                single_line_options(),
            );
        },
    );
}

fn tag_label(tag: &SavedTag) -> String {
    match (&tag.reaction, &tag.title) {
        (SavedReaction::Emoji(emoji), Some(name)) => format!("{emoji}  {name}"),
        (SavedReaction::Emoji(emoji), None) => emoji.clone(),
        (SavedReaction::Custom(_), Some(name)) => name.clone(),
        (SavedReaction::Custom(id), None) => format!("Custom emoji {id}"),
    }
}

fn heading(browser: &SavedBrowser) -> String {
    match browser.history.as_ref().map(|h| &h.filter) {
        Some(SavedFilter::Source(peer)) => browser
            .sources
            .iter()
            .find(|s| s.peer == *peer)
            .map_or_else(|| "Saved Messages".to_owned(), |s| s.name.clone()),
        Some(SavedFilter::Tag(id)) => browser
            .tags
            .as_ref()
            .and_then(|list| list.iter().find(|tag| &tag.reaction == id))
            .map_or_else(|| "Tagged messages".to_owned(), tag_label),
        None if browser.tags.is_some() => "Saved tags".to_owned(),
        None => "Saved Messages".to_owned(),
    }
}

#[composable]
fn TagRows(
    tags: Arc<Vec<SavedTag>>,
    busy: bool,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
) {
    let editing = cranpose::prelude::rememberMutableStateOf(|| None::<SavedTag>);
    if let Some(tag) = editing.get() {
        TagEditor(tag, vm, palette, move || editing.set(None));
    }
    let scroll = rememberLazyListState();
    LazyColumn(
        Modifier::empty().weight(1.0).fill_max_width(),
        scroll,
        LazyColumnSpec::new(),
        move |scope| {
            let rows = Arc::clone(&tags);
            scope.items(LazyItems::new(rows.len()), move |i| {
                let tag = &rows[i];
                let id = tag.reaction.clone();
                let label = tag_label(tag);
                let count = match tag.count {
                    1 => "1 message".to_owned(),
                    n => format!("{n} messages"),
                };
                let chosen = tag.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .vertical_alignment(VerticalAlignment::CenterVertically)
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        let identity = id.clone();
                        let value = chosen.clone();
                        SavedLabel(
                            label.clone(),
                            count.clone(),
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag(format!("saved-tag-{i}"))
                                .content_description(format!("{label}, {count}"))
                                .clickable(move |_: Point| {
                                    vm.get().on_saved(SavedAction::ViewTag(identity.clone()));
                                })
                                .padding_symmetric(0.0, 7.0),
                            palette,
                        );
                        PillButtonEnabled(
                            "Edit".into(),
                            palette.surface,
                            palette.accent_text,
                            !busy,
                            Modifier::empty()
                                .test_tag(format!("saved-edit-{i}"))
                                .content_description(format!("Rename {label}")),
                            move || editing.set(Some(value.clone())),
                        );
                    },
                );
                GlassHairline(palette, 0.0, 0.0);
            });
        },
    );
}

#[composable]
fn TagEditor(
    tag: SavedTag,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    dismiss: impl Fn() + Copy + 'static,
) {
    use cranpose::prelude::{ScrollState, TextFieldState, remember};

    use crate::widgets::{InputFieldSpec, StyledTextField};
    crate::list_actions::ActionDialog(Callback::new(dismiss), move |place| {
        let data = tag.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let scroll = remember(|| ScrollState::new(0.0)).with(|v| *v);
            let input = remember(|| TextFieldState::new(data.title.as_deref().unwrap_or_default()))
                .with(|v| *v);
            let identity = data.reaction.clone();
            Column(
                glass_modal_modifier(
                    place
                        .clone()
                        .padding(12.0)
                        .width_in(0.0, 420.0)
                        .fill_max_width(),
                    20.0,
                    palette,
                )
                .vertical_scroll(scroll, false)
                .keep_taps()
                .padding(14.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let reaction = identity.clone();
                    let name = input.text();
                    let len = name.trim().chars().count();
                    Text(
                        format!("Tag name  {len}/{}", SavedTag::NAME_LIMIT),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                    );
                    StyledTextField(
                        input,
                        InputFieldSpec::single_line("Optional name"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("saved-tag-name"),
                        palette,
                    );
                    PillButtonEnabled(
                        if len == 0 { "Clear name" } else { "Save" }.to_owned(),
                        palette.surface,
                        palette.accent_text,
                        len <= SavedTag::NAME_LIMIT,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("saved-save-name"),
                        move || {
                            vm.get().on_saved(SavedAction::Rename {
                                reaction: reaction.clone(),
                                name: input.text(),
                            });
                            dismiss();
                        },
                    );
                    PillButton(
                        "Cancel".into(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("saved-cancel-name"),
                        dismiss,
                    );
                },
            );
        });
    });
}
