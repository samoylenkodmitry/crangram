// The menu of an open chat, and the buttons that turn its notifications on again.

use crangram_client::model::ChatId;
use crangram_voip::protocol::CallMedia;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, LinearArrangement, Modifier, Point,
        Rect, Row, RowSpec, ScrollState, Text, VerticalAlignment, composable, remember,
        rememberMutableStateOf, window_insets,
    },
    text::FontWeight,
    widgets::PopupDismissable,
};
use cranpose_coroflow::Handle;

use crate::{
    chat_translation::ChatTranslation,
    glass::soft_indication,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    motion::{Entrance, entering},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
};

const WIDTH: f32 = 224.0;
const RADIUS: f32 = 22.0;
const ROW_HEIGHT: f32 = 44.0;

/// A person who can take a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Callee {
    pub(crate) user_id: i64,
    pub(crate) access_hash: i64,
    pub(crate) name: String,
}

/// What the menu of a chat offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChatMenu {
    pub(crate) chat: ChatId,
    pub(crate) is_muted: bool,
    pub(crate) translations_disabled: bool,
    pub(crate) translation: Option<ChatTranslation>,
    pub(crate) history: bool,
    pub(crate) topics: bool,
    pub(crate) pinned: bool,
    pub(crate) discussion: Option<i64>,
    pub(crate) security: bool,
    pub(crate) audio: Option<Callee>,
    pub(crate) video: Option<Callee>,
}

/// The button of the menu. The menu opens under it.
#[composable]
pub(crate) fn ChatMenuButton(
    menu: ChatMenu,
    size: f32,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let is_open = rememberMutableStateOf(|| false);
    let button = rememberMutableStateOf(|| Rect::from_size(cranpose::prelude::Size::ZERO));
    VectorIconButtonWithModifier(
        IconKind::More,
        IconButtonSpec::round(palette.surface, palette.text_primary, size),
        Modifier::empty()
            .test_tag("chat-menu-btn")
            .report_window_rect_state(button),
        move || is_open.set(true),
    );
    if !is_open.get() {
        return;
    }
    let anchor = button.get();
    PopupDismissable(
        anchor,
        Point::new(anchor.width - WIDTH, anchor.height + 6.0),
        move || is_open.set(false),
        move || ChatMenuCard(menu.clone(), palette, vm, move || is_open.set(false)),
    );
}

#[composable]
fn ChatMenuCard(
    menu: ChatMenu,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    close: impl Fn() + Copy + 'static,
) {
    let chat = menu.chat;
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    Column(
        crate::glass::raised(
            entering(Modifier::empty().width(WIDTH), Entrance::Piece(0)),
            RADIUS,
            palette,
        )
        .test_tag("chat-menu")
        .vertical_scroll(scroll, false)
        .padding(6.0),
        ColumnSpec::new(),
        move || {
            for (recipient, icon, label, media) in [
                (&menu.audio, IconKind::Phone, "Voice call", CallMedia::Audio),
                (&menu.video, IconKind::Video, "Video call", CallMedia::Video),
            ] {
                let Some(callee) = recipient.clone() else {
                    continue;
                };
                ChatMenuRow(icon, label, palette, move || {
                    close();
                    vm.get().on_start_call(
                        callee.user_id,
                        callee.access_hash,
                        callee.name.clone(),
                        media,
                    );
                });
            }
            if let Some(channel) = menu.discussion {
                ChatMenuRow(IconKind::Reply, "Discuss", palette, move || {
                    close();
                    vm.get().on_open_discussion(channel, None);
                });
            }
            if menu.security {
                ChatMenuRow(
                    IconKind::Shield,
                    "Secret chat settings",
                    palette,
                    move || {
                        close();
                        vm.get().on_open_secret_sheet();
                    },
                );
            }
            if menu.topics {
                ChatMenuRow(IconKind::Menu, "Topic layout", palette, move || {
                    close();
                    vm.get().on_open_topic_layouts();
                });
            }
            if menu.pinned {
                ChatMenuRow(IconKind::Pin, "Pinned messages", palette, move || {
                    close();
                    vm.get().on_open_pinned_list(chat);
                });
            }
            if menu.history {
                ChatMenuRow(IconKind::Calendar, "Jump to date", palette, move || {
                    close();
                    vm.get().on_open_history_calendar();
                });
            }
            ChatMenuRow(IconKind::Eye, "Chat info", palette, move || {
                close();
                vm.get().on_open_chat_info(chat);
            });
            ChatMenuRow(IconKind::Share, "Open in new window", palette, move || {
                close();
                vm.get().on_popout_chat(chat);
            });
            if let Some(translation) = menu.translation.clone() {
                let turned = translation.turned();
                ChatMenuRow(IconKind::Edit, translation.label(), palette, move || {
                    close();
                    vm.get().on_set_chat_auto_translate(chat, turned);
                });
            }
            if !chat.is_secret() {
                let (label, action) = if menu.translations_disabled {
                    (
                        "Enable translations",
                        crangram_client::PeerTranslationAction::Enable,
                    )
                } else {
                    (
                        "Disable translations",
                        crangram_client::PeerTranslationAction::Disable,
                    )
                };
                ChatMenuRow(IconKind::Document, label, palette, move || {
                    close();
                    vm.get().on_toggle_peer_translations(chat, action);
                });
            }
            let (icon, label) = if menu.is_muted {
                (IconKind::Speaker, "Unmute")
            } else {
                (IconKind::Muted, "Mute")
            };
            ChatMenuRow(icon, label, palette, move || {
                close();
                vm.get().on_toggle_mute(chat);
            });
        },
    );
}

#[composable]
fn ChatMenuRow(
    icon: IconKind,
    label: impl Into<String>,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let label = label.into();
    Row(
        Modifier::empty()
            .fill_max_width()
            .height(ROW_HEIGHT)
            .rounded_corners(RADIUS - 6.0)
            .clickable_with_indication(soft_indication(palette), move |_: Point| on_click())
            .padding_symmetric(12.0, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(12.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(icon, palette.accent_text, 18.0);
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
            );
        },
    );
}

/// Turns the notifications on again from the header of a muted chat.
#[composable]
pub(crate) fn UnmuteButton(chat: ChatId, palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    VectorIconButtonWithModifier(
        IconKind::Muted,
        IconButtonSpec::compact(Color::TRANSPARENT, palette.accent_text, 34.0),
        Modifier::empty()
            .test_tag("chat-unmute")
            .content_description("Unmute"),
        move || vm.get().on_toggle_mute(chat),
    );
}

/// Takes the place of the composer in a muted channel.
#[composable]
pub(crate) fn UnmuteBar(chat: ChatId, palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    let bottom = window_insets().safe_area.bottom;
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_each(12.0, 6.0, 12.0, bottom + 8.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Row(
                crate::glass::panel(
                    Modifier::empty().height(46.0).fill_max_width(),
                    23.0,
                    palette.surface,
                )
                .test_tag("chat-unmute")
                .clickable(move |_: Point| vm.get().on_toggle_mute(chat)),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedByAligned {
                        spacing: 8.0,
                        bias: 0.0,
                    })
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Speaker, palette.accent_text, 16.0);
                    Text(
                        "UNMUTE",
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
        },
    );
}
