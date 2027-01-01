// The rows of one list of chats: a folder or the results of a search.

use std::{
    cell::Cell,
    collections::BTreeSet,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

use coroflow::{FlowExt, MainScope};
use crangram_client::model::{ChatId, ConnectionStatus, DialogSummary, FolderTab, SearchPhase};
use cranpose::{
    AsyncImage, Axis, ImageRequest, MutableState, NestedScroll, NestedScrollConnection,
    NestedScrollSource,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, ContentScale, DragAndDropTarget,
        DragHover, DroppedData, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LazyListState, LinearArrangement, Modifier, PaddingValues, Point, RoundedCornerShape, Row,
        RowSpec, SwipeDismissDirection, SwipeToDismiss, SwipeToDismissSpec, Text, TextWithOptions,
        VerticalAlignment, composable, key, local_focus_manager, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, snapshotFlow};

use crate::{
    bubble_avatar::{ListAvatar, SavedAvatar},
    chat_swipe_prefs::{ChatSwipeBackground, effective_row_swipe_direction, run_chat_swipe_action},
    data::{ChatSwipeAction, FolderLabel, FolderTags},
    drop_handler::{dropped_text_payload, send_dropped_items},
    header_blur::ReportCover,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    message_view::MessagePaneDrop,
    motion::{
        CountBadge, Entrance, RowOrder, TypingDots, entering, gliding, rememberPresence,
        rememberTouch,
    },
    presentation::{ChatList, DialogListViewModel, ListPlace},
    theme::{CrangramPalette, text_style},
    widgets::{
        AvatarSpec, CrangramVerticalScrollbar, GlassHairline, PillButton, content_image_key,
        single_line_options,
    },
};

const FIRST_SCREEN: usize = 14;
const ROW_RADIUS: f32 = 18.0;
const AVATAR: f32 = 46.0;
/// The room beside a row. Two folders that lie side by side in a swipe keep no wide gap.
pub(crate) const ROW_EDGE: f32 = 10.0;
/// The names of the chats start here.
pub(crate) const NAMES_AT: f32 = 66.0;
// The light of a chosen row ends this far from the edge of the pane.
const SELECTION_GAP: f32 = 2.0;
// The last row can rise over the button that starts a chat.
const UNDER_LAST: f32 = 84.0;
// A list scrolled further than this holds its rows.
const HELD_AFTER: f32 = 24.0;
// A list that moves further than this takes the focus from the search field.
const FOCUS_SLOP: f32 = 6.0;
const ARCHIVE_REVEAL_PULL_DP: f32 = 48.0;
const ARCHIVE_OPEN_PULL_DP: f32 = 84.0;
const ARCHIVE_MAX_PULL_DP: f32 = 108.0;

struct ArchivePullConnection {
    list: LazyListState,
    pull_dp: MutableState<f32>,
    vm: Handle<DialogListViewModel>,
    enabled: Cell<bool>,
    hidden: Cell<bool>,
}

impl NestedScrollConnection for ArchivePullConnection {
    fn on_pre_scroll(&self, axis: Axis, available: f32, _source: NestedScrollSource) -> f32 {
        if !self.enabled.get() || axis != Axis::Vertical || available >= 0.0 {
            return 0.0;
        }
        let current = self.pull_dp.get_non_reactive();
        if current <= 0.0 {
            return 0.0;
        }
        let consumed = available.max(-current);
        self.pull_dp.set((current + consumed).max(0.0));
        consumed
    }

    fn on_post_scroll(
        &self,
        axis: Axis,
        consumed: f32,
        available: f32,
        source: NestedScrollSource,
    ) -> f32 {
        if axis != Axis::Vertical
            || !matches!(source, NestedScrollSource::Drag | NestedScrollSource::Wheel)
        {
            return 0.0;
        }
        if consumed != 0.0 {
            self.vm.get().on_clear_search_row();
        }
        if !self.enabled.get() || available <= 0.0 {
            return 0.0;
        }
        let at_start = self.list.first_visible_item_index_non_reactive() == 0
            && self.list.first_visible_item_scroll_offset_non_reactive() <= 1.0;
        if !at_start {
            return 0.0;
        }
        let current = self.pull_dp.get_non_reactive();
        let next = (current + available * 0.65).min(ARCHIVE_MAX_PULL_DP);
        if source == NestedScrollSource::Wheel
            && self.hidden.get()
            && next >= ARCHIVE_REVEAL_PULL_DP
        {
            self.pull_dp.set(0.0);
            self.vm.get().on_set_archive_hidden(false);
            self.list.scroll_to_item(0, 0.0);
            return available;
        }
        self.pull_dp.set(next);
        available
    }

    fn on_pre_fling(&self, axis: Axis, velocity: f32) -> f32 {
        if !self.enabled.get() || axis != Axis::Vertical {
            return 0.0;
        }
        let pulled = self.pull_dp.get_non_reactive();
        if pulled <= 0.0 {
            return 0.0;
        }
        self.pull_dp.set(0.0);
        if self.hidden.get() && pulled >= ARCHIVE_REVEAL_PULL_DP {
            self.vm.get().on_set_archive_hidden(false);
            self.list.scroll_to_item(0, 0.0);
            return velocity;
        }
        if !self.hidden.get() && pulled >= ARCHIVE_OPEN_PULL_DP {
            self.vm.get().on_select_folder(1);
            return velocity;
        }
        0.0
    }
}

/// What one list shows.
#[derive(Clone, PartialEq)]
pub(crate) struct DialogRowsSpec {
    pub(crate) folder_tags: FolderTags,
    pub(crate) list: ChatList,
    pub(crate) chats: Arc<[DialogSummary]>,
    pub(crate) placements: Arc<Vec<crangram_client::SponsoredPeer>>,
    pub(crate) hits: Arc<Vec<crangram_client::GlobalHit>>,
    pub(crate) next: Option<crangram_client::GlobalCursor>,
    /// The archive has a row over the other chats.
    pub(crate) archive: Option<FolderTab>,
    pub(crate) has_more: bool,
    pub(crate) loading: bool,
    /// How far the search is, in a list of results.
    pub(crate) search: Option<SearchPhase>,
    pub(crate) connection: ConnectionStatus,
    /// Whether the list is the one in front.
    pub(crate) is_shown: bool,
}

/// What the lists of the pane share.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct DialogRowsContext {
    /// Whether rows lie under the header.
    pub(crate) is_covered: MutableState<bool>,
    /// The room under the header.
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    pub(crate) active_chat: Option<ChatId>,
    pub(crate) search_index: Option<usize>,
    pub(crate) introduced: MutableState<bool>,
    pub(crate) quick_actions: MutableState<Option<DialogSummary>>,
    pub(crate) selected_chats: MutableState<BTreeSet<ChatId>>,
    pub(crate) palette: CrangramPalette,
    pub(crate) drop: MessagePaneDrop,
    pub(crate) drop_scope: Handle<MainScope>,
    pub(crate) vm: Handle<DialogListViewModel>,
    pub(crate) swipe_right: ChatSwipeAction,
    pub(crate) swipe_left: ChatSwipeAction,
    pub(crate) available_swipe: Option<SwipeDismissDirection>,
}

