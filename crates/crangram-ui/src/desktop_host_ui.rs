// Cross-platform Desktop System Tray, OS Menu Bar, and Multi-Window Popout Chat surfaces
// powered directly by Cranpose's `Tray`, `MenuBar`, and `Modifier::window(WindowConfig)` APIs.

use std::sync::Arc;

use crangram_client::{ChatId, ChatMessage, ClientCommand, client::DispatchFeedback};
use cranpose::{
    KeyShortcut, Menu, MenuBar, MenuEntry, MenuItem, Tray, TraySpec, WindowConfig,
    WindowModifierExt,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, ImageBitmap, Key, LazyColumn, LazyColumnSpec,
        LazyItems, LazyListScope, LinearArrangement, Modifier, Modifiers, PaddingValues, Point,
        Row, RowSpec, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable, key,
        remember, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    presentation::{AppEvent, AppMessages, NewChatStart},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, GlassHairline, InputFieldSpec, PillButton, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

const MAX_POPOUT_WINDOWS: usize = 4;
const TRAY_ICON_SIZE: u32 = 32;

#[derive(Clone, PartialEq, Eq)]
struct PopoutChat {
    chat: ChatId,
    topic_id: Option<i32>,
    title: String,
}

impl PopoutChat {
    fn window_key(&self) -> u64 {
        let chat_bits = self.chat.stable_key() as u64;
        let topic_bits = self.topic_id.map_or(0u64, |id| (id as u64) ^ 0x9e37_79b9);
        chat_bits.rotate_left(17) ^ topic_bits
    }
}

#[composable]
pub(crate) fn DesktopHostSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let popout_chats = rememberMutableStateOf(Vec::<PopoutChat>::new);

    CollectFlow((), messages.get().events(), move |event| {
        if let AppEvent::PopoutChat {
            chat,
            topic_id,
            title,
        } = event
        {
            let mut next = popout_chats.get_non_reactive();
            if let Some(existing) = next
                .iter_mut()
                .find(|entry| entry.chat == chat && entry.topic_id == topic_id)
            {
                existing.title = title;
            } else {
                if next.len() >= MAX_POPOUT_WINDOWS {
                    next.remove(0);
                }
                next.push(PopoutChat {
                    chat,
                    topic_id,
                    title,
                });
            }
            popout_chats.set(next);
        }
    });

    DesktopTrayAndMenus(services, messages);

    let open_popouts = popout_chats.get();
    for entry in open_popouts {
        let target_chat = entry.chat;
        let target_topic = entry.topic_id;
        let win_key = entry.window_key();
        let title = entry.title;
        key(win_key, move || {
            let window_title = format!("{title} — CranGram");
            let close_for_os = move || {
                let mut next = popout_chats.get_non_reactive();
                next.retain(|item| !(item.chat == target_chat && item.topic_id == target_topic));
                popout_chats.set(next);
            };
            let close_for_btn = move || {
                let mut next = popout_chats.get_non_reactive();
                next.retain(|item| !(item.chat == target_chat && item.topic_id == target_topic));
                popout_chats.set(next);
            };
            let surface_title = title.clone();
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .test_tag(format!("popout-chat-window-{}", target_chat.stable_key()))
                    .window(
                        WindowConfig::new(window_title, 460.0, 680.0)
                            .with_min_size(340.0, 440.0)
                            .on_close_requested(close_for_os),
                    ),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    PopoutChatSurface(
                        target_chat,
                        target_topic,
                        surface_title.clone(),
                        services,
                        palette,
                        close_for_btn,
                    );
                },
            );
        });
    }
}

