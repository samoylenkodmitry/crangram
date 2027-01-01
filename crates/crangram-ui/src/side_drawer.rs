//! A page that a finger pulls aside. A menu lies under it.

use std::{cell::Cell, rc::Rc};

use cranpose::{
    AnchoredDraggableState, Axis, DraggableAnchors, NestedScroll, NestedScrollConnection,
    NestedScrollSource, prelude::*,
};

use crate::quiet_tap::QuietTap as _;

// The page leaves this much of itself on the screen.
const PAGE_LEFT: f32 = 76.0;
const WIDEST: f32 = 330.0;
// The menu comes along at a part of the way of the page.
const LAG: f32 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Closed,
    Open,
}

/// How far the page lies aside.
#[derive(Clone)]
pub(crate) struct Drawer {
    drag: AnchoredDraggableState<Place>,
    width: Rc<Cell<f32>>,
}

impl PartialEq for Drawer {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.width, &other.width)
    }
}

impl Drawer {
    fn new() -> Self {
        Self {
            drag: AnchoredDraggableState::new(
                Place::Closed,
                DraggableAnchors::new([(Place::Closed, 0.0), (Place::Open, WIDEST)]),
            ),
            width: Rc::new(Cell::new(WIDEST)),
        }
    }

    /// Slides the page aside.
    pub(crate) fn open(&self) {
        self.drag.animate_to(Place::Open);
    }

    /// Brings the page back.
    pub(crate) fn close(&self) {
        self.drag.animate_to(Place::Closed);
    }

    fn fit(&self, room: f32) {
        let width = (room - PAGE_LEFT).clamp(0.0, WIDEST);
        if (width - self.width.get()).abs() > 0.5 {
            self.width.set(width);
            self.drag.update_anchors(DraggableAnchors::new([
                (Place::Closed, 0.0),
                (Place::Open, width),
            ]));
        }
    }

    fn offset(&self) -> f32 {
        self.drag.offset().unwrap_or(0.0)
    }

    fn is_shown(&self) -> bool {
        self.offset() > 0.0
    }
}

/// The drawer of one page.
#[composable]
pub(crate) fn rememberDrawer() -> Drawer {
    remember(Drawer::new).with(Clone::clone)
}

/// Gives the drawer what a sideways drag on the page leaves.
struct Pull {
    drawer: Drawer,
    is_on: Rc<Cell<bool>>,
}

impl NestedScrollConnection for Pull {
    fn on_pre_scroll(&self, axis: Axis, available: f32, _: NestedScrollSource) -> f32 {
        // A page that lies aside comes back before its lists move.
        if axis == Axis::Horizontal && self.drawer.is_shown() {
            self.drawer.drag.dispatch_raw_delta(available)
        } else {
            0.0
        }
    }

    fn on_post_scroll(
        &self,
        axis: Axis,
        _: f32,
        available: f32,
        source: NestedScrollSource,
    ) -> f32 {
        if axis == Axis::Horizontal && source == NestedScrollSource::Drag && self.is_on.get() {
            self.drawer.drag.dispatch_raw_delta(available)
        } else {
            0.0
        }
    }

    fn on_pre_fling(&self, axis: Axis, velocity: f32) -> f32 {
        if axis != Axis::Horizontal || !self.drawer.is_shown() {
            return 0.0;
        }
        // The velocity is that of the scroll value, which runs against the finger.
        self.drawer.drag.settle(-velocity);
        velocity
    }
}

/// Shows `page`. A drag to the right that nothing on the page takes slides it aside and shows
/// `menu`, as long as `is_pulled` lets it.
#[composable]
pub(crate) fn SideDrawer(
    drawer: Drawer,
    is_pulled: bool,
    menu: impl Fn() + Clone + 'static,
    page: impl Fn() + Clone + 'static,
) {
    let is_on = remember(|| Rc::new(Cell::new(false))).with(Rc::clone);
    is_on.set(is_pulled);
    let pull = {
        let drawer = drawer.clone();
        remember(move || Rc::new(Pull { drawer, is_on }) as Rc<dyn NestedScrollConnection>)
            .with(Rc::clone)
    };
    let shown = {
        let drawer = drawer.clone();
        derivedStateOf(move || drawer.is_shown()).get()
    };
    let back = drawer.clone();
    BackHandler(shown, move || back.close());
    BoxWithConstraints(Modifier::empty().fill_max_size(), move |room| {
        drawer.fit(room.max_width().0);
        if shown {
            Under(drawer.clone(), menu.clone());
        }
        let (slides, page) = (drawer.clone(), page.clone());
        let pull = Rc::clone(&pull);
        // A page whose lists take no sideways drag takes it itself.
        let sheet = if is_pulled {
            Modifier::empty()
                .fill_max_size()
                .anchored_draggable(Axis::Horizontal, drawer.drag.clone())
        } else {
            Modifier::empty().fill_max_size()
        };
        Box(
            sheet.graphics_layer(move || GraphicsLayer {
                translation_x: slides.offset(),
                ..Default::default()
            }),
            BoxSpec::new(),
            move || NestedScroll(Rc::clone(&pull), page.clone()),
        );
        if shown {
            Aside(drawer.clone());
        }
    });
}

#[composable]
fn Under(drawer: Drawer, menu: impl Fn() + Clone + 'static) {
    let (drag, width) = (drawer.drag.clone(), drawer.width.get());
    Box(
        Modifier::empty()
            .width(width)
            .fill_max_height()
            .graphics_layer(move || {
                let open = (drawer.offset() / width.max(1.0)).clamp(0.0, 1.0);
                GraphicsLayer {
                    translation_x: (open - 1.0) * LAG * width,
                    alpha: open,
                    ..Default::default()
                }
            })
            .anchored_draggable(Axis::Horizontal, drag)
            .test_tag("side-drawer"),
        BoxSpec::new(),
        menu,
    );
}

// What is left of the page on the screen brings it back.
#[composable]
fn Aside(drawer: Drawer) {
    let (place, drag) = (drawer.clone(), drawer.drag.clone());
    Box(
        Modifier::empty()
            .fill_max_size()
            .offset_with(move || Point::new(place.offset(), 0.0))
            .anchored_draggable(Axis::Horizontal, drag)
            .quiet_tap(move |_| drawer.close())
            .content_description("Close menu")
            .test_tag("side-drawer-close"),
        BoxSpec::new(),
        || {},
    );
}
