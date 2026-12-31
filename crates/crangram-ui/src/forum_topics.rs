// The page of a forum: its topics from top to bottom, under the header of the chat.

use std::sync::Arc;

use crangram_client::{
    EditTopicDraft, ForumManageState, ForumPaging, ForumTopicLayout, GeneralTopicVisibility,
    PinnedTopicMove, TopicAction, TopicClosedState, TopicHistory, TopicPinAction,
    model::{ChatId, ForumTopicSummary},
};
use cranpose::{
    liquid::LiquidScrollEdge,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, CornerRadii, LazyColumn,
        LazyColumnSpec, LazyItems, LazyListScope, LazyListState, LazyRow, LazyRowSpec,
        LinearArrangement, Modifier, PaddingValues, Point, Row, RowSpec, SemanticsWidgetRole, Text,
        TextWithOptions, VerticalAlignment, composable, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::Scaffold,
};
use cranpose_coroflow::Handle;

use crate::{
    forum_manage_dialog::{
        DeleteTopicConfirmDialog, ForumManageFloatingBar, ForumTopicEditorDialog, TopicEditorMode,
        TopicMutationAvailability,
    },
    icons::{IconKind, VectorIcon},
    list_actions::{ActionChip, QuickMenu, QuickMenuItem, context_actions},
    list_pane::{ListPane, list_inset, pane_room},
    motion::{CountBadge, Entrance, entering, rememberTouch},
    presentation::ChatViewModel,
    theme::{CrangramPalette, avatar_color, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, PillButton, single_line_options,
    },
};