#[composable]
fn DesktopTrayAndMenus(services: Handle<AppServices>, messages: Handle<AppMessages>) {
    let dialogs_slice = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let active_chat = services
        .get()
        .telegram
        .active_chat()
        .collectAsStateWithLifecycle()
        .get();
    let messages_slice = services
        .get()
        .telegram
        .messages()
        .collectAsStateWithLifecycle()
        .get();
    let active_topic_id = if messages_slice.source == active_chat {
        messages_slice.active_forum_topic_id
    } else {
        None
    };
    let profile = services
        .get()
        .telegram
        .profile()
        .collectAsStateWithLifecycle()
        .get();

    let total_unread: u32 = dialogs_slice
        .dialogs
        .iter()
        .filter(|dialog| !dialog.muted && dialog.folder_id != 1)
        .fold(0u32, |acc, dialog| {
            let count = if dialog.unread_count > 0 {
                dialog.unread_count
            } else if dialog.unread_mark {
                1
            } else {
                0
            };
            acc.saturating_add(count)
        });
    let active_title = active_chat.map(|chat| {
        dialogs_slice
            .dialogs
            .iter()
            .find(|dialog| dialog.id == chat)
            .map_or_else(|| "Chat".to_owned(), |dialog| dialog.title.clone())
    });
    let self_chat = profile.as_ref().map(|user| ChatId::User(user.user_id));

    let tooltip = if total_unread > 0 {
        format!("CranGram · {total_unread} unread")
    } else {
        "CranGram".to_owned()
    };

    let mut tray_entries = Vec::with_capacity(6);
    if let Some(saved_id) = self_chat {
        tray_entries.push(MenuEntry::Item(MenuItem::new(
            "Saved Messages",
            move || {
                services
                    .get()
                    .telegram
                    .dispatch(ClientCommand::OpenChat(Some(saved_id)));
            },
        )));
    }
    tray_entries.push(MenuEntry::Item(MenuItem::new("New Message", move || {
        messages
            .get()
            .send(AppEvent::OpenNewChat(NewChatStart::Contacts));
    })));
    tray_entries.push(MenuEntry::Item(MenuItem::new("Search Chats", move || {
        messages.get().send(AppEvent::FocusSearch);
    })));
    if let (Some(chat), Some(title)) = (active_chat, active_title.clone()) {
        tray_entries.push(MenuEntry::Item(MenuItem::new(
            "Open Active Chat in New Window",
            move || {
                messages.get().send(AppEvent::PopoutChat {
                    chat,
                    topic_id: active_topic_id,
                    title: title.clone(),
                });
            },
        )));
    }
    tray_entries.push(MenuEntry::Separator);
    tray_entries.push(MenuEntry::Item(MenuItem::new("Settings", move || {
        messages
            .get()
            .send(AppEvent::OpenSettings(Default::default()));
    })));

    if let Some(icon) = remember(crangram_tray_icon).with(Clone::clone) {
        Tray(TraySpec::new(icon, tooltip).templated().menu(tray_entries));
    }

    let mut file_menu = Menu::new("File").item(
        MenuItem::new("New Message", move || {
            messages
                .get()
                .send(AppEvent::OpenNewChat(NewChatStart::Contacts));
        })
        .shortcut(KeyShortcut::new(Key::N, Modifiers::COMMAND)),
    );
    if let Some(saved_id) = self_chat {
        file_menu = file_menu.item(MenuItem::new("Saved Messages", move || {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::OpenChat(Some(saved_id)));
        }));
    }
    file_menu = file_menu.separator().item(
        MenuItem::new("Settings", move || {
            messages
                .get()
                .send(AppEvent::OpenSettings(Default::default()));
        })
        .shortcut(KeyShortcut::new(Key::Comma, Modifiers::COMMAND)),
    );

    let popout_title = active_title.unwrap_or_else(|| "Chat".to_owned());
    let chat_menu = Menu::new("Chat")
        .item(
            MenuItem::new("Search Chats", move || {
                messages.get().send(AppEvent::FocusSearch);
            })
            .shortcut(KeyShortcut::new(Key::K, Modifiers::COMMAND)),
        )
        .item(
            MenuItem::new("Open in New Window", move || {
                if let Some(chat) = active_chat {
                    messages.get().send(AppEvent::PopoutChat {
                        chat,
                        topic_id: active_topic_id,
                        title: popout_title.clone(),
                    });
                }
            })
            .enabled(active_chat.is_some()),
        )
        .item(
            MenuItem::new("Search in Chat", move || {
                if let Some(chat) = active_chat {
                    messages.get().send(AppEvent::SearchInChat(chat));
                }
            })
            .enabled(active_chat.is_some())
            .shortcut(KeyShortcut::new(Key::F, Modifiers::COMMAND)),
        );

    MenuBar(vec![file_menu, chat_menu]);
}

