// One row of the list of topics.

use crangram_client::{TopicHistory, model::ForumTopicSummary};
use cranpose::{prelude::*, text::FontWeight};

use crate::{
    icons::{IconKind, VectorIcon},
    line_icons::LineIcon,
    list_actions::context_actions,
    motion::{Entrance, LargeCountBadge, entering, rememberTouch},
    theme::{CrangramPalette, avatar_color, text_style},
    widgets::single_line_options,
};

/// The room before the title of a row.
pub(crate) const TITLE_START: f32 = START + ICON + GAP;
/// The room after the chevron of a row.
pub(crate) const END: f32 = 12.0;

const START: f32 = 22.0;
const ICON: f32 = 36.0;
const GAP: f32 = 24.0;
const RADIUS: f32 = 24.0;
const FIRST_SCREEN: usize = 14;

// Words of a title that name a well known kind of topic.
const SIGNS: [(LineIcon, &[&str]); 5] = [
    (
        LineIcon::Megaphone,
        &[
            "release",
            "news",
            "announce",
            "update",
            "анонс",
            "новост",
            "релиз",
        ],
    ),
    (
        LineIcon::Question,
        &[
            "question",
            "help",
            "support",
            "faq",
            "q&a",
            "вопрос",
            "помощ",
        ],
    ),
    (
        LineIcon::Rocket,
        &["showcase", "project", "launch", "demo", "проект"],
    ),
    (
        LineIcon::Briefcase,
        &["job", "work", "hiring", "career", "работ", "ваканс"],
    ),
    (
        LineIcon::Cup,
        &[
            "off topic",
            "off-topic",
            "offtopic",
            "random",
            "lounge",
            "coffee",
            "флуд",
            "болтал",
        ],
    ),
];

#[derive(Clone, PartialEq)]
enum TopicSign {
    Icon(LineIcon),
    // The first letter of the title in the colour of the topic.
    Letter(String, Color),
}

impl TopicSign {
    fn of(topic: &ForumTopicSummary) -> Self {
        if topic.id == TopicHistory::GENERAL {
            return Self::Icon(LineIcon::Hash);
        }
        let title = topic.title.to_lowercase();
        let known = SIGNS
            .iter()
            .find(|(_, words)| words.iter().any(|word| title.contains(word)));
        if let Some((icon, _)) = known {
            return Self::Icon(*icon);
        }
        let Some(letter) = topic.title.chars().find(|letter| letter.is_alphanumeric()) else {
            return Self::Icon(LineIcon::Hash);
        };
        let [_, red, green, blue] = topic.colour.to_be_bytes();
        let colour = if topic.colour == 0 {
            avatar_color(topic.id.to_le_bytes()[0])
        } else {
            Color::from_rgb_u8(red, green, blue)
        };
        Self::Letter(letter.to_uppercase().collect(), colour)
    }
}

/// What one row of the list shows.
#[derive(Clone, PartialEq)]
pub(crate) struct TopicLine {
    id: Option<i32>,
    sign: TopicSign,
    title: String,
    draft: Option<String>,
    preview: String,
    time: String,
    unread: u32,
    pinned: bool,
    muted: bool,
    closed: bool,
}

impl TopicLine {
    pub(crate) fn all_messages() -> Self {
        Self {
            id: None,
            sign: TopicSign::Icon(LineIcon::Bubble),
            title: "All messages".into(),
            draft: None,
            preview: "Every topic in one chat".into(),
            time: String::new(),
            unread: 0,
            pinned: false,
            muted: false,
            closed: false,
        }
    }

    pub(crate) fn of(topic: &ForumTopicSummary) -> Self {
        Self {
            id: Some(topic.id),
            sign: TopicSign::of(topic),
            title: topic.title.clone(),
            draft: topic
                .draft
                .as_deref()
                .map(str::trim)
                .filter(|draft| !draft.is_empty())
                .map(str::to_owned),
            preview: topic.preview.clone(),
            time: topic.time_label.clone(),
            unread: topic.unread_count,
            pinned: topic.pinned,
            muted: topic.muted,
            closed: topic.closed,
        }
    }

    fn description(&self) -> String {
        let mut label = self.title.clone();
        if self.pinned {
            label.push_str(", pinned");
        }
        if self.muted {
            label.push_str(", muted");
        }
        if self.closed {
            label.push_str(", closed");
        }
        if self.unread > 0 {
            use std::fmt::Write as _;
            let _ = write!(label, ", {} unread", self.unread);
        }
        label
    }

