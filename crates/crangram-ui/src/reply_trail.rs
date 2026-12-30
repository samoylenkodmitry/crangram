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
}

#[derive(Clone, Default, PartialEq)]
struct Trail {
    stops: Vec<Anchor>,
    requested: Option<(i64, Anchor)>,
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
                })
        })?
    }

    /// Save the position at tap time. The arrow appears only after a successful jump.
    pub(crate) fn request(self, id: i64, origin: JumpOrigin) {
        let anchor = match origin {
            JumpOrigin::Reply => self.anchor(),
            JumpOrigin::Navigation => None,
        };
        self.state
            .update(|trail| trail.requested = anchor.map(|a| (id, a)));
    }

    /// A date or search result starts a new route even if a reply was loading.
    pub(crate) fn loaded(self, id: i64, row: usize) {
        let first = self.list.first_visible_item_index_non_reactive();
        self.state.update(|trail| {
            if let Some((target, anchor)) = trail.requested.take()
                && target == id
            {
                if (first != row || anchor.offset > 0.0) && trail.stops.last() != Some(&anchor) {
                    trail.stops.push(anchor);
                }
            } else {
                trail.stops.clear();
            }
        });
        self.list.animate_scroll_to_item(row, 0.0);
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
                if let Some(row) = locate(anchor.key) {
                    return Some((row, anchor.offset));
                }
            }
            None
        });
        if let Some((row, offset)) = stop {
            self.list.animate_scroll_to_item(row, offset);
            return true;
        }
        false
    }
}
