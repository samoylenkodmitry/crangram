// Root CranGram composable orchestrating client ticks, adaptive panes, sheets, and call overlay.

use std::{cell::RefCell, rc::Rc, time::Duration};

use crangram_client::{
    TelegramClient,
    model::{AppSnapshot, AuthStage, ClientCommand},
};
use cranpose::{
    DisposableEffect, LaunchedEffect, delay,
    modal::register_modal,
    prelude::{
        Box, BoxSpec, BoxWithConstraints, BoxWithConstraintsScope, Column, ColumnSpec,
        LinearArrangement, Modifier, Point, Row, RowSpec, Text, VerticalAlignment, composable,
        density, mutableStateOf, remember,
    },
    text::FontWeight,
};

use crate::{
    auth_view::AuthView,
    call_view::CallOverlay,
    dialog_list::{DialogListActions, DialogListPane, NewChatDialog},
    message_view::{MessagePane, MessagePaneConfig},
    secret_sheet::SecretChatSheet,
    settings_view::SettingsDialog,
    theme::{ApplySystemBars, CrangramPalette, palette, text_style},
    widgets::{Callback, Dispatch, FlagCallback},
};

const SPLIT_BREAKPOINT_DP: f32 = 720.0;
const SIDEBAR_WIDTH_DP: f32 = 320.0;
const CLIENT_TICK_INTERVAL: Duration = Duration::from_millis(33);

/// Root composable entry point for the CranGram messenger across all platforms.
#[composable]
pub fn CrangramApp() {
    let client = remember(|| Rc::new(RefCell::new(TelegramClient::new()))).with(Rc::clone);
    let snapshot_state = remember(|| {
        let initial = client.borrow().snapshot();
        mutableStateOf(initial)
    })
    .with(|s| *s);

    let show_settings = remember(|| mutableStateOf(false)).with(|s| *s);
    let show_new_chat = remember(|| mutableStateOf(None::<bool>)).with(|s| *s);
    let show_secret_sheet = remember(|| mutableStateOf(false)).with(|s| *s);
    let call_minimized = remember(|| mutableStateOf(false)).with(|s| *s);

    let client_tick = Rc::clone(&client);
    LaunchedEffect((), async move |_| {
        loop {
            let next = {
                let mut c = client_tick.borrow_mut();
                c.tick();
                if c.take_dirty() {
                    Some(c.snapshot())
                } else {
                    None
                }
            };
            if let Some(snap) = next {
                snapshot_state.set(snap);
            }
            delay(CLIENT_TICK_INTERVAL).await;
        }
    });

    let client_dispatch = Rc::clone(&client);
    let dispatch = Dispatch::new(move |cmd: ClientCommand| {
        let snap = {
            let mut c = client_dispatch.borrow_mut();
            c.dispatch(cmd);
            c.tick();
            let _ = c.take_dirty();
            c.snapshot()
        };
        snapshot_state.set(snap);
    });

    let snap = snapshot_state.get();
    let colors = palette(snap.dark_theme_override);
    ApplySystemBars(colors.is_dark);

    if !matches!(snap.auth, AuthStage::Authorized) {
        AuthView(
            snap.auth,
            snap.connection,
            snap.saved_api_id,
            snap.status_banner,
            colors,
            dispatch,
        );
        return;
    }

    let on_open_settings = Callback::new(move || show_settings.set(true));
    let on_open_new_chat = FlagCallback::new(move |secret| show_new_chat.set(Some(secret)));
    let on_open_secret_sheet = Callback::new(move || show_secret_sheet.set(true));
    let d_back = dispatch.clone();
    let on_back = Callback::new(move || d_back.send(ClientCommand::OpenChat(None)));
    let on_toggle_call = Callback::new(move || call_minimized.set(!call_minimized.get()));

    Box(
        Modifier::empty()
            .fill_max_size()
            .background(colors.window_bg),
        BoxSpec::new(),
        move || {
            let snap_main = snap.clone();
            let d_main = dispatch.clone();
            let open_settings = on_open_settings.clone();
            let open_new = on_open_new_chat.clone();
            let open_secret = on_open_secret_sheet.clone();
            let back_cb = on_back.clone();
            let call_cb = on_toggle_call.clone();

            Column(
                Modifier::empty().fill_max_size(),
                ColumnSpec::new(),
                move || {
                    if let Some(call) = snap_main.active_call.clone()
                        && call_minimized.get()
                    {
                        CallOverlay(call, true, colors, call_cb.clone(), d_main.clone());
                    }
                    if let Some(banner) = snap_main.status_banner.clone() {
                        StatusBannerBar(banner, colors, d_main.clone());
                    }
                    AdaptiveWorkspace(
                        snap_main.clone(),
                        colors,
                        open_settings.clone(),
                        open_new.clone(),
                        open_secret.clone(),
                        back_cb.clone(),
                        d_main.clone(),
                    );
                },
            );

            if let Some(call) = snap.active_call.clone()
                && !call_minimized.get()
            {
                CallOverlay(
                    call,
                    false,
                    colors,
                    on_toggle_call.clone(),
                    dispatch.clone(),
                );
            }
            if show_settings.get() {
                SettingsDialog(
                    snap.clone(),
                    colors,
                    Callback::new(move || show_settings.set(false)),
                    dispatch.clone(),
                );
            }
            if let Some(highlight_secret) = show_new_chat.get() {
                NewChatDialog(
                    snap.contacts.clone(),
                    highlight_secret,
                    colors,
                    Callback::new(move || show_new_chat.set(None)),
                    dispatch.clone(),
                );
            }
            if show_secret_sheet.get()
                && let Some(info) = snap.active_secret_info.clone()
            {
                SecretChatSheet(
                    info,
                    colors,
                    Callback::new(move || show_secret_sheet.set(false)),
                    dispatch.clone(),
                );
            }
        },
    );
}

