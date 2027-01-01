//! The veil between the wallpaper and a list. It lies still while the screens over it slide.

use std::cell::OnceCell;

use cranpose::prelude::*;
use cranpose_animation::animateFloatAsState;

use crate::{
    glass::list_veil,
    motion::colour_shift,
    tally::{AskFor, Tally, rememberTally},
    theme::CrangramPalette,
};

fn local_veil() -> CompositionLocal<Option<Tally>> {
    thread_local! {
        static VEIL: OnceCell<CompositionLocal<Option<Tally>>> = const { OnceCell::new() };
    }
    VEIL.with(|slot| slot.get_or_init(|| compositionLocalOf(|| None)).clone())
}

/// Shows `screens` over one veil. It is there while one of them asks for it.
#[composable]
pub(crate) fn VeilUnder(palette: CrangramPalette, screens: impl Fn() + Clone + 'static) {
    let asked = rememberTally();
    let shown = animateFloatAsState(
        if asked.is_asked() { 1.0 } else { 0.0 },
        colour_shift(),
        "veil",
    );
    Box(
        Modifier::empty().fill_max_size(),
        BoxSpec::new(),
        move || {
            let veil = Modifier::empty()
                .fill_max_size()
                .graphics_layer(move || GraphicsLayer {
                    alpha: shown.get(),
                    ..Default::default()
                });
            Box(list_veil(veil, palette), BoxSpec::new(), || {});
            let screens = screens.clone();
            CompositionLocalProvider([local_veil().provides(Some(asked))], screens);
        },
    );
}

/// Puts a veil under `modifier`: the one beneath all screens, or its own where there is none.
#[composable]
pub(crate) fn veiled(modifier: Modifier, palette: CrangramPalette) -> Modifier {
    let shared = local_veil().current();
    AskFor(shared, true);
    if shared.is_some() {
        modifier
    } else {
        list_veil(modifier, palette)
    }
}
