//! How many parts of the UI ask for one thing at the moment.

use cranpose::{DisposableEffect, MutableState, prelude::*};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Tally(MutableState<u32>);

impl Tally {
    /// Whether anybody asks. A draw or a composition that reads it follows.
    pub(crate) fn is_asked(self) -> bool {
        self.0.get() > 0
    }
}

#[composable]
pub(crate) fn rememberTally() -> Tally {
    Tally(rememberMutableStateOf(|| 0))
}

/// Asks as long as this part of the UI is there and `is_on`.
#[composable]
pub(crate) fn AskFor(tally: Option<Tally>, is_on: bool) {
    DisposableEffect((is_on, tally.is_some()), move |scope| {
        let asked = tally.filter(|_| is_on);
        if let Some(Tally(count)) = asked {
            count.update(|count| *count += 1);
        }
        scope.on_dispose(move || {
            if let Some(Tally(count)) = asked {
                count.update(|count| *count -= 1);
            }
        })
    });
}
