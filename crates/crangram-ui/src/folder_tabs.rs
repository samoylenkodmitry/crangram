// The row of folders over the chat list, and the pager that turns between them.

use std::{cell::RefCell, sync::Arc};

use coroflow::FlowExt;
use crangram_client::{SharedFoldersState, model::FolderTab};
use cranpose::{
    prelude::{
        Box, BoxSpec, Color, GraphicsLayer, LaunchedEffect, LazyItems, LazyListScope, LazyRow,
        LazyRowSpec, LinearArrangement, Modifier, MutableState, PaddingValues, PagerState, Point,
        PointerEventKind, Row, RowSpec, TextWithOptions, VerticalAlignment, composable,
        derivedStateOf, remember, rememberLazyListState, rememberMutableStateOf,
        rememberPagerState,
    },
    text::FontWeight,
};
use cranpose_animation::animateColorAsState;
use cranpose_coroflow::{CollectFlow, Handle, snapshotFlow};

use crate::{
    list_actions::context_actions,
    motion::{CountBadge, colour_shift, rememberTouch},
    presentation::DialogListViewModel,
    tab_lens::{TabHop, TabLens, TabRow},
    theme::{CrangramPalette, text_style},
    widgets::{IdCallback, single_line_options},
};

const HEIGHT: f32 = 38.0;
const NAME: f32 = 15.0;

/// What the names of the folders lie on. A person sees glass there while they touch the row or turn
/// the page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Touched {
    No,
    Yes,
}

/// Which folder the list shows, and how it moves to another one.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct FolderTurn {
    pub(crate) pager: PagerState,
    hop: MutableState<TabHop>,
}

/// Keeps the pager and the active folder on one page. A swipe that comes to rest makes its folder
/// the active one. A folder that becomes active in another way brings its page.
#[composable]
pub(crate) fn rememberFolderTurn(
    folders: Arc<[FolderTab]>,
    active_id: i32,
    vm: Handle<DialogListViewModel>,
) -> FolderTurn {
    let ids: Arc<[i32]> = folders.iter().map(|tab| tab.id).collect();
    let active = ids.iter().position(|id| *id == active_id).unwrap_or(0);
    let pager = rememberPagerState(active);
    let hop = rememberMutableStateOf(TabHop::default);
    let shown_ids = remember(|| RefCell::new(Arc::clone(&ids)));

    LaunchedEffect((active_id, Arc::clone(&ids)), {
        let same_tabs = shown_ids.with(|shown| *shown.borrow() == ids);
        if !same_tabs {
            shown_ids.with(|shown| shown.replace(Arc::clone(&ids)));
        }
        async move |_| {
            let from = pager.target_page();
            if from == active {
                return;
            }
            if same_tabs && from.abs_diff(active) == 1 {
                pager.animate_scroll_to_page(active);
                return;
            }
            pager.scroll_to_page(active);
            if same_tabs {
                hop.update(|hop| *hop = hop.next(from, active));
            }
        }
    });

    // The first page of each set of folders is the one the client chose already.
    let mut last = None;
    CollectFlow(
        Arc::clone(&ids),
        snapshotFlow(move || pager.settled_page()).distinct_until_changed(),
        move |page| {
            if last.replace(page).is_some()
                && let Some(id) = ids.get(page)
            {
                vm.get().on_folder_settled(*id);
            }
        },
    );
    FolderTurn { pager, hop }
}