#[composable]
fn AdaptiveWorkspace(
    snapshot: AppSnapshot,
    colors: CrangramPalette,
    on_open_settings: Callback,
    on_open_new_chat: FlagCallback,
    on_open_secret_sheet: Callback,
    on_back: Callback,
    dispatch: Dispatch,
) {
    BoxWithConstraints(
        Modifier::empty().fill_max_width().weight(1.0),
        move |scope| {
            let scale = density().density().max(0.01);
            let width_dp = scope.constraints().max_width / scale;
            let split_layout = width_dp >= SPLIT_BREAKPOINT_DP;
            let snap_pane = snapshot.clone();
            let settings_cb = on_open_settings.clone();
            let new_chat_cb = on_open_new_chat.clone();
            let secret_cb = on_open_secret_sheet.clone();
            let back_cb = on_back.clone();
            let d_pane = dispatch.clone();

            if split_layout {
                Row(
                    Modifier::empty().fill_max_size(),
                    RowSpec::new(),
                    move || {
                        DialogListPane(
                            snap_pane.clone(),
                            Modifier::empty().width(SIDEBAR_WIDTH_DP),
                            colors,
                            DialogListActions {
                                on_open_settings: settings_cb.clone(),
                                on_open_new_chat: new_chat_cb.clone(),
                                dispatch: d_pane.clone(),
                            },
                        );
                        Box(
                            Modifier::empty()
                                .width(1.0)
                                .fill_max_height()
                                .background(colors.divider),
                            BoxSpec::new(),
                            || {},
                        );
                        MessagePane(
                            snap_pane.clone(),
                            Modifier::empty().weight(1.0),
                            colors,
                            MessagePaneConfig {
                                show_back: false,
                                on_back: back_cb.clone(),
                                on_open_secret_sheet: secret_cb.clone(),
                                dispatch: d_pane.clone(),
                            },
                        );
                    },
                );
            } else {
                let active_chat = snap_pane.active_chat;
                let back_reg = back_cb.clone();
                DisposableEffect(active_chat.is_some(), move |disposable| {
                    let registration = active_chat
                        .is_some()
                        .then(|| register_modal(Rc::new(move || back_reg.call())));
                    disposable.on_dispose(move || drop(registration))
                });
                if active_chat.is_some() {
                    MessagePane(
                        snap_pane,
                        Modifier::empty().fill_max_size(),
                        colors,
                        MessagePaneConfig {
                            show_back: true,
                            on_back: back_cb,
                            on_open_secret_sheet: secret_cb,
                            dispatch: d_pane,
                        },
                    );
                } else {
                    DialogListPane(
                        snap_pane,
                        Modifier::empty().fill_max_size(),
                        colors,
                        DialogListActions {
                            on_open_settings: settings_cb,
                            on_open_new_chat: new_chat_cb,
                            dispatch: d_pane,
                        },
                    );
                }
            }
        },
    );
}

#[composable]
fn StatusBannerBar(message: String, colors: CrangramPalette, dispatch: Dispatch) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(colors.accent_soft)
            .padding_symmetric(14.0, 7.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                message.clone(),
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::MEDIUM, colors.text_primary),
            );
            let d = dispatch.clone();
            Text(
                "×",
                Modifier::empty()
                    .clickable(move |_: Point| d.send(ClientCommand::DismissBanner))
                    .padding_horizontal(4.0),
                text_style(16.0, FontWeight::BOLD, colors.text_secondary),
            );
        },
    );
}
