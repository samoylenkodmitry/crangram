// The heading over the topics of a forum: a filter, and the order of the rows.

use std::sync::Arc;

use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    line_icons::LineIcon,
    list_actions::{QuickMenu, QuickMenuItem},
    presentation::{ChatViewModel, TopicFilter, TopicOrder, TopicView},
    theme::{CrangramPalette, on_background, text_style},
    underline_tabs::{UnderlineTab, UnderlineTabs, UnderlineTabsSpec},
    widgets::Callback,
};

const FILTERS: [TopicFilter; 3] = [TopicFilter::All, TopicFilter::Unread, TopicFilter::Pinned];

const TABS: UnderlineTabsSpec = UnderlineTabsSpec {
    text: 20.0,
    height: 46.0,
    inset: 14.0,
    gap: 16.0,
    under: 0.0,
    start: 0.0,
};

/// `unread` is the number of topics with new messages.
#[composable]
pub(crate) fn TopicHeading(
    view: TopicView,
    unread: usize,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let ordering = rememberMutableStateOf(|| false);
    if ordering.get() {
        OrderMenu(view, palette, vm, move || ordering.set(false));
    }
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new(),
        move || {
            Text(
                "Topics",
                Modifier::empty()
                    .test_tag("topics-title")
                    .padding_each(10.0, 0.0, 10.0, 4.0),
                on_background(
                    text_style(38.0, FontWeight::BOLD, palette.text_primary),
                    palette,
                ),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let tabs: Arc<[UnderlineTab]> = FILTERS
                        .into_iter()
                        .map(|filter| tab(filter, unread))
                        .collect();
                    UnderlineTabs(
                        tabs,
                        FILTERS.iter().position(|filter| *filter == view.filter),
                        TABS,
                        palette,
                        Modifier::empty().weight(1.0),
                        move |at| {
                            vm.get().on_view_topics(TopicView {
                                filter: FILTERS[at],
                                ..view
                            });
                        },
                    );
                    VectorIconButtonWithModifier(
                        IconKind::Line(LineIcon::Sort),
                        IconButtonSpec::round(Color::TRANSPARENT, palette.text_primary, 52.0),
                        Modifier::empty().test_tag("topic-order"),
                        move || ordering.set(true),
                    );
                },
            );
        },
    );
}

fn tab(filter: TopicFilter, unread: usize) -> UnderlineTab {
    let (label, tag, count) = match filter {
        TopicFilter::All => ("All", "topic-filter-all", 0),
        TopicFilter::Unread => ("Unread", "topic-filter-unread", unread),
        TopicFilter::Pinned => ("Pinned", "topic-filter-pinned", 0),
    };
    UnderlineTab {
        label: label.into(),
        count: (count > 0).then_some(count),
        tag: tag.into(),
    }
}

#[composable]
fn OrderMenu(
    view: TopicView,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    close: impl Fn() + Copy + 'static,
) {
    QuickMenu(
        "Order of topics".into(),
        palette,
        Callback::new(close),
        move || {
            for (order, icon, label) in [
                (TopicOrder::Newest, IconKind::Clock, "Newest first"),
                (TopicOrder::Unread, IconKind::Unread, "Unread first"),
                (TopicOrder::Name, IconKind::Document, "By name"),
            ] {
                let icon = if view.order == order {
                    IconKind::Check
                } else {
                    icon
                };
                QuickMenuItem(icon, label, palette, move || {
                    vm.get().on_view_topics(TopicView { order, ..view });
                    close();
                });
            }
            QuickMenuItem(IconKind::Menu, "Topic layout", palette, move || {
                vm.get().on_open_topic_layouts();
                close();
            });
        },
    );
}
