// The direction in which a conversation grows, and the rows of its list.

use cranpose::prelude::LazyListState;

// So many rows before the end of the loaded messages the next page is asked for.
const AHEAD: usize = 6;

/// Which end of a conversation holds still.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadingOrder {
    /// The first entry rests at the top. New ones follow below it.
    Down,
    /// The newest entry rests above the composer.
    Up,
}

/// The rows on the screen, first and last.
pub(crate) type VisibleRows = (usize, Option<usize>);

impl ReadingOrder {
    /// The row of an entry, or the entry of a row.
    pub(crate) fn swap(self, index: usize, total: usize) -> usize {
        match self {
            Self::Down => index,
            Self::Up => total - 1 - index,
        }
    }

    /// The row of the newest entry.
    pub(crate) fn newest_row(self, total: usize) -> usize {
        match self {
            Self::Down => total.saturating_sub(1),
            Self::Up => 0,
        }
    }

    /// The rows on the screen. The caller recomposes when they change.
    pub(crate) fn visible(list: LazyListState) -> VisibleRows {
        let last = list
            .with_layout_info(|info| info.visible_items_info.last().map(|item| item.index))
            .flatten();
        (list.first_visible_item_index(), last)
    }

    /// Whether the newest entry left the screen.
    pub(crate) fn away_from_newest(self, list: LazyListState) -> bool {
        match self {
            Self::Down => Self::visible(list)
                .1
                .is_some_and(|last| last + 1 < list.total_items_count()),
            Self::Up => list.first_visible_item_index() > 0,
        }
    }

    /// Whether the reader is at the newest of `total` entries or one entry before it.
    pub(crate) fn near_newest(self, list: LazyListState, total: usize) -> bool {
        match self {
            Self::Down => list
                .with_layout_info_non_reactive(|info| {
                    info.visible_items_info
                        .last()
                        .is_none_or(|item| item.index + 2 >= total)
                })
                .unwrap_or(true),
            Self::Up => list.first_visible_item_index_non_reactive() <= 1,
        }
    }

    pub(crate) fn wants_older(self, (first, last): VisibleRows, total: usize) -> bool {
        match self {
            Self::Down => first <= AHEAD && last.is_some(),
            Self::Up => first > 0 && total > 4 && last.is_some_and(|row| row + AHEAD >= total),
        }
    }

    pub(crate) fn wants_newer(self, (first, last): VisibleRows, total: usize) -> bool {
        match self {
            Self::Down => last.is_some_and(|row| row + AHEAD >= total),
            Self::Up => first <= AHEAD && last.is_some(),
        }
    }
}
