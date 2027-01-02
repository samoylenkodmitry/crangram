// Liquid Glass Telegram Stories tray, full-screen viewer, replies/reactions/reporting,
// publishing composer, editing, archive, highlights, and paginated viewer lists (B04 + B05).

use std::sync::Arc;

use crangram_client::{
    ActiveStoryViewer, ChatId, DEFAULT_STORY_PERIOD_SECS, PeerStoriesTrayItem,
    STORY_EXPIRATION_PRESETS, StoriesState, StoryAudience, StoryCollectionKind, StoryDraft,
    StoryEditDraft, StoryEntry, StoryMuteAction, StoryPinAction, StoryStepDirection,
    StoryViewersPage, StoryViewersState,
};
use cranpose::{
    AsyncImage, Color, TextFieldBuffer,
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Column, ColumnSpec, ContentScale, HorizontalAlignment,
        ImageRequest, LazyItems, LazyListScope, LazyRow, LazyRowSpec, LinearArrangement, Modifier,
        PaddingValues, Point, RoundedCornerShape, Row, RowSpec, ScrollState, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, key, remember, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::StoriesViewModel,
    quiet_tap::QuietTap as _,
    switch_row::{ChoiceRow, SwitchLabel, SwitchRow},
    tab_lens::Segment,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec,
        PillButton, PillButtonEnabled, StyledTextField, content_image_key, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(crate) fn StoryTrayBar(services: Handle<AppServices>, palette: CrangramPalette) {
    ViewModelStoreOwner(move || {
        let vm = viewModel("stories-tray", move |scope| {
            StoriesViewModel::new(scope, services.get().telegram.clone())
        });
        let st = vm.get().state().collectAsStateWithLifecycle().get();
        let ready = vm
            .get()
            .connection()
            .collectAsStateWithLifecycle()
            .get()
            .can_submit_message();
        let initial = st.tray_state_token.is_none() && st.tray_error.is_none();
        cranpose::LaunchedEffect((ready, initial), async move |_| {
            if ready && initial {
                vm.get().on_open_tray();
            }
        });
        if st.peers.is_empty() && initial {
            return;
        }
        let retry = st.tray_error.is_some();
        let loading = st.tray_loading;
        let list_state = rememberLazyListState();
        let actions = remember(|| ScrollState::new(0.0)).with(|s| *s);

        Column(
            Modifier::empty()
                .fill_max_width()
                .padding_each(12.0, 4.0, 12.0, 6.0)
                .test_tag("story-tray-bar"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .horizontal_scroll(actions, false),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        if retry {
                            PillButtonEnabled(
                                "Retry stories".to_owned(),
                                palette.surface,
                                palette.accent_text,
                                ready && !loading,
                                Modifier::empty().test_tag("stories-retry"),
                                move || vm.get().on_retry_tray(),
                            );
                        }
                        Text(
                            "Stories",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::BOLD, palette.text_secondary),
                        );
                        Row(
                            Modifier::empty(),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                PillButton(
                                    "+ Story".to_owned(),
                                    palette.accent_soft,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("stories-add-btn"),
                                    move || vm.get().on_open_composer(),
                                );
                                PillButton(
                                    "Live".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("stories-live-btn"),
                                    move || vm.get().on_open_live_story(),
                                );
                                PillButton(
                                    "Feed".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("stories-feed-btn"),
                                    move || vm.get().on_open_channel_feed(),
                                );
                                PillButton(
                                    "Archive".to_owned(),
                                    palette.surface,
                                    palette.text_primary,
                                    Modifier::empty().test_tag("stories-archive-btn"),
                                    move || {
                                        vm.get().on_open_collection(StoryCollectionKind::Archive);
                                    },
                                );
                                PillButton(
                                    "Highlights".to_owned(),
                                    palette.surface,
                                    palette.text_primary,
                                    Modifier::empty().test_tag("stories-highlights-btn"),
                                    move || {
                                        vm.get()
                                            .on_open_collection(StoryCollectionKind::Highlights);
                                    },
                                );
                            },
                        );
                    },
                );

                if st.peers.is_empty() && !st.has_more_tray {
                    return;
                }
                let items = Arc::clone(&st);
                LazyRow(
                    Modifier::empty().fill_max_width().height(74.0),
                    list_state,
                    LazyRowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                        .content_padding(PaddingValues::new(2.0, 2.0, 2.0, 2.0)),
                    move |scope| {
                        let slice = Arc::clone(&items);
                        let count = slice.peers.len();
                        let key_slice = Arc::clone(&slice);
                        scope.items(
                            LazyItems::new(count)
                                .key(move |i| key_slice.peers[i].peer.stable_key().cast_unsigned()),
                            move |idx| {
                                StoryTrayRing(&slice.peers[idx], vm, palette);
                            },
                        );
                        if items.has_more_tray && !retry {
                            scope.item(move || {
                                PillButtonEnabled(
                                    if loading {
                                        "Loading…".to_owned()
                                    } else {
                                        "More stories".to_owned()
                                    },
                                    palette.surface,
                                    palette.accent_text,
                                    ready && !loading,
                                    Modifier::empty().test_tag("stories-load-more"),
                                    move || vm.get().on_next_tray_page(),
                                );
                            });
                        }
                    },
                );
            },
        );
    });
}

