// The page of a forum: its topics from top to bottom, under the header of the chat.

mod alerts;

use std::sync::Arc;

use crangram_client::{
    EditTopicDraft, ForumManageState, ForumPaging, ForumTopicLayout, GeneralTopicVisibility,
    PinnedTopicMove, TopicAction, TopicClosedState, TopicHistory, TopicPinAction,
    model::{ChatId, ForumTopicSummary},
};
use cranpose::{
    prelude::{Box, BoxSpec, Column, ColumnSpec, Modifier, composable, rememberMutableStateOf},
    widgets::Scaffold,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    forum_manage_dialog::{
        DeleteTopicConfirmDialog, ForumManageFloatingBar, ForumTopicEditorDialog, TopicEditorMode,
        TopicMutationAvailability,
    },
    icons::IconKind,
    list_actions::{ActionChip, QuickMenu, QuickMenuItem},
    presentation::ChatViewModel,
    theme::CrangramPalette,
    topic_pages::{TopicLists, TopicPages, TopicPagesModel},
    topic_tabs::{OpenTopic, TopicTabs},
    widgets::{Callback, GlassHairline},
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
    lists: TopicLists,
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
    let alerts = rememberMutableStateOf(|| None::<(ChatId, i32)>);
    if let Some((owner, id)) = alerts.get()
        && owner == chat_id
        && let Some(row) = topics.iter().find(|row| row.id == id)
    {
        alerts::TopicAlertMenu(
            chat_id,
            id,
            row.title.clone(),
            palette,
            vm,
            Callback::new(move || alerts.set(None)),
        );
    }
    let editor = rememberMutableStateOf(|| None::<(ChatId, TopicEditorMode)>);
    let delete_confirm = rememberMutableStateOf(|| None::<(ChatId, i32, String)>);
    let pinned_ids: Vec<i32> = topics.iter().filter(|r| r.pinned).map(|r| r.id).collect();
    if let Some((owner, id)) = menu.get()
        && owner == chat_id
        && let Some(row) = topics.iter().find(|r| r.id == id)
    {
        let unread = row.unread_count > 0;
        let muted = row.muted;
        let alerts_state = vm.get().topic_alerts().collectAsStateWithLifecycle().get();
        let mute_override =
            row.mute_override || alerts_state.topic_alerts.contains_key(&(chat_id, id));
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
                QuickMenuItem(
                    IconKind::Speaker,
                    "Sound and previews",
                    palette,
                    move || {
                        menu.set(None);
                        vm.get().on_open_topic_alerts();
                        alerts.set(Some((chat_id, id)));
                    },
                );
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
                cranpose::prelude::key((chat_id, id), move || {
                    crate::dialog_snooze::SnoozeControls(
                        crate::dialog_snooze::SnoozeSurface::Topic,
                        snooze_until,
                        palette,
                        move |duration| run(TopicAction::Snooze(duration)),
                    )
                });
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
    let top_topics = Arc::clone(&topics);
    let bottom_topics = Arc::clone(&topics);
    Scaffold(
        crate::veil::veiled(Modifier::empty(), palette)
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
                        TopicTabs(
                            chat_id,
                            Arc::clone(&tabs),
                            OpenTopic::None,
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
                        TopicTabs(
                            chat_id,
                            Arc::clone(&tabs),
                            OpenTopic::None,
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
            TopicPages(
                TopicPagesModel {
                    chat_id,
                    topics: Arc::clone(&topics),
                    paging,
                    view,
                },
                lists,
                padding,
                palette,
                vm,
                move |topic| menu.set(Some((chat_id, topic))),
            );
        },
    );
}
