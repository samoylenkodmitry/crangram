//! Screens that a page covers from edge to edge. Nobody sees them, so they are not drawn.

use std::cell::OnceCell;

use cranpose::prelude::*;

use crate::tally::{AskFor, Tally, rememberTally};

/// The pages that lie at rest over a screen.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Cover(Tally);

impl Cover {
    /// Leaves out what `modifier` holds while a page covers it.
    pub(crate) fn hides(self, modifier: Modifier) -> Modifier {
        modifier.graphics_layer(move || GraphicsLayer {
            alpha: if self.0.is_asked() { 0.0 } else { 1.0 },
            ..Default::default()
        })
    }
}

#[composable]
pub(crate) fn rememberCover() -> Cover {
    Cover(rememberTally())
}

/// The cover of the screen that the pages of this part of the UI open over.
pub(crate) fn local_cover() -> CompositionLocal<Option<Cover>> {
    thread_local! {
        static COVER: OnceCell<CompositionLocal<Option<Cover>>> = const { OnceCell::new() };
    }
    COVER.with(|slot| slot.get_or_init(|| compositionLocalOf(|| None)).clone())
}

/// Tells the screen beneath that a page covers it as long as `is_at_rest`.
#[composable]
pub(crate) fn CoverBeneath(is_at_rest: bool) {
    let cover = local_cover().current();
    AskFor(cover.map(|Cover(pages)| pages), is_at_rest);
}