#[composable]
fn PopoutChatSurface(
    chat: ChatId,
    topic_id: Option<i32>,
    title: String,
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: impl Fn() + Copy + 'static,
) {
    let active_chat = services
        .get()
        .telegram
        .active_chat()
        .collectAsStateWithLifecycle()
        .get();
    let messages_slice = services
        .get()
        .telegram
        .messages()
        .collectAsStateWithLifecycle()
        .get();
    let is_matching_view = active_chat == Some(chat)
        && messages_slice.source == Some(chat)
        && messages_slice.active_forum_topic_id == topic_id;
    let cached_messages = rememberMutableStateOf(|| Arc::<[ChatMessage]>::from([]));
    if is_matching_view && cached_messages.get_non_reactive() != messages_slice.active_messages {
        cached_messages.set(Arc::clone(&messages_slice.active_messages));
    }
    let display_messages = if is_matching_view {
        messages_slice.active_messages
    } else {
        cached_messages.get()
    };

    let composer = remember(|| TextFieldState::new("")).with(|state| *state);
    let list_state = rememberLazyListState();
    let avatar_color = (chat.stable_key().unsigned_abs() % 8) as u8;
    let send_message = move || {
        let text = composer.text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let feedback =
            services
                .get()
                .telegram
                .dispatch_with_feedback(ClientCommand::SendPopoutText {
                    chat,
                    topic_id,
                    text,
                });
        if feedback == DispatchFeedback::Handled {
            composer.set_text("");
        }
    };

    let chat_key = chat.stable_key();
    let header_title = title;
    Column(
        glass_modal_modifier(
            Modifier::empty()
                .fill_max_size()
                .width_in(320.0, 520.0)
                .height_in(360.0, 720.0),
            20.0,
            palette,
        )
        .padding(14.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let hdr_title = header_title.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let row_title = hdr_title.clone();
                    Row(
                        Modifier::empty().weight(1.0),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Avatar(
                                row_title.clone(),
                                AvatarSpec {
                                    color_index: avatar_color,
                                    size: 32.0,
                                    online: false,
                                    is_secret: chat.is_secret(),
                                    ring_color: palette.sidebar_bg,
                                    cache_key: None,
                                    image_bytes: None,
                                },
                                palette,
                            );
                            TextWithOptions(
                                row_title.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(15.0, FontWeight::SEMI_BOLD, palette.text_primary),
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
                            PillButton(
                                "Focus".to_owned(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty().test_tag(format!("popout-focus-{chat_key}")),
                                move || {
                                    let tg = &services.get().telegram;
                                    tg.dispatch(ClientCommand::OpenChat(Some(chat)));
                                    if topic_id.is_some() {
                                        tg.dispatch(ClientCommand::SelectForumTopic {
                                            chat,
                                            topic_id,
                                        });
                                    }
                                },
                            );
                            VectorIconButton(
                                IconKind::Close,
                                IconButtonSpec::compact(
                                    palette.surface,
                                    palette.text_secondary,
                                    30.0,
                                ),
                                on_close,
                            );
                        },
                    );
                },
            );
            GlassHairline(palette, 0.0, 0.0);
            if display_messages.is_empty() {
                Box(
                    Modifier::empty().fill_max_width().weight(1.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            "Select Focus to load full message history.",
                            Modifier::empty(),
                            text_style(13.0, FontWeight::NORMAL, palette.text_muted),
                        );
                    },
                );
            } else {
                let rows = Arc::clone(&display_messages);
                LazyColumn(
                    Modifier::empty().fill_max_width().weight(1.0),
                    list_state,
                    LazyColumnSpec::new()
                        .content_padding(PaddingValues::symmetric(0.0, 4.0))
                        .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move |scope| {
                        let list_rows = Arc::clone(&rows);
                        let key_rows = Arc::clone(&rows);
                        scope.items(
                            LazyItems::new(list_rows.len())
                                .key(move |idx| key_rows[idx].id as u64)
                                .content_type(|_| 0),
                            move |idx| {
                                let msg = list_rows[idx].clone();
                                let bubble_bg = if msg.outgoing {
                                    palette.bubble_out
                                } else {
                                    palette.bubble_in
                                };
                                let body_text = if msg.text.is_empty() {
                                    "[Attachment]".to_owned()
                                } else {
                                    msg.text
                                };
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new().horizontal_arrangement(if msg.outgoing {
                                        LinearArrangement::End
                                    } else {
                                        LinearArrangement::Start
                                    }),
                                    move || {
                                        let sender = msg.sender_name.clone();
                                        let body = body_text.clone();
                                        let time = msg.time_label.clone();
                                        Column(
                                            Modifier::empty()
                                                .width_in(80.0, 340.0)
                                                .background(bubble_bg)
                                                .rounded_corners(14.0)
                                                .padding_symmetric(10.0, 6.0),
                                            ColumnSpec::new().vertical_arrangement(
                                                LinearArrangement::SpacedBy(2.0),
                                            ),
                                            move || {
                                                if !msg.outgoing && !sender.is_empty() {
                                                    TextWithOptions(
                                                        sender.clone(),
                                                        Modifier::empty(),
                                                        text_style(
                                                            11.5,
                                                            FontWeight::SEMI_BOLD,
                                                            palette.accent_text,
                                                        ),
                                                        single_line_options(),
                                                    );
                                                }
                                                Text(
                                                    body.clone(),
                                                    Modifier::empty(),
                                                    text_style(
                                                        13.5,
                                                        FontWeight::NORMAL,
                                                        palette.text_primary,
                                                    ),
                                                );
                                                Text(
                                                    time.clone(),
                                                    Modifier::empty(),
                                                    text_style(
                                                        10.0,
                                                        FontWeight::NORMAL,
                                                        palette.text_muted,
                                                    ),
                                                );
                                            },
                                        );
                                    },
                                );
                            },
                        );
                    },
                );
            }
            GlassHairline(palette, 0.0, 0.0);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledTextField(
                        composer,
                        InputFieldSpec::single_line("Message…"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("popout-input-{chat_key}")),
                        palette,
                    );
                    Box(
                        Modifier::empty()
                            .test_tag(format!("popout-send-{chat_key}"))
                            .size_points(38.0, 38.0)
                            .background(palette.accent)
                            .rounded_corners(19.0)
                            .clickable(move |_: Point| send_message()),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            VectorIcon(IconKind::Send, palette.text_on_accent, 18.0);
                        },
                    );
                    PillButton(
                        "Close".to_owned(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty().test_tag(format!("popout-close-{chat_key}")),
                        on_close,
                    );
                },
            );
        },
    );
}

