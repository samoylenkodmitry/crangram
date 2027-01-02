//! The share recipient is independent of the open conversation.
use std::sync::Arc;

use crangram_client::{ForumPaging, ShareForum};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Column, ColumnSpec, LaunchedEffect, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Text, TextFieldState, composable, remember,
        rememberLazyListState,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::IncomingShareViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, FocusRef, InputFieldSpec, PillButton, StyledTextField, glass_modal_modifier,
    },
};

#[composable]
pub(super) fn TopicPicker(
    vm: Handle<IncomingShareViewModel>,
    name: String,
    forum: Option<Arc<ShareForum>>,
    palette: CrangramPalette,
) {
    let search = remember(|| TextFieldState::new("")).with(|s| *s);
    let back = Callback::new(move || vm.get().on_change());
    crate::list_actions::ActionDialog(back, move |place| {
        let title = format!("Choose a topic in {name}");
        let forum = forum.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let forum = forum.clone();
            let title = title.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(260.0, 560.0)
                .padding(16.0)
                .test_tag("incoming-share-topics"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let focus = remember(FocusRef::new).with(Clone::clone);
                    Text(
                        title.clone(),
                        Modifier::empty()
                            .fill_max_width()
                            .heading()
                            .focus_requester(focus.as_requester())
                            .focusable(),
                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                    );
                    LaunchedEffect((), async move |_| {
                        focus.request_focus();
                    });
                    if let Some(forum) = &forum {
                        StyledTextField(
                            search,
                            InputFieldSpec::single_line("Search loaded topics…"),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("incoming-share-topic-search"),
                            palette,
                        );
                        let filter = search.text().trim().to_lowercase();
                        cranpose::prelude::key(filter.as_str(), || {
                            TopicList(vm, Arc::clone(forum), &filter, palette);
                        });
                        match forum.paging {
                            ForumPaging::Loading => {
                                Text(
                                    "Loading topics…",
                                    Modifier::empty().live_region(cranpose::LiveRegionMode::Polite),
                                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            }
                            page => {
                                let label = match page {
                                    ForumPaging::More { .. } => "Load more topics",
                                    ForumPaging::Retry => "Retry loading topics",
                                    _ => "Refresh topics",
                                };
                                PillButton(
                                    label.into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("incoming-share-more-topics"),
                                    move || vm.get().on_more_topics(),
                                );
                            }
                        }
                    } else {
                        Text(
                            "This forum is no longer available. Choose a chat again.",
                            Modifier::empty().live_region(cranpose::LiveRegionMode::Assertive),
                            text_style(14.0, FontWeight::NORMAL, palette.danger_red),
                        );
                    }
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new().main_axis_spacing(8.0),
                        move || {
                            PillButton(
                                "Change chat".into(),
                                palette.surface,
                                palette.text_primary,
                                Modifier::empty().test_tag("incoming-share-change"),
                                move || vm.get().on_change(),
                            );
                            PillButton(
                                "Cancel".into(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("incoming-share-cancel"),
                                move || vm.get().on_cancel(),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn TopicList(
    vm: Handle<IncomingShareViewModel>,
    forum: Arc<ShareForum>,
    query: &str,
    palette: CrangramPalette,
) {
    let rows: Arc<[usize]> = forum
        .topics
        .iter()
        .enumerate()
        .filter_map(|(i, topic)| {
            (query.is_empty() || topic.title.to_lowercase().contains(query)).then_some(i)
        })
        .collect();
    let list = rememberLazyListState();
    LazyColumn(
        Modifier::empty()
            .fill_max_width()
            .weight(1.0)
            .clip_to_bounds(),
        list,
        LazyColumnSpec::new(),
        move |scope| {
            if rows.is_empty() && forum.paging != ForumPaging::Loading {
                scope.item(move || {
                    Text(
                        "No matching topics where you can post.",
                        Modifier::empty().padding(8.0),
                        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                });
            }
            let ids = Arc::clone(&rows);
            let keys = Arc::clone(&forum);
            let indices = Arc::clone(&rows);
            let source = Arc::clone(&forum);
            scope.items(
                LazyItems::new(rows.len()).key(move |i| keys.topics[ids[i]].id as u64),
                move |i| {
                    let topic = source.topics[indices[i]].clone();
                    PillButton(
                        topic.title.clone(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty()
                            .fill_max_width()
                            .padding_symmetric(0.0, 3.0)
                            .test_tag(format!("incoming-share-topic-{}", topic.id)),
                        move || vm.get().on_topic(&topic),
                    );
                },
            );
        },
    );
}