const ROW_RADIUS: f32 = 18.0;
const ICON: f32 = 46.0;
const FIRST_SCREEN: usize = 14;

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
                    .padding_each(0.0, covered.top, 0.0, 4.0),
                ColumnSpec::new(),
                move || {
                    ForumLayoutBar(layout, palette, vm);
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
            Box(
                Modifier::empty().fill_max_size(),
                BoxSpec::new(),
                move || {
                    let topics = Arc::clone(&topics);
                    ListPane(list, 0, palette);
                    LazyColumn(
                        Modifier::empty()
                            .fill_max_size()
                            .padding_symmetric(list_inset(), 0.0),
                        list,
                        LazyColumnSpec::new().content_padding(PaddingValues::new(
                            padding.start,
                            padding.top + pane_room(),
                            padding.end,
                            padding.bottom,
                        )),
                        move |scope| {
                            let count = topics.len() + 1;
                            let keys = Arc::clone(&topics);
                            let rows = Arc::clone(&topics);
                            scope.items(
                                LazyItems::new(count).key(move |at| match at.checked_sub(1) {
                                    Some(topic) => u64::from(keys[topic].id.cast_unsigned()) + 1,
                                    None => 0,
                                }),
                                move |at| {
                                    let line = match at.checked_sub(1) {
                                        Some(topic) => TopicLine::of(&rows[topic], palette),
                                        None => TopicLine::all_messages(palette),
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
                                    if at + 1 < count {
                                        GlassHairline(palette, 68.0, 14.0);
                                    }
                                },
                            );
                            if matches!(paging, ForumPaging::Retry | ForumPaging::Loading) {
                                scope.item(move || ForumFooter(chat_id, paging, palette, vm));
                            }
                        },
                    );
                    crate::header_blur::HeaderBlur(padding.top, palette);
                    crate::header_blur::BarBlur(LiquidScrollEdge::Bottom, padding.bottom, palette);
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

#[composable]
fn ForumLayoutBar(active: ForumTopicLayout, palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    Row(
        crate::glass::floating_bar(Modifier::empty(), palette)
            .test_tag("forum-layout-bar")
            .padding(4.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            for (layout, label, tag) in [
                (
                    ForumTopicLayout::VerticalList,
                    "List",
                    "forum-layout-vertical",
                ),
                (ForumTopicLayout::TopTabs, "Top", "forum-layout-top-tabs"),
                (
                    ForumTopicLayout::BottomStrip,
                    "Bottom",
                    "forum-layout-bottom-strip",
                ),
            ] {
                let selected = active == layout;
                let room = Modifier::empty().weight(1.0);
                let surface = if selected {
                    crate::glass::accent_capsule(room, palette)
                } else {
                    room
                };
                Box(
                    surface
                        .test_tag(tag)
                        .content_description(layout.label())
                        .selectable(
                            selected,
                            Some(SemanticsWidgetRole::RadioButton),
                            move || vm.get().on_set_forum_topic_layout(layout),
                        )
                        .minimum_interactive_component_size(),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            label,
                            Modifier::empty(),
                            text_style(
                                13.5,
                                FontWeight::SEMI_BOLD,
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                            ),
                        );
                    },
                );
            }
        },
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

#[derive(Clone, PartialEq)]
enum TopicSign {
    Icon(IconKind),
    Letter(String),
}

/// What one row of the page shows.
#[derive(Clone, PartialEq)]
struct TopicLine {
    id: Option<i32>,
    sign: TopicSign,
    colour: Color,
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
    fn all_messages(palette: CrangramPalette) -> Self {
        Self {
            id: None,
            sign: TopicSign::Icon(IconKind::Menu),
            colour: palette.accent,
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

    fn of(topic: &ForumTopicSummary, palette: CrangramPalette) -> Self {
        let letter = if topic.id == TopicHistory::GENERAL {
            "#".to_owned()
        } else {
            topic
                .title
                .chars()
                .find(|letter| letter.is_alphanumeric())
                .map_or_else(|| "#".to_owned(), |letter| letter.to_uppercase().collect())
        };
        let [_, red, green, blue] = topic.colour.to_be_bytes();
        Self {
            id: Some(topic.id),
            sign: TopicSign::Letter(letter),
            colour: if topic.id == TopicHistory::GENERAL {
                palette.badge_muted
            } else if topic.colour == 0 {
                avatar_color(topic.id.to_le_bytes()[0])
            } else {
                Color::from_rgb_u8(red, green, blue)
            },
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
fn TopicRow(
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
    let place = place.fill_max_width().padding_symmetric(4.0, 1.0);
    let id = line.id;
    let place = touch.wash(place, ROW_RADIUS, light);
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
            .padding_symmetric(12.0, 9.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TopicIcon(line.sign.clone(), line.colour, palette);
            let line = line.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    TopicTitle(line.clone(), palette);
                    TopicPreview(line.clone(), palette);
                },
            );
        },
    );
}

#[composable]
fn TopicIcon(sign: TopicSign, colour: Color, palette: CrangramPalette) {
    let place = Modifier::empty()
        .size_points(ICON, ICON)
        .draw_behind(move |scope| {
            let fill = vec![crate::glass::lighter(colour, 0.24), colour];
            scope.draw_round_rect(
                Brush::vertical_gradient(fill, 0.0, ICON),
                CornerRadii::uniform(15.0),
            );
        });
    Box(
        place,
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || match &sign {
            TopicSign::Icon(kind) => VectorIcon(*kind, palette.text_on_accent, 22.0),
            TopicSign::Letter(letter) => {
                Text(
                    letter.clone(),
                    Modifier::empty(),
                    text_style(20.0, FontWeight::BOLD, palette.text_on_accent),
                );
            }
        },
    );
}

#[composable]
fn TopicTitle(line: TopicLine, palette: CrangramPalette) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                line.title.clone(),
                Modifier::empty().weight(1.0),
                text_style(15.5, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            if line.muted {
                VectorIcon(IconKind::Muted, palette.text_muted, 13.0);
            }
            if line.closed {
                VectorIcon(IconKind::Lock, palette.text_muted, 12.0);
            }
            if line.pinned {
                VectorIcon(IconKind::Pin, palette.text_muted, 12.0);
            }
            Text(
                line.time.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_muted),
            );
        },
    );
}

#[composable]
fn TopicPreview(line: TopicLine, palette: CrangramPalette) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if line.draft.is_some() {
                Text(
                    "Draft:",
                    Modifier::empty(),
                    text_style(13.0, FontWeight::SEMI_BOLD, palette.danger_red),
                );
            }
            TextWithOptions(
                line.draft.clone().unwrap_or_else(|| line.preview.clone()),
                Modifier::empty().weight(1.0),
                text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                single_line_options(),
            );
            CountBadge(
                line.unread,
                if line.muted {
                    palette.badge_muted
                } else {
                    palette.accent
                },
                palette.text_on_accent,
            );
        },
    );
}