// Rows scroll behind both floating bars. Measure the visible space between them.
fn reveal_search_row(list: LazyListState, index: usize) {
    let delta = list
        .with_layout_info_non_reactive(|info| {
            let row = info
                .visible_items_info
                .iter()
                .find(|item| item.index == index)?;
            let bottom = info.viewport_end_offset - info.after_content_padding;
            Some(if row.offset < 0.0 {
                -row.offset
            } else {
                (bottom - row.offset - row.size).min(0.0)
            })
        })
        .flatten();
    match delta {
        None => list.scroll_to_item(index, 0.0),
        Some(shift) if shift != 0.0 => {
            list.dispatch_scroll_delta(shift);
        }
        Some(_) => {}
    }
}

/// A list of chats that comes back to the place where the reader left it.
#[composable]
pub(crate) fn DialogRows(spec: DialogRowsSpec, ctx: DialogRowsContext) {
    let DialogRowsContext { palette, vm, .. } = ctx;
    let which = spec.list;
    let is_shown = spec.is_shown;
    let list = remember(move || {
        let place = vm.get().place_of(which);
        LazyListState::new(place.row, place.offset)
    })
    .with(|list| *list);
    // The results of another query start at the top.
    if which == ChatList::Search {
        if ctx.search_index.is_none() && vm.get().place_of(which) == ListPlace::default() {
            list.scroll_to_item(0, 0.0);
        }
        if let Some(index) = ctx.search_index {
            // The keyboard and rotation can shrink the usable viewport without
            // changing selection. Scrolling alone must not trigger another jump.
            CollectFlow(
                index,
                snapshotFlow(move || {
                    list.with_layout_info(|info| {
                        info.viewport_end_offset - info.after_content_padding
                    })
                })
                .distinct_until_changed(),
                move |height| {
                    if height.is_some_and(|h| h > 0.0) {
                        reveal_search_row(list, index);
                    }
                },
            );
        }
    }

    let focus_manager = local_focus_manager().current();
    let last_place = remember(|| Rc::new(Cell::new(None::<ListPlace>))).with(Rc::clone);
    CollectFlow(
        (),
        snapshotFlow(move || ListPlace {
            row: list.first_visible_item_index(),
            offset: list.first_visible_item_scroll_offset(),
        })
        .distinct_until_changed(),
        move |place| {
            vm.get().on_list_scrolled(which, place);
            if let Some(last) = last_place.replace(Some(place))
                && (which != ChatList::Search || vm.get().search_row().value().is_none())
                && (last.row != place.row || (last.offset - place.offset).abs() >= FOCUS_SLOP)
            {
                let _ = focus_manager.clear_focus();
            }
        },
    );

    let total = spec.chats.len() + spec.hits.len();
    let next = spec.next;
    let asked_at = remember(|| Rc::new(Cell::new(None::<usize>))).with(Rc::clone);
    let wants_more = spec.has_more && !spec.loading;
    CollectFlow(
        (wants_more, total, next),
        snapshotFlow(move || {
            list.with_layout_info(|info| info.visible_items_info.last().map(|item| item.index))
                .flatten()
        })
        .distinct_until_changed(),
        move |last_row| {
            let near_end = match last_row {
                Some(row) => row.saturating_add(10) >= total,
                None => total < 16,
            };
            if wants_more && near_end {
                if let Some(cursor) = next {
                    vm.get().on_more_results(cursor);
                } else if which != ChatList::Search && asked_at.replace(Some(total)) != Some(total)
                {
                    vm.get().on_load_more_dialogs();
                }
            }
        },
    );

    // A list keeps its first row in place when the order changes. At the top the reader wants to
    // see what came first instead, so the list stays at its start.
    let at_top = list.first_visible_item_index_non_reactive() == 0
        && list.first_visible_item_scroll_offset_non_reactive() < HELD_AFTER;
    let order = if at_top {
        RowOrder::Moves
    } else {
        RowOrder::Held
    };
    let first = spec.chats.first().map(|dialog| dialog.id);
    let last_first = remember(|| Cell::new(first));
    if last_first.with(|last| last.replace(first)) != first && at_top {
        list.scroll_to_item(0, 0.0);
    }

    let archive_hidden = vm
        .get()
        .archive_hidden()
        .collectAsStateWithLifecycle()
        .get();
    let last_archive_hidden = remember(|| Cell::new(archive_hidden));
    if last_archive_hidden.with(|prev| prev.replace(archive_hidden)) && !archive_hidden {
        // Revealing the hidden archive banner inserts it at index 0 above the first chat;
        // reset to index 0 so it sits cleanly below the floating header rather than tucked under it.
        list.scroll_to_item(0, 0.0);
    }
    let archive_pull_dp = rememberMutableStateOf(|| 0.0f32);
    let pull_enabled = spec.list == ChatList::Folder(0) && spec.archive.is_some();
    let pull_conn = remember(move || {
        Rc::new(ArchivePullConnection {
            list,
            pull_dp: archive_pull_dp,
            vm,
            enabled: Cell::new(pull_enabled),
            hidden: Cell::new(archive_hidden),
        })
    })
    .with(Rc::clone);
    pull_conn.enabled.set(pull_enabled);
    pull_conn.hidden.set(archive_hidden);
    if !pull_enabled && archive_pull_dp.get_non_reactive() > 0.0 {
        archive_pull_dp.set(0.0);
    }

    if total == 0 && spec.archive.is_none() {
        Column(
            Modifier::empty()
                .fill_max_size()
                .padding_each(0.0, ctx.top, 0.0, ctx.bottom),
            ColumnSpec::new(),
            move || {
                EmptyDialogsState(spec.list, spec.search, &spec.connection, palette);
            },
        );
        return;
    }
    let visible_archive = if archive_hidden {
        None
    } else {
        spec.archive.clone()
    };
    let pull_archive = spec.archive.clone();
    let pulled = archive_pull_dp.get();
    let pane = rememberMutableStateOf(|| cranpose::prelude::Rect::EMPTY);
    let area = crate::sponsored::Viewport {
        pane,
        top: ctx.top,
        bottom: ctx.bottom,
        visible: spec.list == ChatList::Search,
    };
    let surface = Modifier::empty().fill_max_size();
    Box(
        if spec.list == ChatList::Search {
            surface.report_window_rect_state(pane)
        } else {
            surface
        },
        BoxSpec::new(),
        move || {
            let spec = spec.clone();
            let visible_archive = visible_archive.clone();
            let pull_conn_for_list = Rc::clone(&pull_conn) as Rc<dyn NestedScrollConnection>;
            NestedScroll(pull_conn_for_list, move || {
                LazyColumn(
                    Modifier::empty().fill_max_size(),
                    list,
                    LazyColumnSpec::new().content_padding(PaddingValues::new(
                        0.0,
                        ctx.top + 2.0,
                        0.0,
                        ctx.bottom + UNDER_LAST,
                    )),
                    move |scope| {
                        let archive = visible_archive.clone();
                        let above = usize::from(archive.is_some());
                        let messages = above + spec.chats.len();
                        let end = messages + spec.hits.len();
                        let hits = Arc::clone(&spec.hits);
                        let hit_keys = Arc::clone(&hits);
                        let searching = spec.list == ChatList::Search;
                        let keys = Arc::clone(&spec.chats);
                        let tags = spec.folder_tags.clone();
                        let chats = Arc::clone(&spec.chats);
                        let placements = Arc::clone(&spec.placements);
                        scope.items(
                            LazyItems::new(end + usize::from(spec.loading))
                                .key(move |idx| {
                                    if idx < above {
                                        3
                                    } else if idx == end {
                                        1
                                    } else if idx >= messages {
                                        let hit = &hit_keys[idx - messages];
                                        let mut hash = DefaultHasher::new();
                                        (hit.dialog.id, hit.message_id).hash(&mut hash);
                                        hash.finish() << 2
                                    } else {
                                        let raw = keys[idx - above].id.stable_key().cast_unsigned();
                                        (raw & ((1_u64 << 60) - 1)) << 2 | 2
                                    }
                                })
                                .content_type(move |idx| {
                                    if idx < above {
                                        2
                                    } else if idx >= messages && idx < end {
                                        3
                                    } else {
                                        u64::from(idx == end)
                                    }
                                }),
                            move |idx| {
                                if idx < above {
                                    if let Some(tab) = archive.clone() {
                                        ArchivedChatsRow(tab, palette, vm);
                                    }
                                    return;
                                }
                                if idx == end {
                                    LoadMoreDialogsFooter(palette, searching);
                                    return;
                                }
                                if idx >= messages {
                                    if idx == messages {
                                        Text(
                                            "Messages",
                                            Modifier::empty().padding_symmetric(16.0, 6.0),
                                            text_style(
                                                13.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.accent_text,
                                            ),
                                        );
                                    }
                                    let hit = &hits[idx - messages];
                                    key((hit.dialog.id, hit.message_id), || {
                                        ChatRow(
                                            hit.dialog.clone(),
                                            None,
                                            Some(hit.message_id),
                                            searching,
                                            idx,
                                            order,
                                            ctx,
                                        );
                                    });
                                } else {
                                    let chat = chats[idx - above].clone();
                                    key(chat.id, || {
                                        let labels = tags.labels(chat.id);
                                        if let Some(placement) =
                                            placements.iter().find(|p| p.key.chat == chat.id)
                                        {
                                            PlacedRow(chat, placement, idx, order, ctx, area);
                                        } else {
                                            ChatRow(chat, labels, None, searching, idx, order, ctx);
                                        }
                                    });
                                }
                                if idx + 1 < end {
                                    GlassHairline(palette, NAMES_AT, ROW_EDGE);
                                }
                            },
                        );
                    },
                );
            });
            if is_shown {
                ReportCover(list, ctx.is_covered);
            }
            if pulled > 6.0
                && let Some(tab) = pull_archive.clone()
            {
                ArchivePullIndicator(tab, pulled, archive_hidden, ctx.top, palette);
            }
            CrangramVerticalScrollbar(
                list,
                palette,
                Modifier::empty()
                    .align(Alignment::CENTER_END)
                    .padding_each(0.0, ctx.top, 0.0, ctx.bottom),
            );
        },
    );
}

