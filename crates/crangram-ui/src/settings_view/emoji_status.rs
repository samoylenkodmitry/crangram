//! Profile status picker. A tap selects a draft. Only Set or Clear changes the account.

use crangram_client::{EmojiStatusList, SelfExtendedProfileState, StatusChoices};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Modifier, MutableState, Point, Text, TextFieldState, composable,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    message_content::CustomEmojiIcon,
    presentation::ExtendedProfileViewModel,
    schedule_picker::{SchedulePicker, delivery_label},
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButtonEnabled, StyledTextField},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    Emoji(i64),
    Gift { id: i64, revision: u64 },
}

#[composable]
pub(super) fn StatusPicker(
    state: &SelfExtendedProfileState,
    error: MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<ExtendedProfileViewModel>,
) {
    let manual = rememberMutableStateOf(|| false);
    let field = remember(|| TextFieldState::new("")).with(|s| *s);
    let selected = rememberMutableStateOf(|| None::<Selection>);
    let until = rememberMutableStateOf(|| None::<i32>);
    let picking = rememberMutableStateOf(|| false);
    let busy = state.busy;
    if picking.get() {
        SchedulePicker(
            until.get(),
            palette,
            move || picking.set(false),
            move |at| {
                until.set(Some(at));
                picking.set(false);
            },
        );
    }
    if let Some(status) = &state.emoji_status
        && (status.until.is_none()
            || crate::deadline::rememberBeforeDeadline(status.until.map(i64::from)))
    {
        if let Some(title) = &status.collectible_title {
            Text(
                title.clone(),
                Modifier::empty().test_tag("ext-current-collectible"),
                text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
            );
        }
        let current = status.until.map_or_else(
            || "Status active until cleared".to_owned(),
            |t| format!("Status expires {}", delivery_label(t)),
        );
        Text(
            current,
            Modifier::empty().test_tag("ext-status-current"),
            text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    let active = match &state.status_choices {
        StatusChoices::Loading(list)
        | StatusChoices::Ready(list, _)
        | StatusChoices::Failed(list) => Some(*list),
        StatusChoices::Closed => None,
        StatusChoices::Collectibles(_) => Some(EmojiStatusList::Collectibles),
    };
    let loading = matches!(state.status_choices, StatusChoices::Loading(_));
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for (list, title, tag) in [
                (
                    EmojiStatusList::Suggested,
                    "Suggested",
                    "ext-status-suggested",
                ),
                (EmojiStatusList::Recent, "Recent", "ext-status-recent"),
                (
                    EmojiStatusList::Collectibles,
                    "Collectibles",
                    "ext-status-collectibles",
                ),
            ] {
                let chosen = !manual.get() && active == Some(list);
                PillButtonEnabled(
                    title.into(),
                    if chosen {
                        palette.accent
                    } else {
                        palette.surface_elevated
                    },
                    if chosen {
                        palette.text_on_accent
                    } else {
                        palette.accent_text
                    },
                    !busy && !(chosen && loading),
                    Modifier::empty().test_tag(tag),
                    move || {
                        selected.set(None);
                        manual.set(false);
                        error.set(None);
                        vm.get().on_open_statuses(list);
                    },
                );
            }
            PillButtonEnabled(
                "Use ID".into(),
                palette.surface_elevated,
                palette.text_secondary,
                !busy,
                Modifier::empty().test_tag("ext-status-manual"),
                move || {
                    selected.set(None);
                    manual.set(true);
                    error.set(None);
                },
            );
        },
    );
    if manual.get() {
        StyledTextField(
            field,
            InputFieldSpec::single_line("Custom emoji document ID"),
            Modifier::empty()
                .fill_max_width()
                .test_tag("ext-emoji-status-input"),
            palette,
        );
    } else {
        StatusOptions(&state.status_choices, selected, palette, vm);
    }
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            PillButtonEnabled(
                until.get().map_or_else(
                    || "Set expiry".into(),
                    |at| format!("Until {}", delivery_label(at)),
                ),
                palette.surface_elevated,
                palette.accent_text,
                !busy,
                Modifier::empty().test_tag("ext-status-expiry"),
                move || picking.set(true),
            );
            if until.get().is_some() {
                PillButtonEnabled(
                    "No expiry".into(),
                    palette.surface_elevated,
                    palette.text_primary,
                    !busy,
                    Modifier::empty().test_tag("ext-status-no-expiry"),
                    move || until.set(None),
                );
            }
            PillButtonEnabled(
                "Set Emoji Status".to_owned(),
                palette.accent,
                palette.text_on_accent,
                !busy && (manual.get() || selected.get().is_some()),
                Modifier::empty().test_tag("ext-emoji-status-save"),
                move || {
                    let id = if manual.get() {
                        field
                            .text()
                            .trim()
                            .parse::<i64>()
                            .ok()
                            .filter(|id| *id != 0)
                            .map(Selection::Emoji)
                    } else {
                        selected.get()
                    };
                    let Some(id) = id else {
                        error.set(Some(
                            "Choose a custom emoji or enter a valid document ID.".into(),
                        ));
                        return;
                    };
                    error.set(None);
                    match id {
                        Selection::Emoji(document) => {
                            vm.get().on_save_emoji_status(Some(document), until.get());
                        }
                        Selection::Gift { id, revision } => {
                            vm.get().on_wear_gift(id, revision, until.get());
                        }
                    }
                },
            );
            PillButtonEnabled(
                "Clear Status".to_owned(),
                palette.surface_elevated,
                palette.danger_red,
                !busy,
                Modifier::empty().test_tag("ext-emoji-status-clear"),
                move || {
                    error.set(None);
                    vm.get().on_save_emoji_status(None, None);
                },
            );
        },
    );
}

