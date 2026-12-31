// The page of a forum: its topics from top to bottom, under the header of the chat.

use std::sync::Arc;

use coroflow::FlowExt;
use crangram_client::{
    EditTopicDraft, ForumManageState, ForumPaging, ForumTopicLayout, GeneralTopicVisibility,
    PinnedTopicMove, TopicAction, TopicClosedState, TopicHistory, TopicPinAction,
    model::{ChatId, ForumTopicSummary},
};
use cranpose::{
    liquid::LiquidScrollEdge,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LazyListState, LazyRow, LazyRowSpec, LinearArrangement, Modifier,
        PaddingValues, Text, composable, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::Scaffold,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, snapshotFlow};

use crate::{
    forum_manage_dialog::{
        DeleteTopicConfirmDialog, ForumManageFloatingBar, ForumTopicEditorDialog, TopicEditorMode,
        TopicMutationAvailability,
    },
    icons::IconKind,
    list_actions::{ActionChip, QuickMenu, QuickMenuItem},
    list_pane::{ListPane, PANE_OVER, list_inset},
    live_glass::is_clear,
    presentation::{ChatViewModel, TopicFilter, TopicView},
    theme::{CrangramPalette, text_style},
    topic_heading::TopicHeading,
    topic_row::{self, TopicLine, TopicRow},
    widgets::{Callback, CrangramVerticalScrollbar, GlassHairline, PillButton},
};

/// The parts of the page that the header and the edge of the screen cover.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CoveredEdges {
    pub(crate) top: f32,
    pub(crate) bottom: f32,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ForumTopicsModel {
    pub(crate) topics: Arc<[ForumTopicSummary]>,
    pub(crate) paging: ForumPaging,
    pub(crate) manage: ForumManageState,
    pub(crate) layout: ForumTopicLayout,
}