#[composable]
fn PlacedRow(
    chat: DialogSummary,
    placement: &crangram_client::SponsoredPeer,
    index: usize,
    order: RowOrder,
    ctx: DialogRowsContext,
    area: crate::sponsored::Viewport,
) {
    use crangram_client::SponsoredAction;
    use cranpose::prelude::{LaunchedEffect, Rect};
    let vm = ctx.vm;
    let palette = ctx.palette;
    key(placement.key.clone(), || {
        let bounds = rememberMutableStateOf(|| Rect::EMPTY);
        if area.contains(bounds.get()) {
            let viewed = placement.key.clone();
            LaunchedEffect(viewed.clone(), async move |_| {
                vm.get().on_placement(&viewed, SponsoredAction::Viewed);
            });
        }
        let peer = placement.clone();
        Column(
            Modifier::empty()
                .fill_max_width()
                .report_window_rect_state(bounds)
                .test_tag("sponsored-peer"),
            ColumnSpec::new(),
            move || {
                Text(
                    "Sponsored",
                    Modifier::empty()
                        .padding_symmetric(16., 4.)
                        .test_tag("sponsored-label"),
                    text_style(13., FontWeight::BOLD, palette.accent_text),
                );
                ChatRow(chat.clone(), None, None, true, index, order, ctx);
                let target = peer.key.clone();
                crate::sponsored::SponsorControls(
                    peer.sponsor.as_ref(),
                    peer.additional.as_ref(),
                    palette,
                    Some(crate::widgets::Callback::new(move || {
                        vm.get().on_placement(&target, SponsoredAction::Report);
                    })),
                );
            },
        );
    });
}