#[composable]
fn StatusOptions(
    choices: &StatusChoices,
    selected: MutableState<Option<Selection>>,
    palette: CrangramPalette,
    vm: Handle<ExtendedProfileViewModel>,
) {
    let hint = match choices {
        StatusChoices::Closed => "Choose a list to see status emoji.",
        StatusChoices::Failed(_) => "Telegram could not load this list. Tap the list to retry.",
        StatusChoices::Loading(_) => "Loading status emoji…",
        StatusChoices::Collectibles(items) if items.is_empty() => {
            "No collectible gifts are available for this account."
        }
        StatusChoices::Collectibles(items) => {
            let assets = vm.get().emoji_assets().collectAsStateWithLifecycle().get();
            for gift in items {
                let pick = Selection::Gift {
                    id: gift.id,
                    revision: gift.revision,
                };
                let document = gift.document_id;
                let title = if gift.slug.trim().is_empty() {
                    gift.title.clone()
                } else {
                    format!("{} · {}", gift.title, gift.slug)
                };
                let raw = assets.inline_thumbnails.get(&document).cloned();
                let chosen = selected.get() == Some(pick);
                let tag = format!("ext-status-gift-{}", gift.id);
                let label = if chosen {
                    format!("Selected status {title}")
                } else {
                    format!("Select status {title}")
                };
                cranpose::prelude::Row(
                    Modifier::empty()
                        .fill_max_width()
                        .rounded_corners(12.0)
                        .background(if chosen {
                            palette.accent
                        } else {
                            palette.surface_elevated
                        })
                        .test_tag(tag)
                        .content_description(label)
                        .clickable(move |_: Point| selected.set(Some(pick)))
                        .padding(8.0),
                    cranpose::prelude::RowSpec::new()
                        .vertical_alignment(cranpose::prelude::VerticalAlignment::CenterVertically)
                        .horizontal_arrangement(cranpose::prelude::LinearArrangement::SpacedBy(
                            8.0,
                        )),
                    move || {
                        if let Some(raw) = raw.clone() {
                            Box(
                                Modifier::empty().size_points(36.0, 36.0),
                                BoxSpec::new(),
                                move || {
                                    CustomEmojiIcon(
                                        document,
                                        String::new(),
                                        Some(raw.clone()),
                                        palette,
                                    );
                                },
                            );
                        }
                        Text(
                            title.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(
                                14.0,
                                FontWeight::MEDIUM,
                                if chosen {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                            ),
                        );
                    },
                );
            }
            return;
        }
        StatusChoices::Ready(_, items) if items.is_empty() => "No custom emoji in this list.",
        StatusChoices::Ready(_, items) => {
            let assets = vm.get().emoji_assets().collectAsStateWithLifecycle().get();
            let tiles = items
                .iter()
                .filter_map(|item| {
                    let id = item.document_id;
                    let raw = assets.inline_thumbnails.get(&id).cloned();
                    if item.alt.is_empty() && raw.is_none() {
                        return None;
                    }
                    Some((id, item.alt.clone(), raw))
                })
                .collect::<Vec<_>>();
            if tiles.is_empty() {
                "No previews yet. Tap the list to reload."
            } else {
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for (id, alt, raw) in &tiles {
                            let id = *id;
                            let chosen = selected.get() == Some(Selection::Emoji(id));
                            let label = if chosen {
                                format!("Selected status {alt}")
                            } else {
                                format!("Select status {alt}")
                            };
                            let fallback = alt.clone();
                            let raw = raw.clone();
                            Box(
                                Modifier::empty()
                                    .size_points(46.0, 46.0)
                                    .rounded_corners(12.0)
                                    .background(if chosen {
                                        palette.accent
                                    } else {
                                        palette.surface_elevated
                                    })
                                    .test_tag(format!("ext-status-option-{id}"))
                                    .content_description(label)
                                    .clickable(move |_: Point| {
                                        selected.set(Some(Selection::Emoji(id)));
                                    })
                                    .padding(5.0),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || CustomEmojiIcon(id, fallback.clone(), raw.clone(), palette),
                            );
                        }
                    },
                );
                return;
            }
        }
    };
    Text(
        hint,
        Modifier::empty().test_tag("ext-status-hint"),
        text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
    );
}
