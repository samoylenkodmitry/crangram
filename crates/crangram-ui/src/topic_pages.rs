//! The topics of a forum, one page for each filter. A swipe turns the page.

use std::sync::Arc;

use coroflow::FlowExt;
use crangram_client::{
    ForumPaging,
    model::{ChatId, ForumTopicSummary},
};
use cranpose::{MutableState, prelude::*, text::FontWeight};
use cranpose_coroflow::{CollectFlow, Handle, snapshotFlow};

use crate::{
    header_blur::{HeaderWords, ListGrows, ListVeil},
    page_turn::rememberPageTurn,
    presentation::{ChatViewModel, TopicFilter, TopicView},
    theme::{CrangramPalette, text_style},
    topic_heading::TopicHeading,
    topic_row::{TopicLine, TopicRow},
    widgets::{CrangramVerticalScrollbar, PillButton},
};

// The height of the heading before it is laid out.
const HEADING: f32 = 104.0;
const UNDER_HEADING: f32 = 20.0;

/// Where the list of each filter stands.
pub(crate) type TopicLists = [LazyListState; TopicFilter::ALL.len()];

#[composable]
pub(crate) fn rememberTopicLists() -> TopicLists {
    [
        rememberLazyListState(),
        rememberLazyListState(),
        rememberLazyListState(),
    ]
}

#[derive(Clone, PartialEq)]
pub(crate) struct TopicPagesModel {
    pub(crate) chat_id: ChatId,
    pub(crate) topics: Arc<[ForumTopicSummary]>,
    pub(crate) paging: ForumPaging,
    pub(crate) view: TopicView,
}

// The room around the rows of a page.
#[derive(Clone, Copy, PartialEq)]
struct PageRoom {
    padding: PaddingValues,
    heading: MutableState<Size>,
}

/// The heading stays in its place while the pages under it turn. It scrolls away with the rows.
#[composable]
pub(crate) fn TopicPages(
    model: TopicPagesModel,
    lists: TopicLists,
    padding: PaddingValues,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_menu: impl Fn(i32) + Copy + 'static,
) {
    let view = model.view;
    let turn = rememberPageTurn(TopicFilter::ALL.into(), view.filter, move |filter| {
        let view = vm.get().topic_view().value();
        if view.filter != filter {
            vm.get().on_view_topics(TopicView { filter, ..view });
        }
    });
    let pager = turn.pager;
    let heading = rememberMutableStateOf(|| Size::new(0.0, HEADING));
    let room = PageRoom { padding, heading };
    let safe_top = window_insets().safe_area.top;
    // The tab lights up as soon as its page is on the way.
    let shown = derivedStateOf(move || {
        let last = TopicFilter::ALL.len() - 1;
        TopicFilter::ALL[pager.target_page().min(last)]
    })
    .get();
    Box(
        Modifier::empty().fill_max_size(),
        BoxSpec::new(),
        move || {
            let pages = model.clone();
            let spec = PagerSpec {
                // The neighbours are ready before the finger moves.
                beyond_viewport_page_count: 1,
                ..PagerSpec::default()
            };
            HorizontalPager(
                Modifier::empty().fill_max_size(),
                pager,
                spec,
                TopicFilter::ALL.len(),
                move |page| {
                    let filter = TopicFilter::ALL[page];
                    TopicPage(
                        pages.clone(),
                        filter,
                        lists[page],
                        room,
                        palette,
                        vm,
                        on_menu,
                    );
                },
            );
            let unread = model
                .topics
                .iter()
                .filter(|topic| topic.unread_count > 0)
                .count();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .padding_each(0.0, padding.top, 0.0, 0.0)
                    .graphics_layer(move || GraphicsLayer {
                        translation_y: heading_top(pager, &lists, room),
                        ..Default::default()
                    }),
                BoxSpec::new(),
                move || {
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .report_size_state(heading)
                            .padding_symmetric(6.0, 0.0),
                        BoxSpec::new(),
                        move || TopicHeading(view, shown, unread, palette, vm),
                    );
                },
            );
            let list = lists[view.filter as usize];
            ListVeil(list, ListGrows::Down, HeaderWords::title(safe_top));
            CrangramVerticalScrollbar(
                list,
                palette,
                Modifier::empty().align(Alignment::CENTER_END).padding_each(
                    0.0,
                    padding.top,
                    0.0,
                    padding.bottom,
                ),
            );
        },
    );
}