#[composable]
fn ChatRow(
    chat: DialogSummary,
    tags: Option<Arc<Vec<FolderLabel>>>,
    message_id: Option<i64>,
    searching: bool,
    index: usize,
    order: RowOrder,
    ctx: DialogRowsContext,
) {
    let entrance = (!ctx.introduced.get_non_reactive() && index < FIRST_SCREEN)
        .then_some(Entrance::Row(index as u8));
    let selected_set = ctx.selected_chats.get();
    let multi_select = message_id.is_none() && !selected_set.is_empty();
    let checked = multi_select && selected_set.contains(&chat.id);
    let selected = if multi_select {
        checked
    } else if searching && ctx.search_index.is_some() {
        ctx.search_index == Some(index)
    } else {
        message_id.is_none() && ctx.active_chat == Some(chat.id)
    };
    let show_related_channel = searching && chat.is_channel;
    let menu_chat = message_id.is_none().then(|| chat.clone());
    DialogRow(
        chat,
        tags,
        DialogRowContext {
            message_id,
            index,
            order,
            entrance,
            selected,
            selection_box: multi_select.then_some(checked),
            palette: ctx.palette,
            drop: ctx.drop,
            drop_scope: ctx.drop_scope,
            vm: ctx.vm,
            swipe_right: ctx.swipe_right,
            swipe_left: ctx.swipe_left,
            available_swipe: ctx.available_swipe,
            show_related_channel,
        },
        move |chat_id| {
            if let Some(id) = message_id {
                ctx.vm.get().on_open_hit(chat_id, id);
            } else if !ctx.selected_chats.get_non_reactive().is_empty() {
                ctx.selected_chats.update(|set| {
                    if !set.remove(&chat_id) {
                        set.insert(chat_id);
                    }
                });
            } else if searching {
                ctx.vm.get().on_open_search_chat(chat_id);
            } else {
                ctx.vm.get().on_open_chat(chat_id);
            }
        },
        move || ctx.quick_actions.set(menu_chat.clone()),
    );
}

