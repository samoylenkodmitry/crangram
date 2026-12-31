//! Gifts on user and channel profiles.
use std::sync::Arc;

use crangram_client::{ChatId, ProfileGift, ProfileGifts, SearchPhase, StarsPage};
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Column, ColumnSpec, ContentScale, ImageRequest, LazyColumn, LazyColumnSpec,
        LazyItems, LazyListScope, LazyRow, LazyRowSpec, LinearArrangement, Modifier, Row, RowSpec,
        Text, VerticalAlignment, composable, key, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::{Handle, viewModel};

use crate::{
    data::AppServices,
    presentation::ExtendedProfileViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{GlassHairline, PillButton, content_image_key, glass_modal_modifier},
};

#[composable]
pub(crate) fn Gifts(
    chat: ChatId,
    gifts: Arc<ProfileGifts>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let open = key(chat, || rememberMutableStateOf(|| false));
    let vm = viewModel(chat, move |scope| {
        ExtendedProfileViewModel::new(scope, services.get().as_ref())
    });
    let first = gifts.page.is_none();
    PillButton(
        "Gifts".into(),
        palette.surface_elevated,
        palette.accent_text,
        Modifier::empty().test_tag("profile-gifts"),
        move || {
            open.set(true);
            if first {
                vm.get().on_gifts(chat, None, StarsPage::Latest);
            }
        },
    );
    if !open.get() {
        return;
    }
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| open.set(false),
        move || {
            let list = Arc::clone(&gifts);
            Column(
                glass_modal_modifier(
                    Modifier::empty()
                        .width_in(0.0, 520.0)
                        .height_in(0.0, 640.0)
                        .fill_max_width()
                        .test_tag("gifts-dialog"),
                    22.0,
                    palette,
                )
                .padding(14.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Text(
                                "Gifts",
                                Modifier::empty().weight(1.0),
                                text_style(18.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                            PillButton(
                                "Close".into(),
                                palette.surface_elevated,
                                palette.accent_text,
                                Modifier::empty().test_tag("gifts-close"),
                                move || open.set(false),
                            );
                        },
                    );
                    Collections(chat, Arc::clone(&list), vm, palette);
                    GiftList(chat, &list, vm, palette);
                },
            );
        },
    );
}

#[composable]
fn Collections(
    chat: ChatId,
    list: Arc<ProfileGifts>,
    vm: Handle<ExtendedProfileViewModel>,
    palette: CrangramPalette,
) {
    if matches!(
        list.collection_phase,
        SearchPhase::Failed | SearchPhase::Offline
    ) {
        PillButton(
            "Retry collections".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("gifts-collections-retry"),
            move || vm.get().on_retry_collections(chat),
        );
    }
    if list.collections.is_empty() {
        return;
    }
    let scroll = rememberLazyListState();
    LazyRow(
        Modifier::empty().fill_max_width().clip_to_bounds(),
        scroll,
        LazyRowSpec::new(),
        move |scope| {
            let data = Arc::clone(&list);
            scope.items(LazyItems::new(data.collections.len() + 1), move |i| {
                let (id, title) = if i == 0 {
                    (None, "All gifts".to_owned())
                } else {
                    let tab = &data.collections[i - 1];
                    (Some(tab.id), tab.title.clone())
                };
                let selected = id == data.collection;
                PillButton(
                    title,
                    if selected {
                        palette.accent
                    } else {
                        palette.surface_elevated
                    },
                    if selected {
                        palette.text_on_accent
                    } else {
                        palette.accent_text
                    },
                    Modifier::empty()
                        .padding_symmetric(3.0, 0.0)
                        .test_tag(format!("gifts-tab-{i}")),
                    move || {
                        if !selected {
                            vm.get().on_gifts(chat, id, StarsPage::Latest);
                        }
                    },
                );
            });
        },
    );
}

#[composable]
fn GiftList(
    chat: ChatId,
    list: &ProfileGifts,
    vm: Handle<ExtendedProfileViewModel>,
    palette: CrangramPalette,
) {
    let collection = list.collection;
    let scroll = key((chat, collection), rememberLazyListState);
    let Some(page) = &list.page else { return };
    let rows = Arc::clone(&page.entries);
    let empty = rows.is_empty();
    if !empty {
        LazyColumn(
            Modifier::empty()
                .weight(1.0)
                .fill_max_width()
                .clip_to_bounds(),
            scroll,
            LazyColumnSpec::new(),
            move |scope| {
                let gifts = Arc::clone(&rows);
                scope.items(LazyItems::new(gifts.len()), move |i| {
                    GiftRow(Arc::clone(&gifts), i, palette);
                });
            },
        );
    }
    let more = page.next_offset.is_some();
    let label = match page.phase {
        SearchPhase::Loading => {
            Text(
                "Loading gifts…",
                Modifier::empty(),
                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
            );
            return;
        }
        SearchPhase::Offline | SearchPhase::Failed => "Retry gifts",
        SearchPhase::Ready if more => "More gifts",
        SearchPhase::Ready => {
            if empty {
                Text(
                    "No public gifts",
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            "Refresh gifts"
        }
    };
    PillButton(
        label.into(),
        palette.surface_elevated,
        palette.accent_text,
        Modifier::empty().test_tag("gifts-page"),
        move || {
            vm.get().on_gifts(
                chat,
                collection,
                if more {
                    StarsPage::Older
                } else {
                    StarsPage::Latest
                },
            );
        },
    );
}

#[composable]
fn GiftRow(gifts: Arc<Vec<ProfileGift>>, index: usize, palette: CrangramPalette) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(0.0, 10.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let gift = &gifts[index];
            if let Some(bytes) = &gift.preview {
                GiftImage(&gift.name, bytes);
            }
            let items = Arc::clone(&gifts);
            Column(
                Modifier::empty().weight(1.0).padding_symmetric(8.0, 0.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    let row = &items[index];
                    Text(
                        row.name.clone(),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    if row.pinned {
                        Text(
                            "Pinned",
                            Modifier::empty(),
                            text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }
                    if row.hosted {
                        Text(
                            "Hosted collectible",
                            Modifier::empty(),
                            text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }
                    if let Some(sender) = &row.sender {
                        Text(
                            format!("From {sender}"),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                        );
                    }
                    for attribute in &row.attributes {
                        Text(
                            attribute.clone(),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }
                },
            );
        },
    );
    GlassHairline(palette, 0.0, 0.0);
}

#[composable]
pub(crate) fn GiftImage(name: &str, bytes: &crangram_client::SharedBytes) {
    AsyncImage(
        ImageRequest::bytes(content_image_key("profile-gift", bytes), bytes.to_arc()),
        Some(name.to_owned()),
        Modifier::empty().width(52.0).height(52.0),
        ContentScale::Fit,
        || {},
        |_| {},
    );
}
