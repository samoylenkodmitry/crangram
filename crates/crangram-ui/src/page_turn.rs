//! Pages that a swipe and a row of tabs turn together.

use std::{
    cell::{Cell, RefCell},
    hash::Hash,
    rc::Rc,
    sync::Arc,
};

use coroflow::FlowExt;
use cranpose::{LaunchedEffect, MutableState, prelude::*};
use cranpose_coroflow::{CollectFlow, snapshotFlow};

use crate::tab_lens::TabHop;

/// Which page shows, and how it turns to another one.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PageTurn {
    pub(crate) pager: PagerState,
    pub(crate) hop: MutableState<TabHop>,
}

/// Keeps the pager and the `active` tab on one page. `on_settled` learns the tab of a swipe that
/// comes to rest. A tab that becomes active in another way brings its page. The pager has already
/// moved on when the tab of its last page becomes active, so that gives it no command.
#[composable]
pub(crate) fn rememberPageTurn<T: Copy + Hash + PartialEq + 'static>(
    tabs: Arc<[T]>,
    active: T,
    on_settled: impl Fn(T) + 'static,
) -> PageTurn {
    let page = tabs.iter().position(|tab| *tab == active).unwrap_or(0);
    let pager = rememberPagerState(page);
    let hop = rememberMutableStateOf(TabHop::default);
    let shown_tabs = remember(|| RefCell::new(Arc::clone(&tabs)));
    let report = remember(|| Rc::new(Cell::new(None::<T>))).with(Rc::clone);
    let chosen = remember(|| Rc::new(Cell::new(active))).with(Rc::clone);
    chosen.set(active);

    LaunchedEffect((active, Arc::clone(&tabs)), {
        let same_tabs = shown_tabs.with(|shown| *shown.borrow() == tabs);
        if !same_tabs {
            shown_tabs.with(|shown| shown.replace(Arc::clone(&tabs)));
        }
        let report = Rc::clone(&report);
        async move |_| {
            let is_own = report.take() == Some(active);
            let from = pager.target_page();
            if from == page || (same_tabs && is_own) {
                return;
            }
            if same_tabs && from.abs_diff(page) == 1 {
                pager.animate_scroll_to_page(page);
                return;
            }
            pager.scroll_to_page(page);
            if same_tabs {
                hop.update(|hop| *hop = hop.next(from, page));
            }
        }
    });

    // The first page of each set of tabs is the active one already.
    let mut last = None;
    CollectFlow(
        Arc::clone(&tabs),
        snapshotFlow(move || pager.settled_page()).distinct_until_changed(),
        move |page| {
            if last.replace(page).is_some()
                && let Some(tab) = tabs.get(page)
            {
                if chosen.get() != *tab {
                    report.set(Some(*tab));
                }
                on_settled(*tab);
            }
        },
    );
    PageTurn { pager, hop }
}
