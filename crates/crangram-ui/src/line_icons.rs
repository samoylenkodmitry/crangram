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
    People,
    Link,
    BubbleDots,
    TwoBubbles,
    Clipboard,
    Key,
    Sliders,
    Bell,
    BellOff,
    Folder,
    Globe,
    Disk,
    Robot,
    Star,
    Palette,
    Watch,
    Keyboard,
    PaperPlane,
    Waveform,
    PlusCircle,
    Person,
    Network,
    Door,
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
            Self::People => "People",
            Self::Link => "Links",
            Self::BubbleDots => "Message",
            Self::TwoBubbles => "Channels",
            Self::Clipboard => "Log",
            Self::Key => "Permissions",
            Self::Sliders => "Manage",
            Self::Bell => "Notifications",
            Self::BellOff => "Mute",
            Self::Folder => "Folders",
            Self::Globe => "Language",
            Self::Disk => "Storage",
            Self::Robot => "Bots",
            Self::Star => "Stars",
            Self::Palette => "Appearance",
            Self::Watch => "Watch",
            Self::Keyboard => "Keyboard",
            Self::PaperPlane => "Direct message",
            Self::Waveform => "Voice chat",
            Self::PlusCircle => "Add",
            Self::Person => "Profile",
            Self::Network => "Network",
            Self::Door => "Log out",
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
            Self::People => PEOPLE,
            Self::Link => LINK,
            Self::BubbleDots => BUBBLE_DOTS,
            Self::TwoBubbles => TWO_BUBBLES,
            Self::Clipboard => CLIPBOARD,
            Self::Key => KEY,
            Self::Sliders => SLIDERS,
            Self::Bell => BELL,
            Self::BellOff => BELL_OFF,
            Self::Folder => FOLDER,
            Self::Globe => GLOBE,
            Self::Disk => DISK,
            Self::Robot => ROBOT,
            Self::Star => STAR,
            Self::Palette => PALETTE,
            Self::Watch => WATCH,
            Self::Keyboard => KEYBOARD,
            Self::PaperPlane => PAPER_PLANE,
            Self::Waveform => WAVEFORM,
            Self::PlusCircle => PLUS_CIRCLE,
            Self::Person => PERSON,
            Self::Network => NETWORK,
            Self::Door => DOOR,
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

const PEOPLE: &[Mark] = &[
    Circle(9.0, 8.2, 3.5),
    Drawn(&[
        M(2.6, 19.6),
        C(2.6, 16.2, 5.2, 14.2, 9.0, 14.2),
        C(12.8, 14.2, 15.4, 16.2, 15.4, 19.6),
        Z,
    ]),
    Drawn(&[
        M(15.0, 4.9),
        C(17.1, 4.9, 18.5, 6.3, 18.5, 8.2),
        C(18.5, 10.1, 17.1, 11.5, 15.0, 11.5),
    ]),
    Drawn(&[
        M(17.2, 14.5),
        C(19.9, 15.1, 21.5, 16.9, 21.5, 19.6),
        L(18.6, 19.6),
    ]),
];

const LINK: &[Mark] = &[
    Drawn(&[
        M(10.2, 13.8),
        C(8.7, 12.3, 8.7, 10.1, 10.2, 8.6),
        L(13.9, 4.9),
        C(15.4, 3.4, 17.7, 3.4, 19.1, 4.9),
        C(20.6, 6.3, 20.6, 8.6, 19.1, 10.1),
        L(17.0, 12.2),
    ]),
    Drawn(&[
        M(13.8, 10.2),
        C(15.3, 11.7, 15.3, 13.9, 13.8, 15.4),
        L(10.1, 19.1),
        C(8.6, 20.6, 6.3, 20.6, 4.9, 19.1),
        C(3.4, 17.7, 3.4, 15.4, 4.9, 13.9),
        L(7.0, 11.8),
    ]),
];

const BUBBLE_DOTS: &[Mark] = &[
    Drawn(&[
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
    ]),
    Dot(8.2, 10.3, 1.1),
    Dot(12.0, 10.3, 1.1),
    Dot(15.8, 10.3, 1.1),
];

const TWO_BUBBLES: &[Mark] = &[
    Drawn(&[
        M(6.8, 3.4),
        L(11.6, 3.4),
        C(14.0, 3.4, 15.8, 5.2, 15.8, 7.6),
        C(15.8, 10.0, 14.0, 11.8, 11.6, 11.8),
        L(8.8, 11.8),
        L(5.0, 14.8),
        L(5.0, 11.4),
        C(3.5, 10.7, 2.6, 9.3, 2.6, 7.6),
        C(2.6, 5.2, 4.4, 3.4, 6.8, 3.4),
        Z,
    ]),
    Drawn(&[
        M(18.6, 9.2),
        C(20.3, 9.9, 21.4, 11.5, 21.4, 13.4),
        C(21.4, 15.1, 20.5, 16.6, 19.0, 17.3),
        L(19.0, 20.6),
        L(15.2, 17.6),
        L(12.6, 17.6),
        C(11.2, 17.6, 10.0, 17.0, 9.2, 15.9),
    ]),
];

