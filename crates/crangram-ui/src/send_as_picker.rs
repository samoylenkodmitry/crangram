//! Liquid Glass posting identity picker (`channels.getSendAs` / `messages.saveDefaultSendAs`).

use std::sync::Arc;

use crangram_client::{ChatId, LiveStoryTarget, SendAsOption, SendAsState};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LinearArrangement, Modifier, Point, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable, rememberLazyListState,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::{ChatViewModel, StoriesViewModel},
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, PillButton, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(crate) fn SendAsComposerButton(
    state: SendAsState,
    palette: CrangramPalette,
    on_open: Callback,
) {
    let active = state
        .selected_option()
        .or_else(|| state.peers.first())
        .cloned();
    let Some(opt) = active else {
        return;
    };
    Box(
        crate::glass::panel(
            Modifier::empty().size_points(38.0, 38.0),
            19.0,
            palette.surface,
        )
        .clickable(move |_: Point| on_open.call())
        .test_tag("composer-send-as-btn"),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Avatar(
                opt.title.clone(),
                AvatarSpec {
                    color_index: opt.avatar_color,
                    size: 30.0,
                    online: false,
                    is_secret: false,
                    ring_color: palette.accent,
                    cache_key: Some(format!("send-as-{}", opt.peer.stable_key())),
                    image_bytes: opt.avatar_bytes.clone(),
                },
                palette,
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SendAsSurface {
    Chat(Handle<ChatViewModel>),
    Story(Handle<StoriesViewModel>, LiveStoryTarget),
}

impl SendAsSurface {
    fn title(self) -> &'static str {
        match self {
            Self::Chat(_) => "Send message as",
            Self::Story(..) => "Default author for this live story",
        }
    }

    fn reload(self, chat: ChatId) {
        match self {
            Self::Chat(vm) => vm.get().on_refresh_send_as(chat),
            Self::Story(vm, target) => vm.get().on_load_authors(target),
        }
    }

    fn select(self, chat: ChatId, peer: ChatId) {
        match self {
            Self::Chat(vm) => vm.get().on_select_send_as(chat, peer),
            Self::Story(vm, target) => vm.get().on_select_author(target, peer),
        }
    }
}

#[composable]
pub(crate) fn SendAsPickerDialog(
    state: SendAsState,
    surface: SendAsSurface,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let list_state = rememberLazyListState();
    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let chat = state.chat;
            let peers: Arc<[SendAsOption]> = Arc::from(state.peers.as_slice());
            let selected = state.selected;
            let loading = state.loading;
            let saving = state.saving;
            let error = state.error.clone();
            let close_hdr = on_close.clone();
            let close_row = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(0.0, 420.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .padding(12.0)
                .test_tag("send-as-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    Row(
                        Modifier::empty()
                            .fill_max_width()
                            .padding_each(2.0, 0.0, 0.0, 0.0),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            TextWithOptions(
                                surface.title().to_owned(),
                                Modifier::empty().weight(1.0),
                                text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            if loading || saving {
                                CircularProgressIndicator(
                                    Modifier::empty().size_points(15.0, 15.0),
                                    palette.accent,
                                    2.0,
                                );
                            }
                            let close_cb = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("send-as-close-btn"),
                                move || close_cb.call(),
                            );
                        },
                    );

                    if let Some(err_text) = error.clone() {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .background(palette.danger_soft)
                                .rounded_corners(14.0)
                                .padding_symmetric(10.0, 8.0),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                VectorIcon(IconKind::Alert, palette.danger_red, 16.0);
                                Text(
                                    err_text.clone(),
                                    Modifier::empty().weight(1.0).test_tag("send-as-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                );
                                PillButton(
                                    "Retry".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("send-as-retry-btn"),
                                    move || surface.reload(chat),
                                );
                            },
                        );
                    }

                    let rows = Arc::clone(&peers);
                    let close_box = close_row.clone();
                    let list_height = ((rows.len() as f32) * 58.0).clamp(58.0, 320.0);
                    Box(
                        Modifier::empty()
                            .weight_with_fill(1.0, false)
                            .height(list_height)
                            .fill_max_width()
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let rows = Arc::clone(&rows);
                            let close_item = close_box.clone();
                            LazyColumn(
                                Modifier::empty().fill_max_size(),
                                list_state,
                                LazyColumnSpec::new(),
                                move |scope| {
                                    let rows = Arc::clone(&rows);
                                    let close_item = close_item.clone();
                                    scope.items(LazyItems::new(rows.len()), move |idx| {
                                        let opt = rows[idx].clone();
                                        let is_selected = selected == Some(opt.peer);
                                        let locked = opt.premium_required
                                            && matches!(surface, SendAsSurface::Chat(_));
                                        let peer_id = opt.peer;
                                        let close_cb = close_item.clone();
                                        Box(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .padding_symmetric(0.0, 3.0),
                                            BoxSpec::new(),
                                            move || {
                                                let opt = opt.clone();
                                                let close_click = close_cb.clone();
                                                let mut row_mod = Modifier::empty()
                                                    .fill_max_width()
                                                    .background(if is_selected {
                                                        palette.accent_soft
                                                    } else {
                                                        palette.surface
                                                    })
                                                    .rounded_corners(14.0);
                                                if !locked && !saving && !loading {
                                                    row_mod = row_mod.clickable(move |_: Point| {
                                                        surface.select(chat, peer_id);
                                                        close_click.call();
                                                    });
                                                }
                                                Row(
                                                    row_mod
                                                        .padding_symmetric(10.0, 8.0)
                                                        .test_tag(format!("send-as-opt-{idx}")),
                                                    RowSpec::new()
                                                        .horizontal_arrangement(
                                                            LinearArrangement::SpacedBy(10.0),
                                                        )
                                                        .vertical_alignment(
                                                            VerticalAlignment::CenterVertically,
                                                        ),
                                                    move || {
                                                        Avatar(
                                                            opt.title.clone(),
                                                            AvatarSpec {
                                                                color_index: opt.avatar_color,
                                                                size: 36.0,
                                                                online: false,
                                                                is_secret: false,
                                                                ring_color: palette.surface,
                                                                cache_key: Some(format!(
                                                                    "send-as-{}",
                                                                    opt.peer.stable_key()
                                                                )),
                                                                image_bytes: opt
                                                                    .avatar_bytes
                                                                    .clone(),
                                                            },
                                                            palette,
                                                        );
                                                        let title = opt.title.clone();
                                                        let sub = option_subtitle(&opt);
                                                        Column(
                                                            Modifier::empty().weight(1.0),
                                                            ColumnSpec::new().vertical_arrangement(
                                                                LinearArrangement::SpacedBy(1.5),
                                                            ),
                                                            move || {
                                                                TextWithOptions(
                                                                    title.clone(),
                                                                    Modifier::empty(),
                                                                    text_style(
                                                                        14.0,
                                                                        FontWeight::SEMI_BOLD,
                                                                        if locked {
                                                                            palette.text_secondary
                                                                        } else {
                                                                            palette.text_primary
                                                                        },
                                                                    ),
                                                                    single_line_options(),
                                                                );
                                                                if !sub.is_empty() {
                                                                    TextWithOptions(
                                                                        sub.clone(),
                                                                        Modifier::empty(),
                                                                        text_style(
                                                                            12.0,
                                                                            FontWeight::MEDIUM,
                                                                            palette.text_secondary,
                                                                        ),
                                                                        single_line_options(),
                                                                    );
                                                                }
                                                            },
                                                        );
                                                        if locked {
                                                            Text(
                                                                "Premium",
                                                                Modifier::empty(),
                                                                text_style(
                                                                    11.5,
                                                                    FontWeight::SEMI_BOLD,
                                                                    palette.text_muted,
                                                                ),
                                                            );
                                                        } else if is_selected {
                                                            VectorIcon(
                                                                IconKind::Check,
                                                                palette.accent_text,
                                                                16.0,
                                                            );
                                                        }
                                                    },
                                                );
                                            },
                                        );
                                    });
                                },
                            );
                            CrangramVerticalScrollbar(
                                list_state,
                                palette,
                                Modifier::empty().align(Alignment::CENTER_END),
                            );
                        },
                    );
                },
            );
        });
    });
}

fn option_subtitle(opt: &SendAsOption) -> String {
    match (&opt.username, opt.subtitle.is_empty()) {
        (Some(u), false) => format!("@{u} · {}", opt.subtitle),
        (Some(u), true) => format!("@{u}"),
        (None, false) => opt.subtitle.clone(),
        (None, true) => String::new(),
    }
}