#[composable]
fn ArchivedChatsRow(tab: FolderTab, palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    let unread = tab.unread_count;
    Row(
        crate::glass::row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(6.0, 2.0),
            14.0,
            Color(
                palette.surface.0,
                palette.surface.1,
                palette.surface.2,
                0.72,
            ),
        )
        .test_tag("archived-chats-banner")
        .clickable(move |_: Point| vm.get().on_select_folder(1))
        .padding_symmetric(10.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(40.0, 40.0)
                    .background(palette.badge_muted)
                    .rounded_corners(20.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    VectorIcon(IconKind::Archive, palette.text_on_accent, 18.0);
                },
            );
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        "Archived Chats",
                        Modifier::empty(),
                        text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        "Tap to open grouped archived chats",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            CountBadge(unread, palette.badge_muted, palette.text_on_accent);
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::compact(Color::from_rgba_u8(0, 0, 0, 0), palette.text_muted, 28.0),
                Modifier::empty()
                    .test_tag("archived-chats-hide-btn")
                    .content_description("Hide archived chats above the list"),
                move || vm.get().on_set_archive_hidden(true),
            );
        },
    );
}

#[composable]
fn ArchivePullIndicator(
    tab: FolderTab,
    pulled_dp: f32,
    hidden: bool,
    top_pad: f32,
    palette: CrangramPalette,
) {
    let ready = if hidden {
        pulled_dp >= ARCHIVE_REVEAL_PULL_DP
    } else {
        pulled_dp >= ARCHIVE_OPEN_PULL_DP
    };
    let label = match (hidden, ready) {
        (true, false) => "Pull down to reveal Archived Chats",
        (true, true) => "Release to reveal Archived Chats",
        (false, false) => "Pull further to open Archive",
        (false, true) => "Release to open Archive",
    };
    let unread = tab.unread_count;
    Row(
        crate::glass::panel(
            Modifier::empty().align(Alignment::TOP_CENTER).padding_each(
                12.0,
                top_pad + 6.0,
                12.0,
                0.0,
            ),
            18.0,
            if ready {
                palette.accent_soft
            } else {
                palette.surface
            },
        )
        .padding_symmetric(12.0, 7.0)
        .test_tag("archive-pull-indicator"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(
                IconKind::Archive,
                if ready {
                    palette.accent_text
                } else {
                    palette.text_secondary
                },
                15.0,
            );
            TextWithOptions(
                label,
                Modifier::empty(),
                text_style(
                    12.5,
                    FontWeight::SEMI_BOLD,
                    if ready {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                ),
                single_line_options(),
            );
            CountBadge(unread, palette.badge_muted, palette.text_on_accent);
        },
    );
}

#[composable]
fn EmptyDialogsState(
    list: ChatList,
    search: Option<SearchPhase>,
    connection: &ConnectionStatus,
    palette: CrangramPalette,
) {
    let searching = search.is_some();
    let busy_label = match connection {
        ConnectionStatus::Connecting if !searching => Some("Connecting…"),
        ConnectionStatus::Syncing if !searching => Some("Syncing chats…"),
        _ => None,
    };
    let message = if let Some(phase) = search {
        match phase {
            SearchPhase::Loading => "Searching…",
            SearchPhase::Offline => "Offline. No matching chats on this device.",
            SearchPhase::Failed => "Global search failed.",
            SearchPhase::Ready => "No matching chats found",
        }
    } else if let Some(lbl) = busy_label {
        lbl
    } else if list == ChatList::Folder(0) {
        "No chats yet. Start a new chat above."
    } else {
        "No chats in this folder."
    };
    Box(
        Modifier::empty().fill_max_width().weight(1.0).padding(24.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Column(
                Modifier::empty(),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(10.0))
                    .horizontal_alignment(
                        cranpose::prelude::HorizontalAlignment::CenterHorizontally,
                    ),
                move || {
                    if busy_label.is_some() {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(24.0, 24.0),
                            palette.accent,
                            2.5,
                        );
                    }
                    Text(
                        message,
                        Modifier::empty(),
                        text_style(13.5, FontWeight::NORMAL, palette.text_muted),
                    );
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct DialogRowColors {
    ring: Color,
    title: Color,
    sub: Color,
    meta: Color,
    secret_icon: Color,
    draft_prefix: Color,
    drop_hover: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct DialogRowContext {
    message_id: Option<i64>,
    index: usize,
    order: RowOrder,
    entrance: Option<Entrance>,
    selected: bool,
    selection_box: Option<bool>,
    palette: CrangramPalette,
    drop: MessagePaneDrop,
    drop_scope: Handle<MainScope>,
    vm: Handle<DialogListViewModel>,
    swipe_right: ChatSwipeAction,
    swipe_left: ChatSwipeAction,
    available_swipe: Option<SwipeDismissDirection>,
    show_related_channel: bool,
}

#[composable]
fn DialogRow(
    dialog: DialogSummary,
    tags: Option<Arc<Vec<FolderLabel>>>,
    ctx: DialogRowContext,
    on_click: impl Fn(ChatId) + 'static,
    on_menu: impl Fn() + 'static,
) {
    let chat_id = dialog.id;
    let selected = ctx.selected;
    let palette = ctx.palette;
    let drag_hovered = rememberMutableStateOf(|| false);
    let is_drop_hover = drag_hovered.get();
    let touch = rememberTouch();
    let presence = rememberPresence(selected || is_drop_hover);
    let bg = if is_drop_hover {
        palette.accent_soft
    } else {
        palette.selected_chat
    };
    let ring_color = if is_drop_hover {
        palette.accent_soft
    } else if selected {
        palette.selected_chat
    } else {
        palette.sidebar_bg
    };
    let title_color = if is_drop_hover {
        palette.text_primary
    } else if selected {
        palette.text_on_accent
    } else {
        palette.text_primary
    };
    let sub_color = if is_drop_hover {
        palette.text_secondary
    } else if selected {
        Color::from_rgba_u8(255, 255, 255, 224)
    } else {
        palette.text_secondary
    };
    let meta_color = if is_drop_hover {
        palette.accent_text
    } else if selected {
        Color::from_rgba_u8(255, 255, 255, 212)
    } else {
        palette.text_muted
    };
    let secret_icon_color = if selected && !is_drop_hover {
        palette.text_on_accent
    } else {
        palette.secret_text
    };
    let draft_prefix_color = if selected && !is_drop_hover {
        palette.text_on_accent
    } else {
        palette.danger_red
    };
    let place = gliding(Modifier::empty(), ctx.index, ctx.order);
    let entrance = remember(|| ctx.entrance).with(|entrance| *entrance);
    let place = match entrance {
        Some(entrance) => entering(place, entrance),
        None => place,
    };
    let light = if palette.is_dark {
        Color::from_rgba_u8(150, 214, 255, 42)
    } else {
        Color::from_rgba_u8(0, 120, 212, 34)
    };
    let row_modifier = touch.wash(
        crate::glass::selection(
            place.fill_max_width().padding_symmetric(SELECTION_GAP, 1.0),
            ROW_RADIUS,
            bg,
            presence,
        ),
        ROW_RADIUS,
        light,
    );
    let row_modifier = row_modifier.semantics(move |config| config.selected = Some(selected));
    let mut row_modifier = if let Some(id) = ctx.message_id {
        row_modifier.test_tag(format!("global-hit-{}-{id}", chat_id.stable_key()))
    } else {
        crate::list_actions::context_actions(row_modifier, chat_id, "Chat actions", on_menu)
    };
    if is_drop_hover {
        row_modifier =
            row_modifier.border(1.5, palette.accent, RoundedCornerShape::uniform(ROW_RADIUS));
    }
    if ctx.message_id.is_none() && dialog.can_post {
        let vm = ctx.vm;
        let drop = ctx.drop;
        let drop_scope = ctx.drop_scope;
        let target = DragAndDropTarget::new()
            .on_entered(move |payload| {
                if payload.downcast_ref::<DragHover>().is_some() {
                    drag_hovered.set(true);
                }
            })
            .on_exited(move |_| {
                drag_hovered.set(false);
            })
            .on_drop(move |payload, _| {
                drag_hovered.set(false);
                let Some(dropped) = payload.downcast_ref::<DroppedData>() else {
                    return false;
                };
                drop.gate.get().mark_handled();
                drop.gate.get().suppress_incoming(dropped.items.len());
                vm.get().on_open_chat(chat_id);
                if !dropped.items.is_empty() {
                    send_dropped_items(
                        drop_scope,
                        chat_id,
                        dropped.items.clone(),
                        move |chat, name, mime, bytes| {
                            vm.get().on_send_attachment(chat, name, mime, bytes);
                        },
                    );
                } else if let Some(text) = dropped_text_payload(dropped) {
                    drop.pending_text.set(Some((chat_id, text)));
                }
                true
            });
        row_modifier = row_modifier.drag_and_drop_target(target);
    }
    let colors = DialogRowColors {
        ring: ring_color,
        title: title_color,
        sub: sub_color,
        meta: meta_color,
        secret_icon: secret_icon_color,
        draft_prefix: draft_prefix_color,
        drop_hover: is_drop_hover,
    };
    let row_modifier = touch
        .clickable(row_modifier, move |_: Point| on_click(chat_id))
        .padding_symmetric(ROW_EDGE - SELECTION_GAP, 9.0);
    let swipe_dir = if ctx.message_id.is_none() && ctx.selection_box.is_none() {
        effective_row_swipe_direction(ctx.available_swipe, ctx.swipe_right, ctx.swipe_left)
    } else {
        None
    };
    if let Some(direction) = swipe_dir {
        let confirm_dialog = dialog.clone();
        let bg_dialog = dialog.clone();
        let swipe_vm = ctx.vm;
        let swipe_right = ctx.swipe_right;
        let swipe_left = ctx.swipe_left;
        let spec = SwipeToDismissSpec::default()
            .with_direction(direction)
            .with_threshold_fraction(0.22)
            .with_max_offset_fraction(0.28)
            .with_confirm_dismiss(move |side| {
                run_chat_swipe_action(side, swipe_right, swipe_left, &confirm_dialog, swipe_vm);
                false
            })
            .with_background(move |side| {
                ChatSwipeBackground(side, bg_dialog.clone(), swipe_right, swipe_left, palette);
            });
        let row_dialog = dialog;
        SwipeToDismiss(
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("dialog-swipe-{}", chat_id.stable_key())),
            spec,
            || {},
            move || {
                DialogRowContent(
                    row_dialog.clone(),
                    tags.clone(),
                    ctx,
                    row_modifier.clone(),
                    colors,
                );
            },
        );
    } else {
        DialogRowContent(dialog, tags, ctx, row_modifier, colors);
    }
}

#[composable]
fn DialogRowContent(
    dialog: DialogSummary,
    tags: Option<Arc<Vec<FolderLabel>>>,
    ctx: DialogRowContext,
    row_modifier: Modifier,
    colors: DialogRowColors,
) {
    let selected = ctx.selected;
    let palette = ctx.palette;
    let DialogRowColors {
        ring: ring_color,
        title: title_color,
        sub: sub_color,
        meta: meta_color,
        secret_icon: secret_icon_color,
        draft_prefix: draft_prefix_color,
        drop_hover,
    } = colors;
    Row(
        row_modifier,
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let dlg = dialog.clone();
            let tags = tags.clone();
            if let Some(checked) = ctx.selection_box {
                Box(
                    Modifier::empty()
                        .size_points(22.0, 22.0)
                        .background(if checked {
                            palette.accent
                        } else {
                            palette.surface
                        })
                        .rounded_corners(11.0)
                        .test_tag(format!("dialog-select-box-{}", dlg.id.stable_key())),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            if checked { "✓" } else { "" },
                            Modifier::empty(),
                            text_style(12.0, FontWeight::BOLD, palette.text_on_accent),
                        );
                    },
                );
            }
            let avatar_mod = if ctx.message_id.is_none() {
                let peek_vm = ctx.vm;
                let peek_id = dlg.id;
                Modifier::empty()
                    .test_tag(format!("dialog-avatar-{}", dlg.id.stable_key()))
                    .on_long_press("Preview chat", move || {
                        peek_vm.get().on_peek_chat(Some(peek_id));
                    })
            } else {
                Modifier::empty()
            };
            let avatar_dlg = dlg.clone();
            Box(avatar_mod, BoxSpec::new(), move || {
                if avatar_dlg.is_saved_messages() {
                    SavedAvatar(AVATAR);
                    return;
                }
                ListAvatar(
                    avatar_dlg.title.clone(),
                    AvatarSpec {
                        color_index: avatar_dlg.avatar_color,
                        size: AVATAR,
                        online: avatar_dlg.online,
                        is_secret: avatar_dlg.is_secret,
                        ring_color,
                        cache_key: Some(format!("avatar-chat-{}", avatar_dlg.id.stable_key())),
                        image_bytes: avatar_dlg.avatar_bytes.clone(),
                    },
                    palette,
                );
            });
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    let dlg_top = dlg.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            if dlg_top.is_secret {
                                VectorIcon(IconKind::Lock, secret_icon_color, 12.0);
                            }
                            TextWithOptions(
                                dlg_top.title.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(15.5, FontWeight::SEMI_BOLD, title_color),
                                single_line_options(),
                            );
                            if dlg_top.muted {
                                VectorIcon(IconKind::Muted, meta_color, 12.0);
                            }
                            if dlg_top.pinned {
                                VectorIcon(IconKind::Pin, meta_color, 12.0);
                            }
                            Text(
                                dlg_top.time_label.clone(),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::NORMAL, meta_color),
                            );
                        },
                    );
                    let dlg_bot = dlg.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let draft_text = dlg_bot
                                .draft
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty());
                            if let Some(activity) = &dlg_bot.activity_label {
                                let ink = if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.accent_text
                                };
                                TypingDots(ink);
                                TextWithOptions(
                                    activity.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(13.0, FontWeight::MEDIUM, ink),
                                    single_line_options(),
                                );
                            } else if let Some(draft) = draft_text {
                                let draft_owned = draft.to_string();
                                Row(
                                    Modifier::empty().weight(1.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        Text(
                                            "Draft:",
                                            Modifier::empty(),
                                            text_style(
                                                13.0,
                                                FontWeight::SEMI_BOLD,
                                                draft_prefix_color,
                                            ),
                                        );
                                        TextWithOptions(
                                            draft_owned.clone(),
                                            Modifier::empty().weight(1.0),
                                            text_style(14.0, FontWeight::NORMAL, sub_color),
                                            single_line_options(),
                                        );
                                    },
                                );
                            } else {
                                if let Some(thumb) = dlg_bot
                                    .preview_thumb_bytes
                                    .clone()
                                    .filter(|bytes| !bytes.is_empty())
                                {
                                    let thumb_key = content_image_key("dialog-preview", &thumb);
                                    let request = ImageRequest::bytes(thumb_key, thumb.to_arc());
                                    let thumb_tag =
                                        format!("dialog-preview-thumb-{}", dlg_bot.id.stable_key());
                                    AsyncImage(
                                        request,
                                        None,
                                        Modifier::empty()
                                            .size_points(16.0, 16.0)
                                            .rounded_corners(4.0)
                                            .clip_to_bounds()
                                            .test_tag(thumb_tag),
                                        ContentScale::Crop,
                                        move || {
                                            Box(
                                                Modifier::empty()
                                                    .size_points(16.0, 16.0)
                                                    .background(palette.surface)
                                                    .rounded_corners(4.0),
                                                BoxSpec::new(),
                                                || {},
                                            );
                                        },
                                        move |_| {
                                            Box(
                                                Modifier::empty()
                                                    .size_points(16.0, 16.0)
                                                    .background(palette.surface)
                                                    .rounded_corners(4.0),
                                                BoxSpec::new(),
                                                || {},
                                            );
                                        },
                                    );
                                }
                                TextWithOptions(
                                    dlg_bot.preview.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(14.0, FontWeight::NORMAL, sub_color),
                                    single_line_options(),
                                );
                            }
                            let badge_bg = if selected {
                                palette.text_on_accent
                            } else if dlg_bot.muted {
                                palette.badge_muted
                            } else {
                                palette.accent
                            };
                            let badge_fg = if selected {
                                palette.selected_chat
                            } else {
                                palette.text_on_accent
                            };
                            if dlg_bot.unread_reactions_count > 0 {
                                let heart_bg = if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.danger_red
                                };
                                let heart_fg = if selected {
                                    palette.danger_red
                                } else {
                                    palette.text_on_accent
                                };
                                Box(
                                    Modifier::empty()
                                        .size_points(20.0, 20.0)
                                        .background(heart_bg)
                                        .rounded_corners(10.0)
                                        .content_description(format!(
                                            "{} unread reactions",
                                            dlg_bot.unread_reactions_count
                                        ))
                                        .test_tag("dialog-unread-reactions"),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || VectorIcon(IconKind::Heart, heart_fg, 11.0),
                                );
                            }
                            if dlg_bot.unread_mentions_count > 0 {
                                Box(
                                    Modifier::empty()
                                        .size_points(20.0, 20.0)
                                        .background(badge_bg)
                                        .rounded_corners(10.0)
                                        .content_description(format!(
                                            "{} unread mentions",
                                            dlg_bot.unread_mentions_count
                                        ))
                                        .test_tag("dialog-unread-mentions"),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || VectorIcon(IconKind::At, badge_fg, 12.0),
                                );
                            }
                            if ctx.show_related_channel {
                                let ch_id = dlg_bot.id;
                                PillButton(
                                    "Related".to_owned(),
                                    palette.surface_elevated,
                                    palette.accent_text,
                                    Modifier::empty().test_tag(format!(
                                        "search-result-related-{}",
                                        ch_id.stable_key()
                                    )),
                                    move || ctx.vm.get().on_open_similar_channels(Some(ch_id)),
                                );
                            }
                            if dlg_bot.unread_mark && dlg_bot.unread_count == 0 {
                                Box(
                                    Modifier::empty()
                                        .width(12.0)
                                        .height(12.0)
                                        .background(badge_bg)
                                        .rounded_corners(6.0)
                                        .content_description("Marked as unread")
                                        .test_tag("dialog-unread-mark"),
                                    BoxSpec::new(),
                                    || {},
                                );
                            } else {
                                CountBadge(dlg_bot.unread_count, badge_bg, badge_fg);
                            }
                        },
                    );
                    if let Some(labels) = &tags {
                        FolderLabels(dlg.id, Arc::clone(labels), palette);
                    }
                },
            );
            if drop_hover {
                Box(
                    Modifier::empty()
                        .background(palette.accent)
                        .rounded_corners(8.0)
                        .padding_symmetric(8.0, 3.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            "Drop",
                            Modifier::empty(),
                            text_style(11.0, FontWeight::BOLD, palette.text_on_accent),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn FolderLabels(chat: ChatId, labels: Arc<Vec<FolderLabel>>, palette: CrangramPalette) {
    use cranpose::widgets::{FlowRow, FlowSpec};
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(4.0)
            .cross_axis_spacing(3.0),
        move || {
            for label in labels.iter() {
                let color = crate::theme::avatar_color(label.accent);
                TextWithOptions(
                    label.title.to_string(),
                    Modifier::empty()
                        .test_tag(format!("folder-tag-{}-{}", chat.stable_key(), label.id))
                        .background(color.with_alpha(0.26))
                        .rounded_corners(6.0)
                        .padding_symmetric(6.0, 2.0),
                    text_style(11.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    single_line_options(),
                );
            }
        },
    );
}

#[composable]
fn LoadMoreDialogsFooter(palette: CrangramPalette, searching: bool) {
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 10.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if !searching {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                    }
                    Text(
                        if searching {
                            "Searching messages…"
                        } else {
                            "Loading more chats…"
                        },
                        Modifier::empty(),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
        },
    );
}