const CLIPBOARD: &[Mark] = &[
    Plate(4.6, 4.4, 14.8, 16.8, 2.6),
    Plate(8.8, 2.6, 6.4, 3.8, 1.4),
    Drawn(&[M(8.6, 11.2), L(15.4, 11.2)]),
    Drawn(&[M(8.6, 15.6), L(13.4, 15.6)]),
];

const KEY: &[Mark] = &[
    Circle(15.4, 8.6, 5.4),
    Drawn(&[
        M(11.5, 12.5),
        L(3.4, 20.6),
        L(6.8, 20.6),
        L(6.8, 18.0),
        L(9.4, 18.0),
        L(9.4, 15.0),
    ]),
    Dot(16.8, 7.2, 1.2),
];

const SLIDERS: &[Mark] = &[
    Drawn(&[M(3.0, 6.6), L(13.2, 6.6)]),
    Drawn(&[M(18.0, 6.6), L(21.0, 6.6)]),
    Circle(15.6, 6.6, 2.3),
    Drawn(&[M(3.0, 12.0), L(5.4, 12.0)]),
    Drawn(&[M(10.2, 12.0), L(21.0, 12.0)]),
    Circle(7.8, 12.0, 2.3),
    Drawn(&[M(3.0, 17.4), L(11.6, 17.4)]),
    Drawn(&[M(16.4, 17.4), L(21.0, 17.4)]),
    Circle(14.0, 17.4, 2.3),
];

const BELL: &[Mark] = &[
    Drawn(&[
        M(12.0, 3.0),
        C(8.4, 3.0, 6.2, 5.6, 6.2, 9.0),
        C(6.2, 13.2, 5.2, 14.8, 3.8, 16.6),
        L(20.2, 16.6),
        C(18.8, 14.8, 17.8, 13.2, 17.8, 9.0),
        C(17.8, 5.6, 15.6, 3.0, 12.0, 3.0),
        Z,
    ]),
    Drawn(&[M(9.6, 19.6), C(10.6, 21.3, 13.4, 21.3, 14.4, 19.6)]),
];

const BELL_OFF: &[Mark] = &[
    Drawn(&[
        M(9.0, 3.7),
        C(9.9, 3.2, 10.9, 3.0, 12.0, 3.0),
        C(15.6, 3.0, 17.8, 5.6, 17.8, 9.0),
        C(17.8, 11.0, 18.0, 12.4, 18.4, 13.6),
    ]),
    Drawn(&[
        M(6.5, 7.0),
        C(6.3, 7.6, 6.2, 8.3, 6.2, 9.0),
        C(6.2, 13.2, 5.2, 14.8, 3.8, 16.6),
        L(16.0, 16.6),
    ]),
    Drawn(&[M(9.6, 19.6), C(10.6, 21.3, 13.4, 21.3, 14.4, 19.6)]),
    Drawn(&[M(4.2, 3.4), L(20.2, 20.0)]),
];

const FOLDER: &[Mark] = &[Drawn(&[
    M(3.0, 7.0),
    C(3.0, 5.6, 3.9, 4.6, 5.4, 4.6),
    L(9.2, 4.6),
    L(11.6, 7.2),
    L(18.6, 7.2),
    C(20.1, 7.2, 21.0, 8.1, 21.0, 9.6),
    L(21.0, 17.2),
    C(21.0, 18.7, 20.1, 19.6, 18.6, 19.6),
    L(5.4, 19.6),
    C(3.9, 19.6, 3.0, 18.7, 3.0, 17.2),
    Z,
])];

const GLOBE: &[Mark] = &[
    Circle(12.0, 12.0, 9.0),
    Drawn(&[M(3.0, 12.0), L(21.0, 12.0)]),
    Drawn(&[
        M(12.0, 3.0),
        C(8.4, 6.0, 8.4, 18.0, 12.0, 21.0),
        C(15.6, 18.0, 15.6, 6.0, 12.0, 3.0),
        Z,
    ]),
];

const DISK: &[Mark] = &[
    Drawn(&[
        M(4.0, 6.0),
        C(4.0, 2.2, 20.0, 2.2, 20.0, 6.0),
        C(20.0, 9.8, 4.0, 9.8, 4.0, 6.0),
        Z,
    ]),
    Drawn(&[
        M(4.0, 6.0),
        L(4.0, 18.0),
        C(4.0, 21.8, 20.0, 21.8, 20.0, 18.0),
        L(20.0, 6.0),
    ]),
    Drawn(&[M(4.0, 12.0), C(4.0, 15.8, 20.0, 15.8, 20.0, 12.0)]),
];

