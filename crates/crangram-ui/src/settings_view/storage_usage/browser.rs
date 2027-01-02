//! The storage browser never reads a cached payload to draw its list or chart.

use std::{
    f32::consts::{FRAC_PI_2, TAU},
    sync::Arc,
};

use crangram_client::client::storage_usage::{StorageKind, StorageUsage};
use cranpose::{
    SemanticsWidgetRole,
    prelude::{
        Brush, Canvas, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Point, Row, RowSpec, Stroke, Text, TextWithOptions,
        VerticalAlignment, composable, key, rememberLazyListState,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use super::{ChatList, size_label};
use crate::{
    presentation::{SettingsViewModel, StorageBrowser},
    tab_lens::{Segment, SegmentedChoice},
    theme::{CrangramPalette, text_style},
    widgets::{CheckMark, PillButton, glass_modal_modifier, single_line_options},
};

const TABS: [(Option<StorageKind>, &str, &str); 4] = [
    (None, "Chats", "storage-chats"),
    (Some(StorageKind::Media), "Media", "storage-media"),
    (Some(StorageKind::Files), "Files", "storage-files"),
    (Some(StorageKind::Music), "Music", "storage-music"),
];

#[composable]
pub(super) fn StorageReport(
    browser: &StorageBrowser,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let report = &browser.report;
    let selected = !browser.selected.is_empty();
    let tab = TABS
        .iter()
        .position(|t| t.0 == browser.kind)
        .unwrap_or_default();
    UsageSummary(browser, tab, palette);
    if !report.items.is_empty() || browser.kind.is_some() {
        SegmentedChoice(
            TABS.iter()
                .map(|&(kind, label, tag)| {
                    let label = if browser.chat.is_some() && kind.is_none() {
                        "All"
                    } else {
                        label
                    };
                    Segment::tagged(label, tag)
                })
                .collect(),
            Some(tab),
            palette,
            move |index| {
                if let Some(&(kind, _, _)) = TABS.get(index) {
                    vm.get().on_storage_tab(kind);
                }
            },
        );
    }
    if browser.kind.is_none() && browser.chat.is_none() {
        ChatList(Arc::clone(report), !selected, vm, palette);
    } else {
        SelectionControls(browser, vm, palette);
        key((tab, browser.chat), || {
            ItemList(browser, false, vm, palette)
        });
    }
    if selected {
        Row(
            Modifier::empty().fill_max_width(),
            RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
            {
                let review = format!(
                    "Review {} · {}",
                    browser.selected.len(),
                    size_label(browser.selected_bytes())
                );
                move || {
                    PillButton(
                        "Cancel".into(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().test_tag("storage-deselect"),
                        move || vm.get().on_cancel_cached(),
                    );
                    PillButton(
                        review.clone(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0).test_tag("storage-review"),
                        move || vm.get().on_review_cached(),
                    );
                }
            },
        );
    }
}

#[composable]
fn SelectionControls(
    browser: &StorageBrowser,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let shown = browser.clone();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            if shown.chat.is_some() && shown.selected.is_empty() {
                PillButton(
                    "All chats".into(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty().weight(1.0).test_tag("storage-all-chats"),
                    move || vm.get().on_all_chats(),
                );
            }
            if !shown.visible.is_empty() {
                let visible = shown.clone();
                let action = if shown.all_visible_selected() {
                    "Deselect all"
                } else {
                    "Select all"
                };
                PillButton(
                    action.into(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty()
                        .weight(1.0)
                        .test_tag("storage-select-visible"),
                    move || vm.get().on_toggle_visible(&visible),
                );
            }
        },
    );
}

#[composable]
fn UsageSummary(browser: &StorageBrowser, tab: usize, palette: CrangramPalette) {
    let report = &browser.report;
    let total: u64 = browser.sizes.iter().sum();
    let incomplete = report.incomplete;
    let sizes = browser.sizes;
    let colors = [
        palette.badge_muted,
        palette.accent,
        palette.warning_amber,
        palette.secret_green,
    ];
    let heading = if let Some(chat) = browser.chat {
        report
            .chats
            .iter()
            .find(|row| row.chat == chat)
            .map_or_else(|| "Selected chat".to_owned(), |row| row.title.clone())
    } else if tab == 0 {
        "Media on this device".to_owned()
    } else {
        format!("{} · {} on device", TABS[tab].1, size_label(total))
    };
    let value = if incomplete && total == 0 {
        "Unavailable".into()
    } else {
        let amount = size_label(if tab == 0 { total } else { sizes[tab] });
        if browser.chat.is_some() {
            format!("{amount} removable")
        } else {
            amount
        }
    };
    Row(
        crate::glass::card(Modifier::empty().fill_max_width(), 24.0, palette)
            .padding_symmetric(16.0, 12.0),
        RowSpec::new()
            .vertical_alignment(VerticalAlignment::CenterVertically)
            .horizontal_arrangement(LinearArrangement::SpacedBy(14.0)),
        move || {
            if total > 0 {
                let side = 60.0;
                let label = format!(
                    "Media {}, files {}, music {}, remaining storage {}",
                    size_label(sizes[1]),
                    size_label(sizes[2]),
                    size_label(sizes[3]),
                    size_label(sizes[0])
                );
                Canvas(
                    Modifier::empty()
                        .size_points(side, side)
                        .content_description(label),
                    move |scope| {
                        let center = Point {
                            x: side * 0.5,
                            y: side * 0.5,
                        };
                        let mut start = -FRAC_PI_2;
                        for (i, bytes) in sizes.into_iter().enumerate() {
                            if bytes == 0 {
                                continue;
                            }
                            let sweep = TAU * (bytes as f32 / total as f32);
                            let width = if tab == 0 || tab == i { 8.0 } else { 4.0 };
                            scope.draw_arc(
                                Brush::solid(colors[i]),
                                center,
                                side * 0.4,
                                start,
                                sweep,
                                Stroke::new(width),
                            );
                            start += sweep;
                        }
                    },
                );
            }
            let heading = heading.clone();
            let value = value.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        heading.clone(),
                        Modifier::empty().fill_max_width(),
                        text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
                        single_line_options(),
                    );
                    Text(
                        value.clone(),
                        Modifier::empty(),
                        text_style(27.0, FontWeight::BOLD, palette.text_primary),
                    );
                    if incomplete {
                        Text(
                            "Some files could not be measured.",
                            Modifier::empty().test_tag("storage-incomplete"),
                            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    } else if total == 0 {
                        Text(
                            "No cached media",
                            Modifier::empty().test_tag("storage-empty"),
                            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
pub(super) fn ConfirmRemoval(
    browser: &StorageBrowser,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    Text(
        format!(
            "Remove {} from this device?",
            size_label(browser.selected_bytes())
        ),
        Modifier::empty().test_tag("storage-confirm-selection"),
        text_style(18.0, FontWeight::BOLD, palette.text_primary),
    );
    Text(
        "The original messages stay in their chats. CranGram skips shared files and pending transfers.",
        Modifier::empty(),
        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
    );
    ItemList(browser, true, vm, palette);
    let shown = browser.clone();
    PillButton(
        "Remove local copies".into(),
        palette.danger_soft,
        palette.danger_red,
        Modifier::empty()
            .fill_max_width()
            .test_tag("storage-remove-selected"),
        move || vm.get().on_remove_cached(&shown),
    );
    PillButton(
        "Back to selection".into(),
        palette.surface,
        palette.text_primary,
        Modifier::empty()
            .fill_max_width()
            .test_tag("storage-edit-selection"),
        move || vm.get().on_cancel_cached(),
    );
}

#[composable]
fn ItemList(
    browser: &StorageBrowser,
    reviewing: bool,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let indices: Arc<[usize]> = if reviewing {
        browser.selected.iter().copied().collect()
    } else {
        Arc::clone(&browser.visible)
    };
    if indices.is_empty() {
        Text(
            "No removable items in this category",
            Modifier::empty().test_tag("storage-category-empty"),
            text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
        );
        return;
    }
    let scroll = rememberLazyListState();
    let selected = Arc::clone(&browser.selected);
    let report = Arc::clone(&browser.report);
    LazyColumn(
        glass_modal_modifier(
            Modifier::empty().weight(1.0).fill_max_width(),
            22.0,
            palette,
        )
        .padding(12.0),
        scroll,
        LazyColumnSpec::new(),
        move |scope| {
            let report = Arc::clone(&report);
            let selected = Arc::clone(&selected);
            let keys = Arc::clone(&indices);
            let indices = Arc::clone(&indices);
            scope.items(
                LazyItems::new(indices.len()).key(move |i| keys[i] as u64),
                move |i| {
                    let index = indices[i];
                    ItemRow(
                        Arc::clone(&report),
                        index,
                        (!reviewing).then(|| selected.contains(&index)),
                        vm,
                        palette,
                    );
                },
            );
        },
    );
}

#[composable]
fn ItemRow(
    report: Arc<StorageUsage>,
    index: usize,
    checked: Option<bool>,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let item = &report.items[index];
    let title = item.name().to_owned();
    let chat = report
        .chats
        .iter()
        .find(|row| row.chat == item.chat())
        .map(|row| row.title.clone())
        .unwrap_or_default();
    let size = size_label(item.bytes());
    let mut modifier = Modifier::empty()
        .fill_max_width()
        .height_in(48.0, f32::INFINITY);
    if let Some(selected) = checked {
        modifier = modifier
            .test_tag(format!("storage-item-{index}"))
            .toggleable(
                selected,
                Some(format!("{title}, {chat}, {size}")),
                Some(SemanticsWidgetRole::Checkbox),
                move |_| vm.get().on_select_cached(&report, index),
            );
    }
    Row(
        modifier.padding_symmetric(2.0, 9.0),
        RowSpec::new()
            .vertical_alignment(VerticalAlignment::CenterVertically)
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            if let Some(selected) = checked {
                CheckMark(
                    selected,
                    if selected {
                        palette.accent_text
                    } else {
                        palette.text_muted
                    },
                );
            }
            let chat = chat.clone();
            let title = title.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new(),
                move || {
                    TextWithOptions(
                        title.clone(),
                        Modifier::empty().fill_max_width(),
                        text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        chat.clone(),
                        Modifier::empty().fill_max_width(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            Text(
                size.clone(),
                Modifier::empty(),
                text_style(14.0, FontWeight::MEDIUM, palette.accent_text),
            );
        },
    );
}