#[composable]
fn StoryTrayRing(
    item: &PeerStoriesTrayItem,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let unread = item.has_unread();
    let broadcast = item.live_story().map(|s| s.target.id);
    let title = item.title.clone();
    let color = item.avatar_color;
    let label = if broadcast.is_some() {
        format!("{title}, live story")
    } else if unread {
        format!("{title}, unread stories")
    } else {
        format!("{title}, stories")
    };
    let ring_color = if item.muted {
        palette.text_muted
    } else if broadcast.is_some() {
        palette.danger_red
    } else if unread {
        palette.accent
    } else {
        palette.divider
    };
    let peer = item.peer;
    let tag = format!("story-tray-peer-{}", peer.stable_key());

    Column(
        Modifier::empty()
            .width(62.0)
            .content_description(label)
            .clickable(move |_: Point| {
                vm.get().on_open_viewer(peer, broadcast);
            })
            .test_tag(tag),
        ColumnSpec::new()
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally)
            .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let title_av = title.clone();
            Box(
                Modifier::empty()
                    .rounded_corners(26.0)
                    .border(
                        2.5,
                        Brush::solid(ring_color),
                        RoundedCornerShape::uniform(26.0),
                    )
                    .padding(2.5),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Avatar(
                        title_av.clone(),
                        AvatarSpec {
                            color_index: color,
                            size: 42.0,
                            online: false,
                            is_secret: false,
                            ring_color: Color::TRANSPARENT,
                            cache_key: None,
                            image_bytes: None,
                        },
                        palette,
                    );
                    if broadcast.is_some() {
                        Text(
                            "LIVE",
                            Modifier::empty()
                                .align(Alignment::BOTTOM_CENTER)
                                .rounded_corners(7.0)
                                .background(palette.danger_red)
                                .padding_symmetric(5.0, 1.0)
                                .test_tag(format!("story-live-{}", peer.stable_key())),
                            text_style(10.0, FontWeight::BOLD, palette.text_on_accent),
                        );
                    }
                },
            );
            TextWithOptions(
                title.clone(),
                Modifier::empty().fill_max_width(),
                text_style(11.0, FontWeight::MEDIUM, palette.text_primary),
                single_line_options(),
            );
        },
    );
}

#[composable]
pub(crate) fn StoriesSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let state = services
        .get()
        .telegram
        .stories()
        .collectAsStateWithLifecycle()
        .get();
    if state.viewer.is_none()
        && !state.composer_open
        && state.collection_open.is_none()
        && !state.live_story_open
    {
        return;
    }
    ViewModelStoreOwner(move || {
        let vm = viewModel("stories-root", move |scope| {
            StoriesViewModel::new(scope, services.get().telegram.clone())
        });
        let st = vm.get().state().collectAsStateWithLifecycle().get();
        if let Some(viewer) = st.viewer.clone() {
            StoryViewerDialog(Arc::clone(&st), viewer, vm, palette);
        } else if st.live_story_open {
            crate::story_extras_ui::LiveStoryDialog(Arc::clone(&st), vm, palette);
        } else if st.composer_open {
            StoryComposerDialog(Arc::clone(&st), vm, palette);
        } else if let Some(kind) = st.collection_open {
            StoryCollectionDialog(Arc::clone(&st), kind, vm, palette);
        }
    });
}

