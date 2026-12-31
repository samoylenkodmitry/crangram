//! Reply navigation uses the lazy column's identity for each row. The indices change
//! when the client inserts history or receives a message.

use cranpose::{
    MutableState,
    prelude::{AnimateScroll, LazyListState, composable, mutableStateOf, rememberKeyed},
};

/// Only replies create return positions. Search and pin controls have their own navigation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum JumpOrigin {
    Reply,
    Navigation,
}

#[derive(Clone, Copy, PartialEq)]
struct Anchor {
    key: u64,
    offset: f32,
    // A jump outside the current comment window replaces the page.
    page: Option<i64>,
}

#[derive(Clone, Copy, PartialEq)]
struct PageRequest {
    id: i64,
    restore: Option<Anchor>,
    submitted: bool,
}

#[derive(Clone, Default, PartialEq)]
struct Trail {
    stops: Vec<Anchor>,
    requested: Option<(i64, Anchor)>,
    page: Option<PageRequest>,
}

/// The positions of the reader before each jump within one conversation.
#[derive(Clone, Copy)]
pub(crate) struct ReplyTrail {
    list: LazyListState,
    state: MutableState<Trail>,
}

/// A change of chat, topic or discussion starts a separate reading history.
#[composable]
pub(crate) fn rememberReplyTrail(
    target: impl PartialEq + 'static,
    list: LazyListState,
) -> ReplyTrail {
    let state = rememberKeyed(target, |_| mutableStateOf(Trail::default()));
    ReplyTrail { list, state }
}

impl ReplyTrail {
    // Animate only within reach of the current viewport. A distant reply can be
    // thousands of differently sized rows away, even within one loaded history.
    pub(crate) fn show_row(self, row: usize, offset: f32) {
        let nearby = self.list.with_layout_info_non_reactive(|layout| {
            let visible = &layout.visible_items_info;
            visible
                .iter()
                .any(|item| item.index.abs_diff(row) <= visible.len())
        });
        if nearby == Some(true) {
            self.list.animate_scroll_to_item(row, offset);
        } else {
            self.list.scroll_to_item(row, offset);
        }
    }

    fn anchor(self) -> Option<Anchor> {
        let first = self.list.first_visible_item_index_non_reactive();
        let offset = self.list.first_visible_item_scroll_offset_non_reactive();
        self.list.with_layout_info_non_reactive(|layout| {
            layout
                .visible_items_info
                .iter()
                .find(|item| item.index == first)
                .map(|item| Anchor {
                    key: item.key,
                    offset,
                    page: None,
                })
        })?
    }

    /// Save the position at tap time. The arrow appears only after a successful jump.
    pub(crate) fn request(self, id: i64, origin: JumpOrigin) {
        let anchor = match origin {
            JumpOrigin::Reply => self.anchor(),
            JumpOrigin::Navigation => None,
        };
        self.state.update(|trail| {
            trail.page = None;
            trail.requested = anchor.map(|a| (id, a));
        });
    }

    /// Retain only the location of the original page, never a copy of its messages.
    pub(crate) fn request_page(self, id: i64, source: i64) {
        let anchor = self.anchor();
        self.state.update(|trail| {
            trail.requested = anchor.map(|a| {
                (
                    id,
                    Anchor {
                        page: Some(source),
                        ..a
                    },
                )
            });
            trail.page = Some(PageRequest {
                id,
                restore: None,
                submitted: false,
            });
        });
    }

    pub(crate) fn page_target(self) -> Option<i64> {
        self.state.read(|trail| trail.page.map(|page| page.id))
    }

    /// A tap can arrive during automatic paging or while an earlier error is visible.
    pub(crate) fn begin_page(self, id: i64) -> bool {
        self.state.update(|trail| {
            if let Some(page) = &mut trail.page
                && page.id == id
                && !page.submitted
            {
                page.submitted = true;
                return true;
            }
            false
        })
    }

    pub(crate) fn page_failed(self) {
        self.state.update(|trail| {
            trail.requested = None;
            trail.page = None;
        });
    }

    /// Only a direct jump should highlight the destination. A return restores a reading position.
    pub(crate) fn page_loaded(
        self,
        id: i64,
        row: usize,
        locate: impl FnOnce(u64) -> Option<usize>,
    ) -> bool {
        let Some(request) = self
            .state
            .update(|trail| trail.page.take_if(|p| p.id == id))
        else {
            return false;
        };
        if let Some(anchor) = request.restore {
            self.list
                .scroll_to_item(locate(anchor.key).unwrap_or(row), anchor.offset);
            false
        } else {
            self.loaded(id, row);
            true
        }
    }

    /// A date or search result starts a new route even if a reply was loading.
    pub(crate) fn loaded(self, id: i64, row: usize) {
        let first = self.list.first_visible_item_index_non_reactive();
        self.state.update(|trail| {
            if let Some((target, anchor)) = trail.requested.take()
                && target == id
            {
                if (anchor.page.is_some() || first != row || anchor.offset > 0.0)
                    && trail.stops.last() != Some(&anchor)
                {
                    trail.stops.push(anchor);
                }
            } else {
                trail.stops.clear();
            }
        });
        self.show_row(row, 0.0);
    }

    /// The return arrow remains available even if the target is at the end of the list.
    pub(crate) fn can_return(self) -> bool {
        self.state.read(|trail| !trail.stops.is_empty())
    }

    /// Skip removed rows. The caller handles the usual newest-page action after the last stop.
    pub(crate) fn restore(self, locate: impl Fn(u64) -> Option<usize>) -> bool {
        let stop = self.state.update(|trail| {
            trail.requested = None;
            while let Some(anchor) = trail.stops.pop() {
                if let Some(id) = anchor.page {
                    trail.page = Some(PageRequest {
                        id,
                        restore: Some(anchor),
                        submitted: false,
                    });
                    return None;
                }
                if let Some(row) = locate(anchor.key) {
                    return Some((row, anchor.offset));
                }
            }
            None
        });
        if let Some((row, offset)) = stop {
            self.show_row(row, offset);
            return true;
        }
        self.page_target().is_some()
    }
}
