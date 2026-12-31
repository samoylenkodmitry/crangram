// Icons of one thin line, drawn on a grid of 24 units.

use cranpose::prelude::{
    Brush, Color, CornerRadii, DrawScope, DrawStyle, Path, Point, Rect, Size, Stroke, StrokeCap,
    StrokeJoin,
};

const GRID: f32 = 24.0;
const LINE: f32 = 1.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineIcon {
    Bubble,
    Hash,
    Megaphone,
    Question,
    Rocket,
    Briefcase,
    Cup,
    Sort,
    Plus,
    Bookmark,
    Cross,
}

/// One stroke of a pen.
#[derive(Clone, Copy)]
enum Pen {
    Move(f32, f32),
    Line(f32, f32),
    Curve(f32, f32, f32, f32, f32, f32),
    Close,
}

#[derive(Clone, Copy)]
enum Mark {
    Drawn(&'static [Pen]),
    Circle(f32, f32, f32),
    Dot(f32, f32, f32),
    // Left, top, width, height and the radius of the corners.
    Plate(f32, f32, f32, f32, f32),
}

use Mark::{Circle, Dot, Drawn, Plate};
use Pen::{Close as Z, Curve as C, Line as L, Move as M};

impl LineIcon {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Bubble => "Messages",
            Self::Hash => "General",
            Self::Megaphone => "News",
            Self::Question => "Questions",
            Self::Rocket => "Projects",
            Self::Briefcase => "Work",
            Self::Cup => "Small talk",
            Self::Sort => "Order of topics",
            Self::Plus => "New",
            Self::Bookmark => "Saved",
            Self::Cross => "Close",
        }
    }

    const fn marks(self) -> &'static [Mark] {
        match self {
            Self::Bubble => BUBBLE,
            Self::Hash => HASH,
            Self::Megaphone => MEGAPHONE,
            Self::Question => QUESTION,
            Self::Rocket => ROCKET,
            Self::Briefcase => BRIEFCASE,
            Self::Cup => CUP,
            Self::Sort => SORT,
            Self::Plus => PLUS,
            Self::Bookmark => BOOKMARK,
            Self::Cross => CROSS,
        }
    }

    pub(crate) fn draw(self, scope: &mut dyn DrawScope, colour: Color) {
        let unit = scope.size().width.min(scope.size().height) / GRID;
        if unit <= 0.0 {
            return;
        }
        let brush = Brush::solid(colour);
        let stroke = Stroke::new(LINE * unit)
            .with_cap(StrokeCap::Round)
            .with_join(StrokeJoin::Round);
        let at = |x: f32, y: f32| Point::new(x * unit, y * unit);
        for mark in self.marks() {
            match *mark {
                Drawn(pens) => {
                    let mut path = Path::new();
                    for pen in pens {
                        match *pen {
                            M(x, y) => path.move_to(at(x, y)),
                            L(x, y) => path.line_to(at(x, y)),
                            C(a, b, c, d, x, y) => path.cubic_to(at(a, b), at(c, d), at(x, y)),
                            Z => path.close(),
                        }
                    }
                    scope.draw_path(&path, brush.clone(), DrawStyle::Stroke(stroke));
                }
                Circle(x, y, radius) => {
                    scope.draw_circle_stroked(brush.clone(), at(x, y), radius * unit, stroke);
                }
                Dot(x, y, radius) => scope.draw_circle(brush.clone(), at(x, y), radius * unit),
                Plate(left, top, width, height, radius) => scope.draw_round_rect_at_stroked(
                    Rect::from_origin_size(
                        at(left, top),
                        Size {
                            width: width * unit,
                            height: height * unit,
                        },
                    ),
                    brush.clone(),
                    CornerRadii::uniform(radius * unit),
                    stroke,
                ),
            }
        }
    }
}

const BUBBLE: &[Mark] = &[Drawn(&[
    M(8.5, 3.5),
    L(15.5, 3.5),
    C(18.6, 3.5, 21.0, 5.9, 21.0, 9.0),
    L(21.0, 11.5),
    C(21.0, 14.6, 18.6, 17.0, 15.5, 17.0),
    L(11.0, 17.0),
    L(6.6, 20.6),
    L(6.6, 16.7),
    C(4.4, 15.9, 3.0, 13.9, 3.0, 11.5),
    L(3.0, 9.0),
    C(3.0, 5.9, 5.4, 3.5, 8.5, 3.5),
    Z,
])];

const HASH: &[Mark] = &[
    Drawn(&[M(9.4, 3.0), L(6.9, 21.0)]),
    Drawn(&[M(17.1, 3.0), L(14.6, 21.0)]),
    Drawn(&[M(4.0, 8.6), L(21.0, 8.6)]),
    Drawn(&[M(3.0, 15.4), L(20.0, 15.4)]),
];

