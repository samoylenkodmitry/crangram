//! A page that follows a finger off the screen.

use std::{cell::RefCell, rc::Rc, time::Duration};

use cranpose::{
    LaunchedEffect, ModalBackProgress, MutableState, delay,
    liquid::LiquidMotion,
    prelude::*,
    widgets::{DismissReason, local_popup_viewport},
    with_current_composer,
};
use cranpose_animation::{Animatable, Easing, tween};
use cranpose_navigation::SwipeBackArea;

const LEAVES_MILLIS: u64 = 200;
// A page that its owner keeps open comes back after this time.
const KEPT: Duration = Duration::from_millis(600);

/// How far the finger has carried a page to the right edge of the window, or to the left one in a
/// right-to-left layout.
#[derive(Clone)]
pub(crate) struct SwipeOut {
    way: Rc<RefCell<Animatable<f32>>>,
    shown: State<f32>,
    is_leaving: MutableState<bool>,
    // The room that the page has to cross.
    room: f32,
}

impl PartialEq for SwipeOut {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.way, &other.way) && self.room == other.room
    }
}

impl SwipeOut {
    /// Takes the place of a gesture from 0 to 1. Nothing means that the finger let the page go.
    pub(crate) fn follow(&self, progress: Option<f32>) {
        if self.is_leaving.get_non_reactive() {
            return;
        }
        let mut way = self.way.borrow_mut();
        match progress {
            Some(progress) => way.snapTo(progress),
            None => way.animateTo(0.0, LiquidMotion::snappy()),
        }
    }

    /// Carries a page that a finger has moved the rest of its way and then closes it. The answer
    /// is false for a page that stands in its place.
    pub(crate) fn leaves(&self) -> bool {
        let has_moved = self.shown.get_non_reactive() > 0.0;
        if has_moved {
            self.is_leaving.set(true);
        }
        has_moved
    }

    /// Whether the page closes itself for `reason`.
    pub(crate) fn answers(&self, reason: DismissReason) -> bool {
        reason == DismissReason::BackRequested && self.leaves()
    }

    /// The share of the page that is still in the window. A draw that reads it follows the page.
    pub(crate) fn left(&self) -> f32 {
        1.0 - self.shown.get()
    }

    pub(crate) fn carried(&self, modifier: Modifier) -> Modifier {
        let (shown, room) = (self.shown, self.room);
        modifier.graphics_layer(move || GraphicsLayer {
            translation_x: shown.get() * room,
            ..Default::default()
        })
    }
}

/// Lets a finger drag to the right from any place on `page` and moves `out` with it.
#[composable]
pub(crate) fn FollowsBackSwipe(out: SwipeOut, page: impl Fn() + 'static) {
    ModalBackProgress(move |progress| out.follow(progress));
    SwipeBackArea(Modifier::empty(), page);
}

/// `close` closes the page for good.
#[composable]
pub(crate) fn rememberSwipeOut(close: impl Fn() + 'static) -> SwipeOut {
    let close = rememberUpdatedState::<Rc<dyn Fn()>>(Rc::new(close));
    let is_leaving = rememberMutableStateOf(|| false);
    let way = remember(|| {
        let runtime = with_current_composer(|composer| composer.runtime_handle());
        Rc::new(RefCell::new(Animatable::new(0.0, runtime)))
    })
    .with(Rc::clone);
    let width = local_popup_viewport().current().get().width;
    let is_rtl = local_layout_direction().current().is_rtl();
    let shown = way.borrow().state();
    let out = SwipeOut {
        way: Rc::clone(&way),
        shown,
        is_leaving,
        room: if is_rtl { -width } else { width },
    };
    let leaves = is_leaving.get();
    LaunchedEffect(leaves, async move |_| {
        if !leaves {
            return;
        }
        way.borrow_mut()
            .animateTo(1.0, tween(LEAVES_MILLIS, Easing::LinearOutSlowInEasing));
        delay(Duration::from_millis(LEAVES_MILLIS)).await;
        (close.value())();
        delay(KEPT).await;
        way.borrow_mut().animateTo(0.0, LiquidMotion::snappy());
        is_leaving.set(false);
    });
    out
}
