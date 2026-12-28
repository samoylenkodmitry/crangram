// The row of folders over the chat list, and the pager that turns between them.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use coroflow::FlowExt;
use crangram_client::model::FolderTab;
use cranpose::{
    prelude::{
        AnimateScroll, Box, BoxSpec, Color, LaunchedEffect, LazyItems, LazyListScope,
        LazyListState, LazyRow, LazyRowSpec, LinearArrangement, Modifier, MutableState,
        PaddingValues, PagerState, Point, Row, RowSpec, TextWithOptions, VerticalAlignment,
        composable, derivedStateOf, remember, rememberLazyListState, rememberMutableStateOf,
        rememberPagerState,
    },
    text::FontWeight,
};
use cranpose_animation::animateColorAsState;
use cranpose_coroflow::{CollectFlow, Handle, snapshotFlow};

use crate::{
    motion::{CountBadge, colour_shift, rememberTouch},
    presentation::DialogListViewModel,
    tab_lens::{TabHop, TabLens, TabRow},
    theme::{CrangramPalette, text_style},
    widgets::single_line_options,
};

/// The height of the row of folders with the room under it.
pub(crate) const TABS_HEIGHT: f32 = HEIGHT + 2.0 * AROUND + BELOW;

const START: f32 = 4.0;
const HEIGHT: f32 = 34.0;
const AROUND: f32 = 4.0;
const BELOW: f32 = 8.0;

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

// How far the row scrolls to bring a tab to its middle. A tab beside the screen has no place yet.
fn distance_to_middle(tabs: LazyListState, index: usize) -> Option<f32> {
    tabs.with_layout_info(|info| {
        let tab = info
            .visible_items_info
            .iter()
            .find(|tab| tab.index == index)?;
        Some(START + tab.offset + (tab.size - info.viewport_size) * 0.5)
    })
    .flatten()
}

#[composable]
pub(crate) fn FolderTabsRow(
    folders: Arc<[FolderTab]>,
    turn: FolderTurn,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let tabs = rememberLazyListState();
    let pager = turn.pager;
    let last = folders.len().saturating_sub(1);
    let shown = derivedStateOf(move || pager.current_page().min(last)).get();

    // The tab of the page comes to the middle of the row. The first one is there at once.
    let is_placed = remember(|| Rc::new(Cell::new(false))).with(Rc::clone);
    let mut is_due = true;
    CollectFlow(
        shown,
        snapshotFlow(move || distance_to_middle(tabs, shown)),
        move |distance| {
            let Some(distance) = distance.filter(|_| is_due) else {
                if is_due {
                    tabs.scroll_to_item(shown.saturating_sub(1), 0.0);
                }
                return;
            };
            is_due = false;
            if is_placed.replace(true) {
                tabs.animate_scroll_by(distance);
            } else {
                tabs.dispatch_scroll_delta(-distance);
            }
        },
    );

    let room = Modifier::empty()
        .fill_max_width()
        .padding_each(12.0, 0.0, 12.0, BELOW);
    // The rows of the list pass under the tabs, so the tabs lie on a glass of their own.
    Box(
        crate::glass::panel(room, HEIGHT * 0.5 + AROUND, palette.sidebar_bg)
            .rounded_corners(HEIGHT * 0.5 + AROUND)
            .clip_to_bounds()
            .padding_vertical(AROUND),
        BoxSpec::new(),
        move || {
            let folders = Arc::clone(&folders);
            LazyRow(
                Modifier::empty().fill_max_width(),
                tabs,
                LazyRowSpec::new()
                    .content_padding(PaddingValues::symmetric(START, 0.0))
                    .horizontal_arrangement(LinearArrangement::SpacedBy(1.0)),
                move |scope| {
                    let keys = Arc::clone(&folders);
                    let tabs = Arc::clone(&folders);
                    scope.items(
                        LazyItems::new(folders.len())
                            .key(move |idx| u64::from(keys[idx].id.cast_unsigned())),
                        move |idx| {
                            let tab = tabs[idx].clone();
                            let id = tab.id;
                            FolderTabLabel(tab, idx == shown, palette, move || {
                                vm.get().on_select_folder(id);
                            });
                        },
                    );
                },
            );
            TabLens(
                TabRow {
                    tabs,
                    start: START,
                    height: HEIGHT,
                },
                pager,
                turn.hop.get(),
                palette,
            );
        },
    );
}

#[composable]
fn FolderTabLabel(
    tab: FolderTab,
    active: bool,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let ink = animateColorAsState(
        if active {
            palette.text_on_accent
        } else {
            palette.text_primary
        },
        colour_shift(),
        "tab ink",
    )
    .get();
    let light = Color(ink.0, ink.1, ink.2, 0.12);
    let place = Modifier::empty().height(HEIGHT);
    Row(
        touch
            .clickable(touch.wash(place, HEIGHT * 0.5, light), move |_: Point| {
                on_click();
            })
            .padding_symmetric(11.0, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                tab.title.clone(),
                touch.lift(Modifier::empty(), 0.07),
                text_style(
                    13.0,
                    if active {
                        FontWeight::SEMI_BOLD
                    } else {
                        FontWeight::MEDIUM
                    },
                    ink,
                ),
                single_line_options(),
            );
            if tab.unread_count > 0 && active {
                CountBadge(
                    tab.unread_count,
                    Color::from_rgba_u8(255, 255, 255, 64),
                    palette.text_on_accent,
                );
            }
        },
    );
}