fn crangram_tray_icon() -> Option<ImageBitmap> {
    let size = TRAY_ICON_SIZE as usize;
    let mut pixels = vec![0u8; size * size * 4];
    let scale = TRAY_ICON_SIZE as f32;
    // Draw a crisp paper-plane triangle with cutout wing inside the 32x32 tray canvas.
    let tip = (0.88 * scale, 0.16 * scale);
    let left = (0.10 * scale, 0.48 * scale);
    let bottom = (0.56 * scale, 0.86 * scale);
    let fold = (0.42 * scale, 0.58 * scale);

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let in_upper = point_in_triangle((px, py), tip, left, fold);
            let in_lower = point_in_triangle((px, py), tip, fold, bottom);
            if in_upper || in_lower {
                let offset = (y * size + x) * 4;
                pixels[offset] = 56;
                pixels[offset + 1] = 178;
                pixels[offset + 2] = 255;
                pixels[offset + 3] = if in_upper { 255 } else { 215 };
            }
        }
    }
    ImageBitmap::from_rgba8(TRAY_ICON_SIZE, TRAY_ICON_SIZE, pixels).ok()
}

fn point_in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let d1 = edge_sign(p, a, b);
    let d2 = edge_sign(p, b, c);
    let d3 = edge_sign(p, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

fn edge_sign(p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) -> f32 {
    (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
}