#[composable]
pub(crate) fn ForumTopicsPage(
    chat_id: ChatId,
    model: ForumTopicsModel,
    list: LazyListState,
    covered: CoveredEdges,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let ForumTopicsModel {
        topics,
        paging,
        manage,
        layout,
    } = model;
    let menu = rememberMutableStateOf(|| None::<(ChatId, i32)>);
    let editor = rememberMutableStateOf(|| None::<(ChatId, TopicEditorMode)>);
    let delete_confirm = rememberMutableStateOf(|| None::<(ChatId, i32, String)>);
    let pinned_ids: Vec<i32> = topics.iter().filter(|r| r.pinned).map(|r| r.id).collect();
    if let Some((owner, id)) = menu.get()
        && owner == chat_id
        && let Some(row) = topics.iter().find(|r| r.id == id)
    {
        let unread = row.unread_count > 0;
        let muted = row.muted;
        let mute_override = row.mute_override;
        let snooze_until = row.snooze_until;
        let pinned = row.pinned;
        let closed = row.closed;
        let is_general = id == TopicHistory::GENERAL;
        let pin_pos = pinned_ids.iter().position(|&pid| pid == id);
        let can_move_up = pin_pos.is_some_and(|p| p > 0);
        let can_move_down = pin_pos.is_some_and(|p| p + 1 < pinned_ids.len());
        let row_title = row.title.clone();
        QuickMenu(
            row.title.clone(),
            palette,
            Callback::new(move || menu.set(None)),
            move || {
                let run = move |action| {
                    vm.get().on_topic_action(chat_id, id, action);
                    menu.set(None);
                };
                QuickMenuItem(
                    if muted {
                        IconKind::Speaker
                    } else {
                        IconKind::Muted
                    },
                    if muted { "Unmute topic" } else { "Mute topic" },
                    palette,
                    move || {
                        run(if muted {
                            TopicAction::Unmute
                        } else {
                            TopicAction::Mute
                        });
                    },
                );
                if let Some(url) = vm.get().topic_link(chat_id, id) {
                    QuickMenuItem(IconKind::Copy, "Copy topic link", palette, move || {
                        cranpose::clipboard_session::clipboard_write_text(&url);
                        menu.set(None);
                    });
                }
                if unread {
                    QuickMenuItem(IconKind::DoubleCheck, "Mark as read", palette, move || {
                        run(TopicAction::MarkRead);
                    });
                }
                if mute_override {
                    QuickMenuItem(
                        IconKind::Refresh,
                        "Use group settings",
                        palette,
                        move || {
                            run(TopicAction::UseGroupSettings);
                        },
                    );
                }
                crate::dialog_snooze::SnoozeControls(
                    crate::dialog_snooze::SnoozeSurface::Topic,
                    snooze_until,
                    palette,
                    move |duration| run(TopicAction::Snooze(duration)),
                );
                let edit_title = row_title.clone();
                QuickMenuItem(IconKind::Edit, "Edit topic", palette, move || {
                    menu.set(None);
                    editor.set(Some((
                        chat_id,
                        TopicEditorMode::Edit {
                            topic_id: id,
                            initial_title: edit_title.clone(),
                        },
                    )));
                });
                QuickMenuItem(
                    IconKind::Pin,
                    if pinned { "Unpin topic" } else { "Pin topic" },
                    palette,
                    move || {
                        vm.get().on_pin_forum_topic(
                            chat_id,
                            id,
                            if pinned {
                                TopicPinAction::Unpin
                            } else {
                                TopicPinAction::Pin
                            },
                        );
                        menu.set(None);
                    },
                );
                if can_move_up {
                    QuickMenuItem(IconKind::OlderMatch, "Move pinned up", palette, move || {
                        vm.get()
                            .on_move_pinned_forum_topic(chat_id, id, PinnedTopicMove::Up);
                        menu.set(None);
                    });
                }
                if can_move_down {
                    QuickMenuItem(
                        IconKind::NewerMatch,
                        "Move pinned down",
                        palette,
                        move || {
                            vm.get()
                                .on_move_pinned_forum_topic(chat_id, id, PinnedTopicMove::Down);
                            menu.set(None);
                        },
                    );
                }
                QuickMenuItem(
                    IconKind::Lock,
                    if closed {
                        "Reopen topic"
                    } else {
                        "Close topic"
                    },
                    palette,
                    move || {
                        vm.get().on_edit_forum_topic(EditTopicDraft {
                            chat: chat_id,
                            topic_id: id,
                            title: None,
                            icon_emoji_id: None,
                            closed: Some(if closed {
                                TopicClosedState::Reopen
                            } else {
                                TopicClosedState::Close
                            }),
                            hidden: None,
                        });
                        menu.set(None);
                    },
                );
                if is_general {
                    QuickMenuItem(IconKind::EyeOff, "Hide General", palette, move || {
                        vm.get().on_edit_forum_topic(EditTopicDraft {
                            chat: chat_id,
                            topic_id: id,
                            title: None,
                            icon_emoji_id: None,
                            closed: None,
                            hidden: Some(GeneralTopicVisibility::Hide),
                        });
                        menu.set(None);
                    });
                } else {
                    let del_title = row_title.clone();
                    GlassHairline(palette, 10.0, 10.0);
                    ActionChip(
                        IconKind::Trash,
                        "Delete topic",
                        palette.danger_red,
                        move || {
                            menu.set(None);
                            delete_confirm.set(Some((chat_id, id, del_title.clone())));
                        },
                    );
                }
            },
        );
    }
    let availability = TopicMutationAvailability::from_state(&manage);
    if let Some((owner, mode)) = editor.get()
        && owner == chat_id
    {
        ForumTopicEditorDialog(
            chat_id,
            mode,
            availability,
            palette,
            vm,
            Callback::new(move || editor.set(None)),
        );
    }
    if let Some((owner, id, title)) = delete_confirm.get()
        && owner == chat_id
    {
        DeleteTopicConfirmDialog(
            chat_id,
            id,
            title,
            availability,
            palette,
            vm,
            Callback::new(move || delete_confirm.set(None)),
        );
    }
    let view = vm.get().topic_view().collectAsStateWithLifecycle().get();
    let rows: Arc<[TopicPlace]> = TopicPlace::all(view, &topics).into();
    let unread = topics.iter().filter(|topic| topic.unread_count > 0).count();
    // The heading is the first item of the list.
    let last = rows.len();
    if let ForumPaging::More { after_topic } = paging {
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
    let top_topics = Arc::clone(&topics);
    let bottom_topics = Arc::clone(&topics);
    Scaffold(
        crate::glass::list_veil(Modifier::empty(), palette)
            .fill_max_size()
            .test_tag("forum-topics"),
        move || {
            let tabs = Arc::clone(&top_topics);
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .padding_each(0.0, covered.top, 0.0, 0.0),
                ColumnSpec::new(),
                move || {
                    if layout == ForumTopicLayout::TopTabs {
                        ForumTopicTabStrip(
                            chat_id,
                            Arc::clone(&tabs),
                            "forum-top-tabs-strip",
                            palette,
                            vm,
                        );
                    }
                },
            );
        },
        move || {
            let tabs = Arc::clone(&bottom_topics);
            let actions = manage.clone();
            Column(
                Modifier::empty().fill_max_width(),
                ColumnSpec::new(),
                move || {
                    if layout == ForumTopicLayout::BottomStrip {
                        ForumTopicTabStrip(
                            chat_id,
                            Arc::clone(&tabs),
                            "forum-bottom-tabs-strip",
                            palette,
                            vm,
                        );
                    }
                    let bar = actions.clone();
                    Box(
                        Modifier::empty().fill_max_width(),
                        BoxSpec::new(),
                        move || {
                            ForumManageFloatingBar(
                                chat_id,
                                bar.clone(),
                                covered.bottom,
                                palette,
                                vm,
                                Callback::new(move || {
                                    editor.set(Some((chat_id, TopicEditorMode::Create)));
                                }),
                            );
                        },
                    );
                },
            );
        },
        move |padding| {
            let topics = Arc::clone(&topics);
            let rows = Arc::clone(&rows);
            Box(
                Modifier::empty().fill_max_size(),
                BoxSpec::new(),
                move || {
                    let topics = Arc::clone(&topics);
                    let rows = Arc::clone(&rows);
                    if last > 0 {
                        ListPane(list, 1, palette);
                    }
                    LazyColumn(
                        Modifier::empty()
                            .fill_max_size()
                            .padding_symmetric(list_inset(), 0.0),
                        list,
                        LazyColumnSpec::new().content_padding(PaddingValues::new(
                            padding.start,
                            padding.top,
                            padding.end,
                            padding.bottom + PANE_OVER,
                        )),
                        move |scope| {
                            scope.item(move || {
                                Box(
                                    Modifier::empty().padding_each(0.0, 0.0, 0.0, 14.0 + PANE_OVER),
                                    BoxSpec::new(),
                                    move || TopicHeading(view, unread, palette, vm),
                                );
                            });
                            let (keys, topics) = (Arc::clone(&rows), Arc::clone(&topics));
                            scope.items(
                                LazyItems::new(last).key(move |at| keys[at].key()),
                                move |at| {
                                    let line = match rows[at] {
                                        TopicPlace::Everything => TopicLine::all_messages(),
                                        TopicPlace::Topic { at, .. } => TopicLine::of(&topics[at]),
                                    };
                                    TopicRow(
                                        at,
                                        line,
                                        palette,
                                        move |id| menu.set(Some((chat_id, id))),
                                        move |topic_id| {
                                            vm.get().on_select_forum_topic(chat_id, topic_id);
                                        },
                                    );
                                    if at + 1 < last {
                                        GlassHairline(palette, topic_row::TITLE_START, topic_row::END);
                                    }
                                },
                            );
                            if matches!(paging, ForumPaging::Retry | ForumPaging::Loading) {
                                scope.item(move || ForumFooter(chat_id, paging, palette, vm));
                            } else if last == 0 {
                                scope.item(move || NoTopics(view.filter, palette));
                            }
                        },
                    );
                    crate::header_blur::HeaderBlur(padding.top, palette);
                    // One button over the rows is a glass of its own. A bar of tabs needs calm ground.
                    if layout == ForumTopicLayout::BottomStrip || !is_clear() {
                        crate::header_blur::BarBlur(
                            LiquidScrollEdge::Bottom,
                            padding.bottom,
                            palette,
                        );
                    }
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
fn ForumTopicTabStrip(
    chat_id: ChatId,
    topics: Arc<[ForumTopicSummary]>,
    tag: &'static str,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let scroll = rememberLazyListState();
    LazyRow(
        crate::glass::floating_bar(Modifier::empty(), palette)
            .test_tag(tag)
            .padding(4.0)
            .clip_to_bounds(),
        scroll,
        LazyRowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move |scope| {
            scope.item(move || {
                PillButton(
                    "All".to_owned(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag("forum-strip-all"),
                    move || vm.get().on_select_forum_topic(chat_id, None),
                );
            });
            let keys = Arc::clone(&topics);
            let items = Arc::clone(&topics);
            scope.items(
                LazyItems::new(items.len()).key(move |at| u64::from(keys[at].id.cast_unsigned())),
                move |at| {
                    let item = &items[at];
                    let id = item.id;
                    PillButton(
                        item.title.clone(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().test_tag(format!("forum-strip-topic-{id}")),
                        move || vm.get().on_select_forum_topic(chat_id, Some(id)),
                    );
                },
            );
        },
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