const MEGAPHONE: &[Mark] = &[
    Drawn(&[
        M(4.2, 8.8),
        L(8.2, 8.8),
        L(18.0, 4.2),
        L(18.0, 19.0),
        L(8.2, 14.6),
        L(4.2, 14.6),
        C(3.4, 14.6, 2.8, 14.0, 2.8, 13.2),
        L(2.8, 10.2),
        C(2.8, 9.4, 3.4, 8.8, 4.2, 8.8),
        Z,
    ]),
    Drawn(&[M(8.2, 8.8), L(8.2, 14.6)]),
    Drawn(&[
        M(5.8, 14.8),
        L(6.9, 19.4),
        C(7.1, 20.3, 7.8, 20.9, 8.7, 20.9),
        C(9.8, 20.9, 10.6, 19.9, 10.3, 18.8),
        L(9.6, 15.6),
    ]),
    Drawn(&[M(20.9, 9.9), C(21.7, 11.0, 21.7, 12.6, 20.9, 13.7)]),
];

const QUESTION: &[Mark] = &[
    Drawn(&[
        M(6.4, 8.0),
        C(6.4, 5.0, 8.8, 2.9, 12.0, 2.9),
        C(15.2, 2.9, 17.6, 5.0, 17.6, 7.9),
        C(17.6, 10.3, 16.2, 11.4, 14.5, 12.5),
        C(12.8, 13.6, 12.0, 14.5, 12.0, 16.2),
    ]),
    Dot(12.0, 20.4, 1.25),
];

const ROCKET: &[Mark] = &[
    Drawn(&[
        M(21.2, 2.8),
        C(15.4, 2.9, 11.2, 5.4, 8.0, 10.9),
        L(13.1, 16.0),
        C(18.6, 12.8, 21.1, 8.6, 21.2, 2.8),
        Z,
    ]),
    Circle(15.2, 8.8, 1.8),
    Drawn(&[
        M(8.6, 9.9),
        L(5.4, 10.1),
        C(4.6, 10.2, 4.1, 10.5, 3.8, 11.2),
        L(2.8, 13.6),
        L(7.0, 13.4),
    ]),
    Drawn(&[
        M(14.1, 15.4),
        L(13.9, 18.6),
        C(13.8, 19.4, 13.5, 19.9, 12.8, 20.2),
        L(10.4, 21.2),
        L(10.6, 17.0),
    ]),
    Drawn(&[
        M(6.3, 15.7),
        C(4.5, 16.4, 3.5, 18.0, 3.2, 20.8),
        C(6.0, 20.5, 7.6, 19.5, 8.3, 17.7),
    ]),
];

const BRIEFCASE: &[Mark] = &[
    Plate(2.8, 7.2, 18.4, 13.0, 2.6),
    Drawn(&[
        M(8.4, 7.2),
        L(8.4, 5.6),
        C(8.4, 4.5, 9.1, 3.8, 10.2, 3.8),
        L(13.8, 3.8),
        C(14.9, 3.8, 15.6, 4.5, 15.6, 5.6),
        L(15.6, 7.2),
    ]),
    Drawn(&[
        M(2.8, 11.4),
        C(5.8, 13.3, 8.8, 14.2, 12.0, 14.2),
        C(15.2, 14.2, 18.2, 13.3, 21.2, 11.4),
    ]),
    Drawn(&[M(12.0, 13.0), L(12.0, 15.6)]),
];

const CUP: &[Mark] = &[
    Drawn(&[
        M(3.4, 10.4),
        L(17.0, 10.4),
        L(17.0, 15.6),
        C(17.0, 18.6, 15.0, 20.6, 12.0, 20.6),
        L(8.4, 20.6),
        C(5.4, 20.6, 3.4, 18.6, 3.4, 15.6),
        Z,
    ]),
    Drawn(&[
        M(17.0, 11.9),
        L(18.4, 11.9),
        C(20.2, 11.9, 21.5, 13.0, 21.5, 14.6),
        C(21.5, 16.2, 20.2, 17.3, 18.4, 17.3),
        L(16.8, 17.3),
    ]),
    Drawn(&[M(8.2, 3.2), C(7.2, 4.5, 9.2, 5.7, 8.2, 7.2)]),
    Drawn(&[M(12.2, 3.2), C(11.2, 4.5, 13.2, 5.7, 12.2, 7.2)]),
];

const SORT: &[Mark] = &[
    Drawn(&[M(7.8, 20.0), L(7.8, 4.2)]),
    Drawn(&[M(4.0, 8.0), L(7.8, 4.2), L(11.0, 7.4)]),
    Drawn(&[M(16.2, 4.0), L(16.2, 19.8)]),
    Drawn(&[M(13.0, 16.6), L(16.2, 19.8), L(20.0, 16.0)]),
];

const PLUS: &[Mark] = &[
    Drawn(&[M(12.0, 3.6), L(12.0, 20.4)]),
    Drawn(&[M(3.6, 12.0), L(20.4, 12.0)]),
];

const BOOKMARK: &[Mark] = &[Drawn(&[
    M(8.0, 3.4),
    L(16.0, 3.4),
    C(17.5, 3.4, 18.4, 4.3, 18.4, 5.8),
    L(18.4, 20.8),
    L(12.0, 15.8),
    L(5.6, 20.8),
    L(5.6, 5.8),
    C(5.6, 4.3, 6.5, 3.4, 8.0, 3.4),
    Z,
])];

const CROSS: &[Mark] = &[
    Drawn(&[M(4.4, 4.4), L(19.6, 19.6)]),
    Drawn(&[M(19.6, 4.4), L(4.4, 19.6)]),
];