#[composable]
fn StoryViewerDialog(
    state: Arc<StoriesState>,
    viewer: ActiveStoryViewer,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let Some(peer_item) = viewer.source(&state.peers).cloned() else {
        return;
    };
    let Some(story) = peer_item.stories.get(viewer.story_index).cloned() else {
        return;
    };
    let reply_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let report_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let show_report = rememberMutableStateOf(|| false);
    let show_edit = rememberMutableStateOf(|| false);
    let edit_caption_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let edit_audience = rememberMutableStateOf(|| StoryAudience::Everyone);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let on_close = Callback::new(move || vm.get().on_close_viewer());
    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let peer_item = peer_item.clone();
        let story = story.clone();
        let viewer = viewer.clone();
        let on_close = on_close.clone();

        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let peer_item = peer_item.clone();
            let story = story.clone();
            let viewer = viewer.clone();
            let close_outer = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 540.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(360.0, 700.0)
                .padding(16.0)
                .test_tag("story-viewer-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let story_count = peer_item.stories.len().max(1);
                    let active_idx = viewer.story_index;
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
                        move || {
                            for idx in 0..story_count {
                                let fill = if idx <= active_idx {
                                    palette.accent
                                } else {
                                    palette.divider
                                };
                                Box(
                                    Modifier::empty()
                                        .weight(1.0)
                                        .height(3.5)
                                        .background(fill)
                                        .rounded_corners(2.0),
                                    BoxSpec::new(),
                                    || {},
                                );
                            }
                        },
                    );

                    ViewerHeader(
                        &peer_item,
                        &story,
                        show_report,
                        close_outer.clone(),
                        vm,
                        palette,
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    if let Some(status) = state.status_message.clone() {
                        Text(
                            status,
                            Modifier::empty().test_tag("story-viewer-status"),
                            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    let body_story = story.clone();
                    let body_viewer = viewer.clone();
                    let action_busy = state.action_busy;
                    Box(
                        Modifier::empty().fill_max_width().weight(1.0),
                        BoxSpec::new(),
                        move || {
                            let st_inner = body_story.clone();
                            let vw_inner = body_viewer.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_size()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 2.0, 10.0, 8.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                                move || {
                                    StoryMediaCard(&st_inner, vm, palette);

                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::new().horizontal_arrangement(
                                            LinearArrangement::SpaceBetween,
                                        ),
                                        move || {
                                            PillButton(
                                                "Previous".to_owned(),
                                                palette.surface,
                                                palette.text_primary,
                                                Modifier::empty().test_tag("story-prev-btn"),
                                                move || {
                                                    vm.get().on_step(StoryStepDirection::Previous);
                                                },
                                            );
                                            PillButton(
                                                "Next".to_owned(),
                                                palette.surface,
                                                palette.text_primary,
                                                Modifier::empty().test_tag("story-next-btn"),
                                                move || {
                                                    vm.get().on_step(StoryStepDirection::Next);
                                                },
                                            );
                                        },
                                    );

                                    if st_inner.outgoing {
                                        OwnStoryControls(
                                            &st_inner,
                                            action_busy,
                                            show_edit,
                                            edit_caption_field,
                                            edit_audience,
                                            vm,
                                            palette,
                                        );
                                        if show_edit.get() {
                                            EditStoryPanel(
                                                EditStoryTarget {
                                                    peer: st_inner.peer,
                                                    story_id: st_inner.id,
                                                    busy: action_busy,
                                                },
                                                st_inner.overlays.clone(),
                                                edit_caption_field,
                                                edit_audience,
                                                show_edit,
                                                vm,
                                                palette,
                                            );
                                        }
                                        if let Some(vs) = vw_inner.viewers.clone() {
                                            StoryViewersPanel(vs, vm, palette);
                                        }
                                    } else {
                                        IncomingStoryControls(
                                            &st_inner,
                                            vw_inner.reply_sending,
                                            reply_field,
                                            vm,
                                            palette,
                                        );
                                        if show_report.get() {
                                            StoryReportPanel(
                                                st_inner.peer,
                                                st_inner.id,
                                                action_busy,
                                                report_field,
                                                show_report,
                                                vm,
                                                palette,
                                            );
                                        }
                                    }
                                },
                            );
                            CrangramVerticalScrollbar(
                                scroll,
                                palette,
                                Modifier::empty()
                                    .align(Alignment::CENTER_END)
                                    .fill_max_height(),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn ViewerHeader(
    peer_item: &PeerStoriesTrayItem,
    story: &StoryEntry,
    show_report: cranpose::prelude::MutableState<bool>,
    on_close: Callback,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let title = peer_item.title.clone();
    let peer = peer_item.peer;
    let muted = peer_item.muted;
    let outgoing = story.outgoing;
    let meta = format!(
        "Story #{}{}",
        story.id,
        if story.edited { " · edited" } else { "" }
    );

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let t = title.clone();
            let m = meta.clone();
            let close_btn = on_close.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        t.clone(),
                        Modifier::empty(),
                        text_style(15.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        m.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if !outgoing {
                        let next_mute = if muted {
                            StoryMuteAction::Unmute
                        } else {
                            StoryMuteAction::Mute
                        };
                        PillButton(
                            if muted { "Unmute" } else { "Mute" }.to_owned(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag("story-mute-btn"),
                            move || vm.get().on_set_muted(peer, next_mute),
                        );
                        PillButton(
                            "Report".to_owned(),
                            palette.surface,
                            palette.danger_red,
                            Modifier::empty().test_tag("story-report-btn"),
                            move || show_report.set(!show_report.get()),
                        );
                    }
                    let c_btn = close_btn.clone();
                    VectorIconButtonWithModifier(
                        IconKind::Close,
                        IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                        Modifier::empty().test_tag("story-viewer-close"),
                        move || c_btn.call(),
                    );
                },
            );
        },
    );
}

#[composable]
fn StoryMediaCard(story: &StoryEntry, vm: Handle<StoriesViewModel>, palette: CrangramPalette) {
    let story_copy = story.clone();
    let summary = story.media_summary.clone();
    let caption = story.caption.clone();
    let thumb = story.thumbnail.clone();
    let pinned = story.pinned;
    let noforwards = story.noforwards;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(16.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(16.0),
            )
            .padding(14.0)
            .test_tag("story-media-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            if let Some(bytes) = thumb.clone() {
                let key = content_image_key("story-thumb", &bytes);
                let req = ImageRequest::bytes(key, bytes.to_arc());
                AsyncImage(
                    req,
                    Some("Story media".to_owned()),
                    Modifier::empty()
                        .fill_max_width()
                        .height(180.0)
                        .rounded_corners(12.0),
                    ContentScale::Crop,
                    || {},
                    |_| {},
                );
            } else {
                Text(
                    summary.clone(),
                    Modifier::empty(),
                    text_style(14.0, FontWeight::SEMI_BOLD, palette.accent_text),
                );
            }
            if let Some(destination) = story_copy.broadcast() {
                PillButton(
                    "Open live story".to_owned(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("story-open-broadcast"),
                    move || vm.get().on_open_broadcast(destination),
                );
            }
            if !caption.is_empty() {
                Text(
                    caption.clone(),
                    Modifier::empty().test_tag("story-viewer-caption"),
                    text_style(13.5, FontWeight::NORMAL, palette.text_primary),
                );
            }
            crate::story_extras_ui::StoryOverlayAndRepostBadges(&story_copy, vm, palette);
            let mut badges = Vec::new();
            if pinned {
                badges.push("Pinned Highlight");
            }
            if noforwards {
                badges.push("Protected");
            }
            if !badges.is_empty() {
                Text(
                    badges.join(" · "),
                    Modifier::empty(),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
        },
    );
}

#[composable]
fn IncomingStoryControls(
    story: &StoryEntry,
    reply_sending: bool,
    reply_field: TextFieldState,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let peer = story.peer;
    let story_id = story.id;
    let sent_reaction = story.sent_reaction.clone();
    let reply_text = reply_field.text();
    let reactions = vm.get().reactions().collectAsStateWithLifecycle().get();
    let choices = StoriesViewModel::reaction_choices(&reactions, sent_reaction.as_deref());
    let scroll = rememberLazyListState();
    LazyRow(
        Modifier::empty()
            .fill_max_width()
            .test_tag("story-reaction-picker"),
        scroll,
        LazyRowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move |scope| {
            let options = Arc::clone(&choices);
            let sent = sent_reaction.clone();
            scope.items(LazyItems::new(options.len()), move |idx| {
                let emoji = &options[idx];
                let active = sent.as_deref() == Some(emoji.as_str());
                let next = (!active).then(|| emoji.to_owned());
                PillButton(
                    emoji.to_owned(),
                    if active {
                        palette.accent
                    } else {
                        palette.surface
                    },
                    if active {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty().test_tag(format!("story-react-{idx}")),
                    move || vm.get().on_react(peer, story_id, next.clone()),
                );
            });
        },
    );

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledTextField(
                reply_field,
                InputFieldSpec::single_line("Reply to story…"),
                Modifier::empty().weight(1.0).test_tag("story-reply-input"),
                palette,
            );
            let msg = reply_text.clone();
            PillButtonEnabled(
                if reply_sending { "Sending…" } else { "Send" }.to_owned(),
                palette.accent,
                palette.text_on_accent,
                !reply_sending && !msg.trim().is_empty(),
                Modifier::empty().test_tag("story-reply-send"),
                move || {
                    vm.get().on_reply(peer, story_id, msg.clone());
                    reply_field.edit(TextFieldBuffer::clear);
                },
            );
        },
    );
}

#[composable]
fn StoryReportPanel(
    peer: ChatId,
    story_id: i32,
    busy: bool,
    report_field: TextFieldState,
    show_report: cranpose::prelude::MutableState<bool>,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let reason = report_field.text();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("story-report-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            StyledTextField(
                report_field,
                InputFieldSpec::single_line("Report reason (e.g. Spam)"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("story-report-input"),
                palette,
            );
            let msg = reason.clone();
            PillButtonEnabled(
                "Submit Report".to_owned(),
                palette.danger_red,
                palette.text_on_accent,
                !busy && !msg.trim().is_empty(),
                Modifier::empty().test_tag("story-report-submit"),
                move || {
                    vm.get().on_report(peer, story_id, msg.clone());
                    report_field.edit(TextFieldBuffer::clear);
                    show_report.set(false);
                },
            );
        },
    );
}

#[composable]
fn OwnStoryControls(
    story: &StoryEntry,
    busy: bool,
    show_edit: cranpose::prelude::MutableState<bool>,
    edit_caption: TextFieldState,
    edit_audience: cranpose::prelude::MutableState<StoryAudience>,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let peer = story.peer;
    let story_id = story.id;
    let pinned = story.pinned;
    let views = story.views_count;
    let reactions = story.reactions_count;
    let caption_init = story.caption.clone();
    let audience_init = story.audience.clone();

    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(6.0),
        move || {
            let cap_copy = caption_init.clone();
            let aud_copy = audience_init.clone();
            PillButton(
                format!("Viewers ({views}) · {reactions} reactions"),
                palette.accent_soft,
                palette.accent_text,
                Modifier::empty().test_tag("story-viewers-btn"),
                move || {
                    vm.get()
                        .on_load_viewers(peer, story_id, StoryViewersPage::FirstPage);
                },
            );
            let next_pin = if pinned {
                StoryPinAction::Unpin
            } else {
                StoryPinAction::Pin
            };
            PillButtonEnabled(
                if pinned {
                    "Unpin Highlight"
                } else {
                    "Pin Highlight"
                }
                .to_owned(),
                palette.surface,
                palette.text_primary,
                !busy,
                Modifier::empty().test_tag("story-pin-btn"),
                move || vm.get().on_toggle_highlight(peer, story_id, next_pin),
            );
            PillButton(
                "Edit".to_owned(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().test_tag("story-edit-btn"),
                move || {
                    if !show_edit.get() {
                        let initial = cap_copy.clone();
                        edit_caption.edit(|buf| {
                            buf.clear();
                            buf.insert(&initial);
                        });
                        edit_audience.set(aud_copy.clone());
                    }
                    show_edit.set(!show_edit.get());
                },
            );
            PillButtonEnabled(
                "Delete".to_owned(),
                palette.surface,
                palette.danger_red,
                !busy,
                Modifier::empty().test_tag("story-delete-btn"),
                move || vm.get().on_delete(peer, story_id),
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct EditStoryTarget {
    peer: ChatId,
    story_id: i32,
    busy: bool,
}

#[composable]
fn EditStoryPanel(
    target: EditStoryTarget,
    initial_overlays: crangram_client::StoryOverlays,
    caption_field: TextFieldState,
    audience_state: cranpose::prelude::MutableState<StoryAudience>,
    show_edit: cranpose::prelude::MutableState<bool>,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let EditStoryTarget {
        peer,
        story_id,
        busy,
    } = target;
    let overlay_editor = crate::story_extras_ui::remember_story_overlay_editor(initial_overlays);
    let show_edit_overlays = rememberMutableStateOf(|| false);
    let caption = caption_field.text();
    let selected_audience = audience_state.get();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("story-edit-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            StyledTextField(
                caption_field,
                InputFieldSpec::single_line("Edit story caption…"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("story-edit-caption-input"),
                palette,
            );
            AudienceSelectorRow(audience_state, "story-edit-audience", palette);
            let overlays_open = show_edit_overlays.get();
            let cap = caption.clone();
            let aud = selected_audience.clone();
            let overlay_save = overlay_editor.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let cap = cap.clone();
                    let aud = aud.clone();
                    let overlay_save = overlay_save.clone();
                    PillButtonEnabled(
                        "Save Story".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty().test_tag("story-edit-save"),
                        move || {
                            vm.get().on_edit(StoryEditDraft {
                                peer,
                                story_id,
                                caption: cap.clone(),
                                audience: aud.clone(),
                                overlays: overlay_save.build_overlays(),
                            });
                            show_edit.set(false);
                        },
                    );
                    PillButton(
                        if overlays_open {
                            "Hide Overlays"
                        } else {
                            "Edit Overlays"
                        }
                        .to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty().test_tag("story-edit-overlays-toggle"),
                        move || show_edit_overlays.set(!overlays_open),
                    );
                },
            );
            if overlays_open {
                crate::story_extras_ui::StoryOverlayControls(
                    overlay_editor.clone(),
                    "story-edit",
                    palette,
                );
            }
        },
    );
}

#[composable]
fn StoryViewersPanel(
    viewers: StoryViewersState,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let peer = viewers.peer;
    let story_id = viewers.story_id;
    let summary = format!(
        "{} views · {} forwards · {} reactions",
        viewers.views_count, viewers.forwards_count, viewers.reactions_count
    );

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("story-viewers-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                summary.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            if let Some(err) = viewers.error.clone() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            if viewers.loading {
                Text(
                    "Loading viewers…",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
                return;
            }
            for row in &viewers.viewers {
                let uid = row.user_id;
                let name = row.display_name.clone();
                let react = row.reaction.clone().unwrap_or_default();
                key(uid, move || {
                    Row(
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("story-viewer-row-{uid}")),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Text(
                                name.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                            );
                            if !react.is_empty() {
                                Text(
                                    react.clone(),
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                                );
                            }
                        },
                    );
                });
            }
            if viewers.next_offset.is_some() {
                let loading_more = viewers.loading_more;
                PillButtonEnabled(
                    if loading_more {
                        "Loading more…"
                    } else {
                        "Load more viewers"
                    }
                    .to_owned(),
                    palette.accent_soft,
                    palette.accent_text,
                    !loading_more,
                    Modifier::empty().test_tag("story-viewers-more"),
                    move || {
                        vm.get()
                            .on_load_viewers(peer, story_id, StoryViewersPage::NextPage);
                    },
                );
            }
        },
    );
}