    fn tag(&self) -> String {
        match self.id {
            Some(id) => format!("forum-topic-{id}"),
            None => "forum-topic-all".into(),
        }
    }
}

#[composable]
pub(crate) fn TopicRow(
    at: usize,
    line: TopicLine,
    palette: CrangramPalette,
    on_menu: impl Fn(i32) + 'static,
    on_open: impl Fn(Option<i32>) + 'static,
) {
    let touch = rememberTouch();
    let light = if palette.is_dark {
        Color::from_rgba_u8(150, 214, 255, 42)
    } else {
        Color::from_rgba_u8(0, 120, 212, 34)
    };
    let place = if at < FIRST_SCREEN {
        entering(Modifier::empty(), Entrance::Row(at as u8))
    } else {
        Modifier::empty()
    };
    let id = line.id;
    let place = touch.wash(
        place
            .fill_max_width()
            .padding_symmetric(4.0, 1.0)
            .height_in(70.0, f32::INFINITY),
        RADIUS,
        light,
    );
    let place = match id {
        Some(topic) => context_actions(place, topic, "Topic actions", move || on_menu(topic)),
        None => place,
    };
    Row(
        touch
            .clickable(place, move |_: Point| {
                on_open(id);
            })
            .test_tag(line.tag())
            .content_description(line.description())
            .padding_each(START - 4.0, 5.0, END - 4.0, 5.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Sign(line.sign.clone(), palette);
            Spacer(Modifier::empty().width(GAP));
            let words = line.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                move || {
                    Title(words.clone(), palette);
                    Preview(words.clone(), palette);
                },
            );
            News(line.time.clone(), line.unread, line.muted, palette);
            VectorIcon(IconKind::ChevronRight, palette.text_primary, 22.0);
        },
    );
}

#[composable]
fn Sign(sign: TopicSign, palette: CrangramPalette) {
    Box(
        Modifier::empty().size_points(ICON, ICON),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || match &sign {
            TopicSign::Icon(icon) => {
                VectorIcon(IconKind::Line(*icon), palette.text_primary, 34.0);
            }
            TopicSign::Letter(letter, colour) => {
                let ink = crate::glass::mix(*colour, palette.text_primary, 0.35);
                Text(
                    letter.clone(),
                    Modifier::empty(),
                    text_style(27.0, FontWeight::MEDIUM, ink),
                );
            }
        },
    );
}

#[composable]
fn Title(line: TopicLine, palette: CrangramPalette) {
    Row(
        Modifier::empty(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                line.title.clone(),
                Modifier::empty().weight_with_fill(1.0, false),
                text_style(20.0, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            for (shown, icon) in [
                (line.muted, IconKind::Muted),
                (line.closed, IconKind::Lock),
                (line.pinned, IconKind::Pin),
            ] {
                if shown {
                    VectorIcon(icon, palette.text_muted, 14.0);
                }
            }
        },
    );
}

#[composable]
fn Preview(line: TopicLine, palette: CrangramPalette) {
    Row(
        Modifier::empty(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if line.draft.is_some() {
                Text(
                    "Draft:",
                    Modifier::empty(),
                    text_style(16.5, FontWeight::SEMI_BOLD, palette.danger_red),
                );
            }
            TextWithOptions(
                line.draft.clone().unwrap_or_else(|| line.preview.clone()),
                Modifier::empty().weight_with_fill(1.0, false),
                text_style(16.5, FontWeight::NORMAL, palette.text_secondary),
                single_line_options(),
            );
        },
    );
}

// The time of the last message over the count of new ones.
#[composable]
fn News(time: String, unread: u32, is_muted: bool, palette: CrangramPalette) {
    let fill = if is_muted {
        palette.badge_muted
    } else {
        palette.accent
    };
    Column(
        Modifier::empty().padding_each(8.0, 0.0, 4.0, 0.0),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(2.0))
            .horizontal_alignment(HorizontalAlignment::End),
        move || {
            if !time.is_empty() {
                Text(
                    time.clone(),
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            Box(
                Modifier::empty()
                    .height_in(if time.is_empty() { 0.0 } else { 26.0 }, f32::INFINITY),
                BoxSpec::new(),
                move || LargeCountBadge(unread, fill, palette.text_on_accent),
            );
        },
    );
}
