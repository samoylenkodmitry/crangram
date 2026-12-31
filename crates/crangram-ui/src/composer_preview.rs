//! Preview controls for a single chat or comment composer.

use coroflow::FlowExt;
use crangram_client::{CardContent, ChatId, LinkPreview, PreviewSize};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Point, Row, RowSpec, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, snapshotFlow};

use crate::{
    glass,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    media_cards::{WebPageAttachment, WebPageViewData},
    presentation::ChatViewModel,
    schedule_picker::PickerDialog,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, single_line_options},
};

#[composable]
pub(crate) fn PreviewBar(
    chat: ChatId,
    field: TextFieldState,
    pasted: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    CollectFlow(
        (chat, field.id(), pasted),
        vm.get()
            .ui_state()
            .map(|state| {
                (
                    state.messages.active_draft_preview,
                    state.messages.active_forum_topic_id,
                )
            })
            .distinct_until_changed()
            .combine(
                snapshotFlow(move || field.text_revision()),
                |preference, revision| (*preference, *revision),
            ),
        move |((preference, _topic), revision)| {
            if revision == field.text_revision() {
                field.with_text(|text| vm.get().on_preview_input(chat, text, preference));
            }
        },
    );
    let state = vm.get().links.options().collectAsStateWithLifecycle().get();
    let Some((url, layout)) = state.selected() else {
        return;
    };
    let show = rememberMutableStateOf(|| false);
    let hidden = state.choice == LinkPreview::Hidden;
    let content = state.content(vm.get().links.cards().collectAsStateWithLifecycle().get());
    let retry = matches!(content, Some(CardContent::Unavailable));
    let caption = match content {
        Some(CardContent::Ready(page)) => page.title.or(page.site).or(page.description),
        Some(CardContent::Loading | CardContent::Pending(_)) => Some("Loading preview…".to_owned()),
        Some(CardContent::Unavailable) => Some("No preview".to_owned()),
        None => None,
    }
    .unwrap_or_else(|| {
        if hidden {
            "Preview removed"
        } else if layout.above {
            "Preview above"
        } else {
            "Link preview"
        }
        .to_owned()
    });
    let url = url.to_owned();
    Row(
        glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(8.0, 3.0),
            18.0,
            palette.accent_soft,
        )
        .padding_symmetric(6.0, 4.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let url = url.clone();
            let caption = caption.clone();
            Column(
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("preview-options")
                    .clickable(move |_: Point| show.set(true))
                    .padding_symmetric(8.0, 5.0),
                ColumnSpec::new(),
                move || {
                    TextWithOptions(
                        caption.clone(),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::BOLD, palette.accent_text),
                        single_line_options(),
                    );
                    TextWithOptions(
                        url.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                        single_line_options(),
                    );
                },
            );
            if hidden {
                PillButton(
                    "Restore".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag("preview-restore"),
                    move || vm.get().links.on_visible(true),
                );
            } else {
                PillButton(
                    if retry { "Retry" } else { "Options" }.into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag(if retry {
                        "preview-retry"
                    } else {
                        "preview-open"
                    }),
                    move || {
                        if retry {
                            vm.get().links.on_retry();
                        } else {
                            show.set(true);
                        }
                    },
                );
                VectorIconButtonWithModifier(
                    IconKind::Close,
                    IconButtonSpec::round(palette.surface, palette.text_primary, 36.0),
                    Modifier::empty().test_tag("preview-remove"),
                    move || vm.get().links.on_visible(false),
                );
            }
        },
    );
    if show.get() {
        PickerDialog(
            palette,
            move || show.set(false),
            move |panel| {
                PreviewMenu(panel, palette, vm, move || show.set(false));
            },
        );
    }
}

#[composable]
fn PreviewMenu(
    panel: Modifier,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    close: impl Fn() + Copy + 'static,
) {
    let state = vm.get().links.options().collectAsStateWithLifecycle().get();
    let Some((url, layout)) = state.selected() else {
        return;
    };
    let url = url.to_owned();
    let hidden = state.choice == LinkPreview::Hidden;
    let content = state.content(vm.get().links.cards().collectAsStateWithLifecycle().get());
    Column(
        panel.padding(14.0).test_tag("preview-menu"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Link preview",
                Modifier::empty(),
                text_style(18.0, FontWeight::BOLD, palette.text_primary),
            );
            if let Some(CardContent::Ready(page)) = &content {
                WebPageAttachment(
                    WebPageViewData {
                        message: None,
                        size: if page.large_media {
                            layout.size
                        } else {
                            PreviewSize::Automatic
                        },
                        url: url.clone(),
                        site_name: page.site.clone(),
                        title: page.title.clone(),
                        description: page.description.clone(),
                        photo_bytes: page.thumbnail.clone(),
                        outgoing: true,
                        has_instant_view: false,
                        on_instant_view: None,
                    },
                    palette,
                );
            }
            for (index, link) in state.links.iter().enumerate() {
                let active = *link == url && !hidden;
                let target = link.clone();
                let bg = if active {
                    palette.accent_soft
                } else {
                    palette.surface
                };
                TextWithOptions(
                    link.clone(),
                    glass::panel(Modifier::empty().fill_max_width(), 14.0, bg)
                        .test_tag(format!("preview-url-{index}"))
                        .clickable(move |_: Point| vm.get().links.on_select(target.clone()))
                        .padding(12.0),
                    text_style(
                        14.0,
                        FontWeight::SEMI_BOLD,
                        if active {
                            palette.accent_text
                        } else {
                            palette.text_primary
                        },
                    ),
                    single_line_options(),
                );
            }
            if !matches!(&content,Some(CardContent::Ready(page)) if !page.large_media) {
                Text(
                    "Image size",
                    Modifier::empty(),
                    text_style(13.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                );
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        for (label, size) in [
                            ("Auto", PreviewSize::Automatic),
                            ("Small", PreviewSize::Small),
                            ("Large", PreviewSize::Large),
                        ] {
                            Choice(label, layout.size == size, palette, move || {
                                vm.get().links.on_size(size);
                            });
                        }
                    },
                );
            }
            Text(
                "Placement",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
                move || {
                    for (label, above) in [("Above", true), ("Below", false)] {
                        Choice(label, layout.above == above, palette, move || {
                            vm.get().links.on_position(above);
                        });
                    }
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    PillButton(
                        if hidden { "Restore" } else { "Remove" }.into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().weight(1.0),
                        move || {
                            vm.get().links.on_visible(hidden);
                            close();
                        },
                    );
                    PillButton(
                        "Done".into(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0),
                        close,
                    );
                },
            );
        },
    );
}

#[composable]
fn Choice(label: &'static str, active: bool, palette: CrangramPalette, click: impl Fn() + 'static) {
    let (bg, fg) = if active {
        (palette.accent, palette.text_on_accent)
    } else {
        (palette.surface, palette.text_primary)
    };
    PillButton(label.into(), bg, fg, Modifier::empty().weight(1.0), click);
}