const ROBOT: &[Mark] = &[
    Plate(4.0, 7.6, 16.0, 12.4, 3.6),
    Drawn(&[M(12.0, 7.6), L(12.0, 4.4)]),
    Dot(12.0, 3.4, 1.4),
    Dot(9.0, 13.0, 1.4),
    Dot(15.0, 13.0, 1.4),
    Drawn(&[M(9.6, 16.8), L(14.4, 16.8)]),
];

const STAR: &[Mark] = &[Drawn(&[
    M(12.0, 2.9),
    L(14.8, 8.7),
    L(21.1, 9.6),
    L(16.5, 14.0),
    L(17.6, 20.4),
    L(12.0, 17.4),
    L(6.4, 20.4),
    L(7.5, 14.0),
    L(2.9, 9.6),
    L(9.2, 8.7),
    Z,
])];

const PALETTE: &[Mark] = &[
    Drawn(&[
        M(12.0, 3.0),
        C(6.8, 3.0, 3.0, 6.8, 3.0, 12.0),
        C(3.0, 17.2, 6.8, 21.0, 11.6, 21.0),
        C(13.4, 21.0, 14.0, 19.8, 13.4, 18.4),
        C(12.6, 16.6, 13.6, 15.2, 15.4, 15.2),
        L(17.6, 15.2),
        C(19.7, 15.2, 21.0, 13.8, 21.0, 11.6),
        C(21.0, 6.6, 17.0, 3.0, 12.0, 3.0),
        Z,
    ]),
    Dot(7.4, 11.4, 1.3),
    Dot(10.4, 7.2, 1.3),
    Dot(15.4, 7.8, 1.3),
];

const WATCH: &[Mark] = &[
    Plate(6.4, 6.4, 11.2, 11.2, 3.0),
    Drawn(&[M(9.0, 6.4), L(9.6, 2.8), L(14.4, 2.8), L(15.0, 6.4)]),
    Drawn(&[M(9.0, 17.6), L(9.6, 21.2), L(14.4, 21.2), L(15.0, 17.6)]),
    Drawn(&[M(12.0, 9.6), L(12.0, 12.2), L(13.8, 13.2)]),
];

const KEYBOARD: &[Mark] = &[
    Plate(2.4, 5.6, 19.2, 12.8, 2.8),
    Dot(6.6, 9.8, 1.0),
    Dot(10.2, 9.8, 1.0),
    Dot(13.8, 9.8, 1.0),
    Dot(17.4, 9.8, 1.0),
    Drawn(&[M(7.6, 14.4), L(16.4, 14.4)]),
];

const PAPER_PLANE: &[Mark] = &[
    Drawn(&[M(20.8, 3.2), L(3.0, 10.4), L(9.6, 13.6), L(13.2, 20.8), Z]),
    Drawn(&[M(9.6, 13.6), L(20.8, 3.2)]),
];

const WAVEFORM: &[Mark] = &[
    Drawn(&[M(4.0, 10.4), L(4.0, 13.6)]),
    Drawn(&[M(8.0, 7.2), L(8.0, 16.8)]),
    Drawn(&[M(12.0, 3.6), L(12.0, 20.4)]),
    Drawn(&[M(16.0, 7.2), L(16.0, 16.8)]),
    Drawn(&[M(20.0, 10.4), L(20.0, 13.6)]),
];

const PLUS_CIRCLE: &[Mark] = &[
    Circle(12.0, 12.0, 9.0),
    Drawn(&[M(12.0, 7.8), L(12.0, 16.2)]),
    Drawn(&[M(7.8, 12.0), L(16.2, 12.0)]),
];

const PERSON: &[Mark] = &[
    Circle(12.0, 8.0, 4.2),
    Drawn(&[
        M(4.0, 20.4),
        C(4.0, 16.4, 7.2, 14.2, 12.0, 14.2),
        C(16.8, 14.2, 20.0, 16.4, 20.0, 20.4),
        Z,
    ]),
];

const NETWORK: &[Mark] = &[
    Drawn(&[M(3.4, 8.2), L(20.6, 8.2)]),
    Drawn(&[M(16.4, 4.0), L(20.6, 8.2), L(16.4, 12.4)]),
    Drawn(&[M(20.6, 16.6), L(3.4, 16.6)]),
    Drawn(&[M(7.6, 12.4), L(3.4, 16.6), L(7.6, 20.8)]),
];

const DOOR: &[Mark] = &[
    Drawn(&[
        M(13.6, 3.6),
        L(6.6, 3.6),
        C(5.2, 3.6, 4.2, 4.6, 4.2, 6.0),
        L(4.2, 18.0),
        C(4.2, 19.4, 5.2, 20.4, 6.6, 20.4),
        L(13.6, 20.4),
    ]),
    Drawn(&[M(9.6, 12.0), L(20.8, 12.0)]),
    Drawn(&[M(16.6, 7.8), L(20.8, 12.0), L(16.6, 16.2)]),
];