#[composable]
fn StoryComposerDialog(
    state: Arc<StoriesState>,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let caption_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let audience = rememberMutableStateOf(|| StoryAudience::Everyone);
    let period_secs = rememberMutableStateOf(|| DEFAULT_STORY_PERIOD_SECS);
    let pinned = rememberMutableStateOf(|| false);
    let noforwards = rememberMutableStateOf(|| false);
    let capture_mode =
        rememberMutableStateOf(|| crate::story_camera_capture::StoryCaptureMode::FileCard);
    let staged_media =
        rememberMutableStateOf(|| None::<crate::story_camera_capture::StagedStoryMedia>);
    let overlay_editor = crate::story_extras_ui::remember_story_overlay_editor(
        crangram_client::StoryOverlays::default(),
    );
    let show_overlays = rememberMutableStateOf(|| false);
    let composer_scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let on_close = Callback::new(move || vm.get().on_close_composer());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let on_close = on_close.clone();
        let overlay_editor = overlay_editor.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let close_btn = on_close.clone();
            let overlay_editor = overlay_editor.clone();
            let caption_now = caption_field.text();
            let aud_now = audience.get();
            let period_now = period_secs.get();
            let pin_now = pinned.get();
            let nofwd_now = noforwards.get();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 480.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .vertical_scroll(composer_scroll, false)
                .padding(16.0)
                .test_tag("story-composer-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_row = close_btn.clone();
                    let header_title = match state.channel_quota.as_ref() {
                        Some(q) => format!("Channel Story · {}", q.channel_title),
                        None => "Publish Story".to_owned(),
                    };
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_row.clone();
                            Text(
                                header_title.clone(),
                                Modifier::empty().test_tag("story-composer-title"),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("story-composer-close"),
                                move || c.call(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    if let Some(quota) = state.channel_quota.clone() {
                        let status_text = if quota.loading {
                            "Checking channel story quota & boost status…".to_owned()
                        } else {
                            let next_part = quota
                                .next_level_boosts
                                .map_or(String::new(), |n| format!(" / {n}"));
                            format!(
                                "Level {} · {} boosts{next_part} · {} free story slot(s) left",
                                quota.level, quota.boosts, quota.remaining_count
                            )
                        };
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .rounded_corners(12.0)
                                .background(palette.surface)
                                .padding(10.0)
                                .test_tag("channel-story-quota-badge"),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                            move || {
                                Text(
                                    status_text.clone(),
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                );
                                if let Some(err) = quota.error.as_deref() {
                                    Text(
                                        err.to_owned(),
                                        Modifier::empty().test_tag("channel-story-quota-error"),
                                        text_style(11.5, FontWeight::NORMAL, palette.danger_red),
                                    );
                                }
                                if let Some(url) = quota.boost_url.clone() {
                                    PillButton(
                                        "Copy Boost Link".to_owned(),
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("channel-story-copy-boost"),
                                        move || {
                                            cranpose::clipboard_session::clipboard_write_text(&url);
                                        },
                                    );
                                }
                            },
                        );
                    }

                    if let Some(repost) = state.pending_repost.clone() {
                        crate::story_extras_ui::PendingRepostBanner(repost, palette);
                    }

                    if let Some(err) = state.publish_error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("story-composer-error"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }

                    StyledTextField(
                        caption_field,
                        InputFieldSpec::single_line("Story caption…"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("story-composer-caption"),
                        palette,
                    );

                    crate::story_camera_capture::StoryCaptureModeStrip(
                        capture_mode,
                        staged_media,
                        palette,
                    );

                    Text(
                        "Audience",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::BOLD, palette.text_secondary),
                    );
                    AudienceSelectorRow(audience, "story-audience", palette);

                    Text(
                        "Expiration",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::BOLD, palette.text_secondary),
                    );
                    let periods = STORY_EXPIRATION_PRESETS
                        .iter()
                        .map(|&(secs, label)| {
                            (
                                secs,
                                Segment::tagged(label, format!("story-period-{label}")),
                            )
                        })
                        .collect();
                    ChoiceRow(periods, period_secs.get(), palette, move |secs| {
                        period_secs.set(secs)
                    });

                    let overlays_open = show_overlays.get();
                    SwitchRow(
                        SwitchLabel::new("Pin to highlights", "story-composer-pin"),
                        pinned.get(),
                        palette,
                        move |is_on| pinned.set(is_on),
                    );
                    SwitchRow(
                        SwitchLabel::new("Protect from forwarding", "story-composer-noforwards"),
                        noforwards.get(),
                        palette,
                        move |is_on| noforwards.set(is_on),
                    );
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(8.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            PillButton(
                                if overlays_open {
                                    "Hide Overlays"
                                } else {
                                    "Overlays"
                                }
                                .to_owned(),
                                if overlays_open {
                                    palette.accent_soft
                                } else {
                                    palette.surface
                                },
                                palette.accent_text,
                                Modifier::empty().test_tag("story-composer-overlays-toggle"),
                                move || show_overlays.set(!overlays_open),
                            );
                        },
                    );
                    if overlays_open {
                        crate::story_extras_ui::StoryOverlayControls(
                            overlay_editor.clone(),
                            "story-composer",
                            palette,
                        );
                    }

                    let cap = caption_now.clone();
                    let aud = aud_now.clone();
                    let target_channel = state.composer_target;
                    let quota_allows = state
                        .channel_quota
                        .as_ref()
                        .is_none_or(|q| !q.loading && q.can_post);
                    let overlays_publish = overlay_editor.clone();
                    let repost_publish = state.pending_repost.clone();
                    PillButtonEnabled(
                        if state.publishing {
                            "Publishing…"
                        } else if target_channel.is_some() {
                            "Publish Channel Story"
                        } else {
                            "Publish Story"
                        }
                        .to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !state.publishing && quota_allows,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("story-composer-publish"),
                        move || {
                            let (media_bytes, file_name, mime_type) =
                                match staged_media.get_non_reactive() {
                                    Some(media) => {
                                        (media.bytes.to_vec(), media.file_name, media.mime_type)
                                    }
                                    None => (
                                        FALLBACK_STORY_CARD_PNG.to_vec(),
                                        "story.png".to_owned(),
                                        "image/png".to_owned(),
                                    ),
                                };
                            let draft = StoryDraft {
                                media_bytes,
                                file_name,
                                mime_type,
                                caption: cap.clone(),
                                audience: aud.clone(),
                                period_secs: period_now,
                                pinned: pin_now,
                                noforwards: nofwd_now,
                                overlays: overlays_publish.build_overlays(),
                                repost_source: repost_publish.clone(),
                            };
                            if let Some(channel) = target_channel {
                                vm.get().on_publish_channel(channel, draft);
                            } else {
                                vm.get().on_publish(draft);
                            }
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn StoryCollectionDialog(
    state: Arc<StoriesState>,
    kind: StoryCollectionKind,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let on_close = Callback::new(move || vm.get().on_close_collection());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let close_btn = on_close.clone();
            let title = match kind {
                StoryCollectionKind::Archive => "Stories Archive",
                StoryCollectionKind::Highlights => "Profile Highlights",
            };
            let items = match kind {
                StoryCollectionKind::Archive => state.archive_stories.clone(),
                StoryCollectionKind::Highlights => state.highlight_stories.clone(),
            };

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(320.0, 520.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(320.0, 640.0)
                .padding(16.0)
                .test_tag("story-collection-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_row = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_row.clone();
                            Text(
                                title,
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("story-collection-close"),
                                move || c.call(),
                            );
                        },
                    );
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            PillButton(
                                "Archive".to_owned(),
                                if kind == StoryCollectionKind::Archive {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if kind == StoryCollectionKind::Archive {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty().test_tag("story-collection-tab-archive"),
                                move || vm.get().on_open_collection(StoryCollectionKind::Archive),
                            );
                            PillButton(
                                "Highlights".to_owned(),
                                if kind == StoryCollectionKind::Highlights {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if kind == StoryCollectionKind::Highlights {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty().test_tag("story-collection-tab-highlights"),
                                move || {
                                    vm.get().on_open_collection(StoryCollectionKind::Highlights);
                                },
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    if let Some(err) = state.collection_error.clone() {
                        Text(
                            err,
                            Modifier::empty(),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }
                    if state.collection_loading {
                        Text(
                            "Loading stories…",
                            Modifier::empty().test_tag("story-collection-loading"),
                            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                        return;
                    }

                    let busy = state.action_busy;
                    let list_items = items.clone();
                    Box(
                        Modifier::empty().fill_max_width().weight(1.0),
                        BoxSpec::new(),
                        move || {
                            let rows = list_items.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_size()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 2.0, 10.0, 8.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    if rows.is_empty() {
                                        Text(
                                            "No stories in this collection yet.",
                                            Modifier::empty(),
                                            text_style(
                                                13.0,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                        return;
                                    }
                                    for st in &rows {
                                        let entry = st.clone();
                                        key(entry.id, move || {
                                            CollectionStoryRow(entry.clone(), busy, vm, palette);
                                        });
                                    }
                                },
                            );
                            CrangramVerticalScrollbar(
                                scroll,
                                palette,
                                Modifier::empty()
                                    .align(Alignment::CENTER_END)
                                    .fill_max_height(),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn CollectionStoryRow(
    story: StoryEntry,
    busy: bool,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let peer = story.peer;
    let id = story.id;
    let pinned = story.pinned;
    let label = if story.caption.is_empty() {
        format!("Story #{id} · {}", story.media_summary)
    } else {
        story.caption.clone()
    };
    let meta = format!(
        "{} views · {} reactions",
        story.views_count, story.reactions_count
    );

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("story-collection-row-{id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            TextWithOptions(
                label.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            Text(
                meta.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    if !matches!(story.media_kind, crangram_client::StoryMediaKind::Live(_)) {
                        PillButtonEnabled(
                            "View".to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            !busy,
                            Modifier::empty().test_tag(format!("story-collection-view-{id}")),
                            move || vm.get().on_open_viewer(peer, Some(id)),
                        );
                    }
                    let next_pin = if pinned {
                        StoryPinAction::Unpin
                    } else {
                        StoryPinAction::Pin
                    };
                    PillButtonEnabled(
                        if pinned { "Unpin" } else { "Pin" }.to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag(format!("story-collection-pin-{id}")),
                        move || vm.get().on_toggle_highlight(peer, id, next_pin),
                    );
                    PillButtonEnabled(
                        "Delete".to_owned(),
                        palette.surface_elevated,
                        palette.danger_red,
                        !busy,
                        Modifier::empty().test_tag(format!("story-collection-delete-{id}")),
                        move || vm.get().on_delete(peer, id),
                    );
                },
            );
        },
    );
}

#[composable]
fn AudienceSelectorRow(
    audience: cranpose::prelude::MutableState<StoryAudience>,
    tag_prefix: &'static str,
    palette: CrangramPalette,
) {
    let options = [
        ("Everyone", "everyone", StoryAudience::Everyone),
        ("Contacts", "contacts", StoryAudience::Contacts),
        (
            "Close Friends",
            "close-friends",
            StoryAudience::CloseFriends,
        ),
    ];
    let choices = options
        .into_iter()
        .map(|(label, slug, choice)| {
            (
                choice,
                Segment::tagged(label, format!("{tag_prefix}-{slug}")),
            )
        })
        .collect();
    ChoiceRow(choices, audience.get(), palette, move |choice| {
        audience.set(choice)
    });
}

// Valid minimal 1x1 PNG image used when publishing a text/card story without a picked file.
const FALLBACK_STORY_CARD_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0x38, 0x8F, 0xE7, 0x00,
    0x00, 0x01, 0x4E, 0x00, 0xF5, 0x72, 0xC8, 0x2B, 0x22, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];