/// The names of the folders from edge to edge. The first and the last one come to rest `beside`
/// the edge.
#[composable]
pub(crate) fn FolderTabsRow(
    folders: Arc<[FolderTab]>,
    turn: FolderTurn,
    beside: f32,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
    shared: Arc<SharedFoldersState>,
    on_manage_folder: IdCallback,
) {
    let tabs = rememberLazyListState();
    let pager = turn.pager;
    let last = folders.len().saturating_sub(1);
    let shown = derivedStateOf(move || pager.current_page().min(last)).get();

    crate::widgets::CenterActiveTab(tabs, shown, beside);

    let is_held = rememberMutableStateOf(|| false);
    let touched = derivedStateOf(move || {
        if is_held.get() || pager.is_scroll_in_progress() {
            Touched::Yes
        } else {
            Touched::No
        }
    })
    .get();
    Box(
        Modifier::empty()
            .fill_max_width()
            .pointer_input((), move |scope| async move {
                scope
                    .await_pointer_event_scope(|events| async move {
                        loop {
                            match events.await_pointer_event().await.kind {
                                PointerEventKind::Down => is_held.set(true),
                                PointerEventKind::Up
                                | PointerEventKind::Cancel
                                | PointerEventKind::Exit => is_held.set(false),
                                _ => {}
                            }
                        }
                    })
                    .await;
            }),
        BoxSpec::new(),
        move || {
            let folders = Arc::clone(&folders);
            let on_manage_row = on_manage_folder.clone();
            let shared = Arc::clone(&shared);
            let row = TabRow {
                tabs,
                start: beside,
                height: HEIGHT,
            };
            LazyRow(
                Modifier::empty().fill_max_width(),
                tabs,
                LazyRowSpec::new()
                    .content_padding(PaddingValues::symmetric(beside, 0.0))
                    .horizontal_arrangement(LinearArrangement::SpacedBy(1.0)),
                move |scope| {
                    let keys = Arc::clone(&folders);
                    let tabs = Arc::clone(&folders);
                    let on_manage_item = on_manage_row.clone();
                    let shared = Arc::clone(&shared);
                    scope.items(
                        LazyItems::new(folders.len())
                            .key(move |idx| u64::from(keys[idx].id.cast_unsigned())),
                        move |idx| {
                            let tab = tabs[idx].clone();
                            let id = tab.id;
                            let manage_cb = on_manage_item.clone();
                            let manage_shared = manage_cb.clone();
                            // A second tap on a shared folder shows its links and updates.
                            let opens_shared =
                                idx == shown && shared.chatlist_filter_ids.contains(&id);
                            FolderTabLabel(
                                tab,
                                (row, idx),
                                (idx == shown).then_some(touched),
                                palette,
                                move || {
                                    if opens_shared {
                                        manage_shared.call(i64::from(id));
                                    } else {
                                        vm.get().on_select_folder(id);
                                    }
                                },
                                move || {
                                    manage_cb.call(i64::from(id));
                                },
                            );
                        },
                    );
                },
            );
            TabLens(row, pager, turn.hop.get(), touched == Touched::Yes, palette);
        },
    );
}

#[composable]
fn FolderTabLabel(
    tab: FolderTab,
    (row, index): (TabRow, usize),
    active: Option<Touched>,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
    on_manage: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let ink = animateColorAsState(
        match active {
            Some(Touched::Yes) => palette.text_on_accent,
            Some(Touched::No) => palette.accent_text,
            None => palette.text_primary,
        },
        colour_shift(),
        "tab ink",
    )
    .get();
    let light = Color(ink.0, ink.1, ink.2, 0.12);
    let place = crate::widgets::tab_modifier(active.is_some())
        .height(HEIGHT)
        .test_tag(format!("folder-tab-{}", tab.id));
    let place = touch.wash(place, HEIGHT * 0.5, light);
    let place = if tab.id > 1 {
        context_actions(place, tab.id, "Shared folder options", on_manage)
    } else {
        place
    };
    Row(
        touch
            .clickable(place, move |_: Point| {
                on_click();
            })
            .padding_symmetric(11.0, 0.0)
            .graphics_layer(move || GraphicsLayer {
                alpha: row.clear_of_buttons(index),
                ..GraphicsLayer::default()
            }),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                tab.title.clone(),
                touch.lift(Modifier::empty(), 0.07),
                text_style(
                    NAME,
                    if active.is_some() {
                        FontWeight::SEMI_BOLD
                    } else {
                        FontWeight::MEDIUM
                    },
                    ink,
                ),
                single_line_options(),
            );
            if tab.unread_count > 0 && active.is_some() {
                CountBadge(tab.unread_count, Color(ink.0, ink.1, ink.2, 0.2), ink);
            }
        },
    );
}
