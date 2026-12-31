// The choice between a list of topics and tabs of topics.

use crangram_client::ForumTopicLayout;
use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::Handle;

use crate::{
    glass_sheet::GlassSheet,
    icons::{IconKind, VectorIcon},
    motion::rememberTouch,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::single_line_options,
};

const PICTURE: Size = Size::new(54.0, 68.0);

#[derive(PartialEq)]
struct Choice {
    layout: ForumTopicLayout,
    tag: &'static str,
    title: &'static str,
    note: &'static str,
}

const CHOICES: [Choice; 3] = [
    Choice {
        layout: ForumTopicLayout::VerticalList,
        tag: "forum-layout-vertical",
        title: "Topic list",
        note: "Browse topics in a list",
    },
    Choice {
        layout: ForumTopicLayout::TopTabs,
        tag: "forum-layout-top-tabs",
        title: "Tabs at top",
        note: "Switch topics above the chat",
    },
    Choice {
        layout: ForumTopicLayout::BottomStrip,
        tag: "forum-layout-bottom-strip",
        title: "Tabs at bottom",
        note: "Switch topics near your thumb",
    },
];

#[composable]
pub(crate) fn TopicLayoutSheet(
    active: ForumTopicLayout,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    GlassSheet(
        "Topic layout",
        "topic-layout-sheet",
        palette,
        move || vm.get().on_close_topic_layouts(),
        move || {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .padding_each(14.0, 0.0, 14.0, 14.0),
                ColumnSpec::new(),
                move || {
                    for choice in &CHOICES {
                        LayoutRow(choice, choice.layout == active, palette, vm);
                    }
                },
            );
        },
    );
}

#[composable]
fn LayoutRow(
    choice: &'static Choice,
    is_active: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let touch = rememberTouch();
    let layout = choice.layout;
    let place = Modifier::empty()
        .fill_max_width()
        .test_tag(choice.tag)
        .content_description(layout.label())
        .selectable(
            is_active,
            Some(SemanticsWidgetRole::RadioButton),
            move || {
                vm.get().on_set_forum_topic_layout(layout);
            },
        );
    Row(
        touch
            .wash(place, 24.0, palette.accent_text.with_alpha(0.12))
            .padding_symmetric(20.0, 11.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(32.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            LayoutPicture(layout, palette);
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    for (text, size, weight, ink) in [
                        (
                            choice.title,
                            20.0,
                            FontWeight::SEMI_BOLD,
                            palette.text_primary,
                        ),
                        (
                            choice.note,
                            16.0,
                            FontWeight::NORMAL,
                            palette.text_secondary,
                        ),
                    ] {
                        TextWithOptions(
                            text,
                            Modifier::empty(),
                            text_style(size, weight, ink),
                            single_line_options(),
                        );
                    }
                },
            );
            if is_active {
                VectorIcon(IconKind::Check, palette.accent_text, 28.0);
            }
        },
    );
}

// A small page: four lines with a dot, or three of them with tabs over or under them.
#[composable]
fn LayoutPicture(layout: ForumTopicLayout, palette: CrangramPalette) {
    let (ink, dots) = (palette.text_primary, palette.accent_text);
    Canvas(
        Modifier::empty().size(PICTURE).hide_from_accessibility(),
        move |scope| {
            const EDGE: f32 = 2.0;
            const LEFT: f32 = 12.0;
            const FIRST: f32 = 15.0;
            const STEP: f32 = 12.7;
            let page = Size::new(PICTURE.width - EDGE, PICTURE.height - EDGE);
            scope.draw_round_rect_at_stroked(
                Rect::from_origin_size(Point::new(EDGE * 0.5, EDGE * 0.5), page),
                Brush::solid(ink),
                CornerRadii::uniform(10.0),
                Stroke::new(EDGE),
            );
            let line = |width: f32| Stroke::new(width).with_cap(StrokeCap::Round);
            let tabs = match layout {
                ForumTopicLayout::VerticalList => None,
                ForumTopicLayout::TopTabs => Some(0),
                ForumTopicLayout::BottomStrip => Some(3),
            };
            for row in 0..4 {
                let y = FIRST + STEP * row as f32;
                if tabs == Some(row) {
                    for from in [LEFT, LEFT + 17.0] {
                        scope.draw_line(
                            Brush::solid(dots),
                            Point::new(from, y),
                            Point::new(from + 12.0, y),
                            line(4.4),
                        );
                    }
                    continue;
                }
                scope.draw_circle(Brush::solid(dots), Point::new(LEFT + 2.0, y), 3.3);
                scope.draw_line(
                    Brush::solid(ink.with_alpha(0.55)),
                    Point::new(LEFT + 10.0, y),
                    Point::new(PICTURE.width - LEFT, y),
                    line(2.4),
                );
            }
        },
    );
}