// How far the heading has scrolled. Between two pages it stands between the places of both.
fn heading_top(pager: PagerState, lists: &TopicLists, room: PageRoom) -> f32 {
    let gone = -(room.heading.get().height + room.padding.top);
    let top = |page: f32| {
        lists
            .get(page as usize)
            .and_then(|list| {
                list.with_layout_info(|info| {
                    let first = info.visible_items_info.iter().find(|row| row.index == 0);
                    first.map(|row| row.offset)
                })
                .flatten()
            })
            .unwrap_or(gone)
    };
    let at = (pager.current_page() as f32 + pager.current_page_offset_fraction()).max(0.0);
    let (near, far) = (top(at.floor()), top(at.ceil()));
    near + (far - near) * at.fract()
}

#[composable]
fn TopicPage(
    model: TopicPagesModel,
    filter: TopicFilter,
    list: LazyListState,
    room: PageRoom,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_menu: impl Fn(i32) + Copy + 'static,
) {
    let TopicPagesModel {
        chat_id,
        topics,
        paging,
        view,
    } = model;
    let rows: Arc<[TopicPlace]> = TopicPlace::all(TopicView { filter, ..view }, &topics).into();
    // The room under the heading is the first item of the list.
    let last = rows.len();
    if let ForumPaging::More { after_topic } = paging
        && view.filter == filter
    {
        CollectFlow(
            (chat_id, after_topic, last),
            snapshotFlow(move || {
                list.with_layout_info(|info| {
                    info.visible_items_info
                        .last()
                        .is_some_and(|row| row.index >= last)
                })
                .unwrap_or_default()
            })
            .filter(|visible| *visible)
            .take(1),
            move |_| vm.get().on_load_more_topics(chat_id, paging),
        );
    }
    LazyColumn(
        Modifier::empty().fill_max_size(),
        list,
        LazyColumnSpec::new().content_padding(room.padding),
        move |scope| {
            scope.item(move || {
                let height = room.heading.get().height + UNDER_HEADING;
                Spacer(Modifier::empty().height(height));
            });
            let (keys, rows, topics) = (Arc::clone(&rows), Arc::clone(&rows), Arc::clone(&topics));
            scope.items(
                LazyItems::new(last).key(move |at| keys[at].key()),
                move |at| {
                    let line = match rows[at] {
                        TopicPlace::Everything => TopicLine::all_messages(),
                        TopicPlace::Topic { at, .. } => TopicLine::of(&topics[at]),
                    };
                    TopicRow(at, line, palette, on_menu, move |topic_id| {
                        vm.get().on_select_forum_topic(chat_id, topic_id);
                    });
                },
            );
            if matches!(paging, ForumPaging::Retry | ForumPaging::Loading) {
                scope.item(move || ForumFooter(chat_id, paging, palette, vm));
            } else if last == 0 {
                scope.item(move || NoTopics(filter, palette));
            }
        },
    );
}

/// One row of the list.
#[derive(Clone, Copy, PartialEq)]
enum TopicPlace {
    /// The messages of every topic.
    Everything,
    /// A topic, and its place among the loaded ones.
    Topic { id: i32, at: usize },
}

impl TopicPlace {
    fn all(view: TopicView, topics: &[ForumTopicSummary]) -> Vec<Self> {
        let everything = (view.filter == TopicFilter::All).then_some(Self::Everything);
        let topics = view.shown(topics).into_iter().map(|at| Self::Topic {
            id: topics[at].id,
            at,
        });
        everything.into_iter().chain(topics).collect()
    }

    fn key(self) -> u64 {
        match self {
            Self::Everything => 0,
            Self::Topic { id, .. } => u64::from(id.cast_unsigned()) + 1,
        }
    }
}

#[composable]
fn NoTopics(filter: TopicFilter, palette: CrangramPalette) {
    let text = match filter {
        TopicFilter::Pinned => "No pinned topics",
        TopicFilter::All | TopicFilter::Unread => "Every topic is read",
    };
    Text(
        text,
        Modifier::empty()
            .test_tag("no-topics")
            .padding_symmetric(12.0, 8.0),
        text_style(17.0, FontWeight::NORMAL, palette.text_secondary),
    );
}

#[composable]
fn ForumFooter(
    chat_id: ChatId,
    paging: ForumPaging,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 8.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if paging == ForumPaging::Retry {
                PillButton(
                    "Retry loading topics".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag("retry-forum-topics"),
                    move || vm.get().on_load_more_topics(chat_id, ForumPaging::Retry),
                );
            } else {
                Text(
                    "Loading topics…",
                    Modifier::empty().test_tag("loading-forum-topics"),
                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
        },
    );
}
