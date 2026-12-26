// Root CranGram composable orchestrating split reactive slices, exports, shortcuts, and adaptive panes.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crangram_client::{
    TelegramClient,
    model::{
        AccountProfile, AppSnapshot, AuthStage, ChatId, ChatMessage, ClientCommand,
        ConnectionStatus, VoipCallView,
    },
};
use cranpose::{
    DisposableEffect, LaunchedEffect, MutableState, delay,
    modal::register_modal,
    prelude::{
        Box, BoxSpec, BoxWithConstraints, BoxWithConstraintsScope, Color, Column, ColumnSpec, Key,
        KeyEvent, KeyEventType, LinearArrangement, Modifier, Row, RowSpec, SaveDocumentRequest,
        Text, TextFieldState, UnhandledKeyEvents, VerticalAlignment, composable, density,
        mutableStateOf, remember, rememberCoroutineScope, rememberSaveDocumentLauncher,
        window_insets, write_all,
    },
    text::FontWeight,
};

use crate::{
    auth_view::{AuthView, AuthViewState},
    call_view::{CallOverlaySlot, CallPresentation},
    dialog_list::{
        DialogListActions, DialogListPane, DialogsSlice, NewChatDialog, SidebarEdgeMode,
    },
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    message_content::LightboxPhoto,
    message_view::{ComposerMode, MessagePane, MessagePaneConfig, MessagesSlice, RecordingSlice},
    secret_sheet::SecretChatSheet,
    settings_view::{SettingsDialog, SettingsViewData},
    theme::{ApplySystemBars, CrangramPalette, palette, text_style},
    widgets::{Callback, Dispatch, FlagCallback, FocusRef, mime_from_file_name},
};

const SPLIT_BREAKPOINT_DP: f32 = 720.0;
const SIDEBAR_MIN_DP: f32 = 260.0;
const SIDEBAR_MAX_DP: f32 = 340.0;
const CLIENT_TICK_INTERVAL: Duration = Duration::from_millis(33);

#[derive(Clone, PartialEq)]
struct AuthSlice {
    auth: AuthStage,
    saved_api_id: Option<i32>,
    auth_busy: bool,
    auth_error: Option<String>,
    active_dc_id: i16,
    active_layer: i32,
    dark_theme_override: Option<bool>,
}

#[derive(Clone, PartialEq)]
struct UiSlices {
    auth: MutableState<AuthSlice>,
    connection: MutableState<ConnectionStatus>,
    profile: MutableState<Option<AccountProfile>>,
    dialogs: MutableState<DialogsSlice>,
    active_chat: MutableState<Option<ChatId>>,
    messages: MutableState<MessagesSlice>,
    call: MutableState<Option<VoipCallView>>,
    recording: MutableState<RecordingSlice>,
    banner: MutableState<Option<String>>,
    export: MutableState<Option<(String, Vec<u8>)>>,
}

struct SnapshotSlices {
    auth: AuthSlice,
    connection: ConnectionStatus,
    profile: Option<AccountProfile>,
    dialogs: DialogsSlice,
    active_chat: Option<ChatId>,
    messages: MessagesSlice,
    call: Option<VoipCallView>,
    recording: RecordingSlice,
    banner: Option<String>,
    export: Option<(String, Vec<u8>)>,
}

fn split_snapshot(snap: AppSnapshot) -> SnapshotSlices {
    SnapshotSlices {
        auth: AuthSlice {
            auth: snap.auth,
            saved_api_id: snap.saved_api_id,
            auth_busy: snap.auth_busy,
            auth_error: snap.auth_error,
            active_dc_id: snap.active_dc_id,
            active_layer: snap.active_layer,
            dark_theme_override: snap.dark_theme_override,
        },
        connection: snap.connection,
        profile: snap.profile,
        dialogs: DialogsSlice {
            folders: snap.folders,
            active_folder_id: snap.active_folder_id,
            dialogs: snap.dialogs,
            search_results: snap.search_results,
            contacts: snap.contacts,
            contact_search_results: snap.contact_search_results,
        },
        active_chat: snap.active_chat,
        messages: MessagesSlice {
            active_messages: snap.active_messages,
            active_secret_info: snap.active_secret_info,
            history_loading: snap.history_loading,
            first_unread_id: snap.first_unread_id,
        },
        call: snap.active_call,
        recording: RecordingSlice {
            recording_voice: snap.recording_voice,
            recording_secs: snap.recording_secs,
            recording_level: snap.recording_level,
        },
        banner: snap.status_banner,
        export: snap.pending_export,
    }
}

fn set_if_changed<T: Clone + PartialEq + 'static>(state: MutableState<T>, next: T) {
    if state.get_non_reactive() != next {
        state.set(next);
    }
}

fn apply_snapshot(snap: AppSnapshot, slices: &UiSlices) {
    let next = split_snapshot(snap);
    set_if_changed(slices.auth, next.auth);
    set_if_changed(slices.connection, next.connection);
    set_if_changed(slices.profile, next.profile);
    set_if_changed(slices.dialogs, next.dialogs);
    set_if_changed(slices.active_chat, next.active_chat);
    set_if_changed(slices.messages, next.messages);
    set_if_changed(slices.call, next.call);
    set_if_changed(slices.recording, next.recording);
    set_if_changed(slices.banner, next.banner);
    set_if_changed(slices.export, next.export);
}

fn is_cmd_or_ctrl_k(event: &KeyEvent) -> bool {
    event.type_() == KeyEventType::KeyDown
        && event.key() == Key::K
        && (event.is_meta_pressed() || event.is_ctrl_pressed())
        && !event.is_alt_pressed()
        && !event.is_shift_pressed()
}

/// Root composable entry point for the CranGram messenger across all platforms.
#[composable]
pub fn CrangramApp() {
    let client = remember(|| Rc::new(RefCell::new(TelegramClient::new()))).with(Rc::clone);
    let slices = remember(|| {
        let init = split_snapshot(client.borrow().snapshot());
        UiSlices {
            auth: mutableStateOf(init.auth),
            connection: mutableStateOf(init.connection),
            profile: mutableStateOf(init.profile),
            dialogs: mutableStateOf(init.dialogs),
            active_chat: mutableStateOf(init.active_chat),
            messages: mutableStateOf(init.messages),
            call: mutableStateOf(init.call),
            recording: mutableStateOf(init.recording),
            banner: mutableStateOf(init.banner),
            export: mutableStateOf(init.export),
        }
    })
    .with(Clone::clone);

    let show_settings = remember(|| mutableStateOf(false)).with(|s| *s);
    let show_new_chat = remember(|| mutableStateOf(None::<bool>)).with(|s| *s);
    let show_secret_sheet = remember(|| mutableStateOf(false)).with(|s| *s);
    let call_minimized = remember(|| mutableStateOf(false)).with(|s| *s);
    let selected_msg = remember(|| mutableStateOf(None::<ChatMessage>)).with(|s| *s);
    let lightbox_photo = remember(|| mutableStateOf(None::<LightboxPhoto>)).with(|s| *s);
    let search_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let search_focus = remember(FocusRef::new).with(Clone::clone);
    let composer_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let composer_mode = remember(|| mutableStateOf(ComposerMode::Normal)).with(|s| *s);
    let is_split_ref = remember(|| Rc::new(Cell::new(true))).with(Rc::clone);

    let client_tick = Rc::clone(&client);
    let slices_tick = slices.clone();
    LaunchedEffect((), async move |_| {
        loop {
            let next = {
                let mut c = client_tick.borrow_mut();
                c.tick();
                c.take_dirty().then(|| c.snapshot())
            };
            if let Some(snap) = next {
                apply_snapshot(snap, &slices_tick);
            }
            delay(CLIENT_TICK_INTERVAL).await;
        }
    });

    let client_dispatch = Rc::clone(&client);
    let slices_dispatch = slices.clone();
    let dispatch = Dispatch::new(move |cmd: ClientCommand| {
        let snap = {
            let mut c = client_dispatch.borrow_mut();
            c.dispatch(cmd);
            c.tick();
            let _ = c.take_dirty();
            c.snapshot()
        };
        apply_snapshot(snap, &slices_dispatch);
    });

    // Platform Save dialog bridge for `AppSnapshot::pending_export`.
    let pending_export_bytes = remember(|| Rc::new(RefCell::new(None::<Vec<u8>>))).with(Rc::clone);
    let export_scope = rememberCoroutineScope();
    let export_buf_cb = Rc::clone(&pending_export_bytes);
    let export_scope_cb = export_scope;
    let save_launcher = rememberSaveDocumentLauncher("crangram.export-media", move |result| {
        let bytes = export_buf_cb.borrow_mut().take();
        let (Ok(Some(sink)), Some(payload)) = (result, bytes) else {
            return;
        };
        export_scope_cb.launch(async move {
            if let Err(err) = write_all(&sink, payload).await {
                log::warn!("failed to write exported media: {err}");
            }
        });
    });

    let export_meta = slices.export.get();
    let d_export = dispatch.clone();
    let export_buf_launch = pending_export_bytes;
    LaunchedEffect(
        export_meta.as_ref().map(|(n, b)| (n.clone(), b.len())),
        async move |_| {
            if let Some((file_name, bytes)) = slices.export.get_non_reactive() {
                let mime = mime_from_file_name(&file_name);
                *export_buf_launch.borrow_mut() = Some(bytes);
                d_export.send(ClientCommand::ClearPendingExport);
                save_launcher
                    .launch(SaveDocumentRequest::new(file_name, mime).with_title("Save file"));
            }
        },
    );

    let auth_slice = slices.auth.get();
    let colors = palette(auth_slice.dark_theme_override);
    ApplySystemBars(colors.is_dark);

    if !matches!(auth_slice.auth, AuthStage::Authorized) {
        AuthView(
            AuthViewState {
                auth: auth_slice.auth,
                connection: slices.connection.get(),
                saved_api_id: auth_slice.saved_api_id,
                auth_busy: auth_slice.auth_busy,
                auth_error: auth_slice.auth_error,
                status_banner: slices.banner.get(),
            },
            colors,
            dispatch,
        );
        return;
    }

    let d_esc = dispatch.clone();
    let sf_esc = search_focus.clone();
    let slices_esc = slices.clone();
    let split_cmd_k = Rc::clone(&is_split_ref);
    let on_cmd_k = Callback::new(move || {
        if !split_cmd_k.get() && slices_esc.active_chat.get_non_reactive().is_some() {
            d_esc.send(ClientCommand::OpenChat(None));
        }
        sf_esc.request_focus();
    });

    let d_unhandled = dispatch.clone();
    let slices_unhandled = slices.clone();
    let on_cmd_k_unhandled = on_cmd_k.clone();
    let split_esc = Rc::clone(&is_split_ref);
    UnhandledKeyEvents(move |event| {
        if is_cmd_or_ctrl_k(event) {
            on_cmd_k_unhandled.call();
            return true;
        }
        if event.type_() != KeyEventType::KeyDown || event.key() != Key::Escape {
            return false;
        }
        if lightbox_photo.get_non_reactive().is_some() {
            lightbox_photo.set(None);
            return true;
        }
        if selected_msg.get_non_reactive().is_some() {
            selected_msg.set(None);
            return true;
        }
        if show_settings.get_non_reactive() {
            show_settings.set(false);
            return true;
        }
        if show_new_chat.get_non_reactive().is_some() {
            show_new_chat.set(None);
            return true;
        }
        if show_secret_sheet.get_non_reactive() {
            show_secret_sheet.set(false);
            return true;
        }
        if slices_unhandled.call.get_non_reactive().is_some() && !call_minimized.get_non_reactive()
        {
            call_minimized.set(true);
            return true;
        }
        if slices_unhandled
            .recording
            .get_non_reactive()
            .recording_voice
        {
            d_unhandled.send(ClientCommand::CancelVoiceRecording);
            return true;
        }
        if !matches!(composer_mode.get_non_reactive(), ComposerMode::Normal) {
            composer_mode.set(ComposerMode::Normal);
            composer_state.edit(|buf| buf.clear());
            return true;
        }
        if !search_state.with_text(str::is_empty) {
            search_state.edit(|buf| buf.clear());
            d_unhandled.send(ClientCommand::Search(String::new()));
            return true;
        }
        if !split_esc.get() && slices_unhandled.active_chat.get_non_reactive().is_some() {
            d_unhandled.send(ClientCommand::OpenChat(None));
            return true;
        }
        false
    });

    let on_open_settings = Callback::new(move || show_settings.set(true));
    let on_open_new_chat = FlagCallback::new(move |secret| show_new_chat.set(Some(secret)));
    let on_open_secret_sheet = Callback::new(move || show_secret_sheet.set(true));
    let d_back = dispatch.clone();
    let on_back = Callback::new(move || d_back.send(ClientCommand::OpenChat(None)));
    let on_toggle_call = Callback::new(move || call_minimized.set(!call_minimized.get()));
    let insets = window_insets();
    let cmd_k_preview = on_cmd_k;

    Box(
        Modifier::empty()
            .fill_max_size()
            .background(colors.sidebar_bg)
            .on_preview_key_event(move |event| {
                if is_cmd_or_ctrl_k(event) {
                    cmd_k_preview.call();
                    return true;
                }
                false
            })
            .padding_each(
                insets.safe_area.left,
                insets.safe_area.top,
                insets.safe_area.right,
                0.0,
            ),
        BoxSpec::new(),
        move || {
            let sl_main = slices.clone();
            let d_main = dispatch.clone();
            let open_settings = on_open_settings.clone();
            let open_new = on_open_new_chat.clone();
            let open_secret = on_open_secret_sheet.clone();
            let back_cb = on_back.clone();
            let call_cb = on_toggle_call.clone();
            let sf_main = search_focus.clone();
            let split_main = Rc::clone(&is_split_ref);

            Column(
                Modifier::empty()
                    .fill_max_size()
                    .background(colors.window_bg),
                ColumnSpec::new(),
                move || {
                    if call_minimized.get() {
                        CallOverlaySlot(
                            sl_main.call,
                            CallPresentation::Minimized,
                            colors,
                            call_cb.clone(),
                            d_main.clone(),
                        );
                    }
                    StatusBannerSlot(sl_main.banner, colors, d_main.clone());
                    AdaptiveWorkspace(WorkspaceContext {
                        slices: sl_main.clone(),
                        search_state,
                        search_focus: sf_main.clone(),
                        composer_state,
                        composer_mode,
                        selected_msg,
                        lightbox_photo,
                        is_split_ref: Rc::clone(&split_main),
                        colors,
                        on_open_settings: open_settings.clone(),
                        on_open_new_chat: open_new.clone(),
                        on_open_secret_sheet: open_secret.clone(),
                        on_back: back_cb.clone(),
                        dispatch: d_main.clone(),
                    });
                },
            );

            if !call_minimized.get() {
                CallOverlaySlot(
                    slices.call,
                    CallPresentation::FullScreen,
                    colors,
                    on_toggle_call.clone(),
                    dispatch.clone(),
                );
            }
            if show_settings.get() {
                let auth_cur = slices.auth.get();
                SettingsDialog(
                    SettingsViewData {
                        profile: slices.profile.get(),
                        connection: slices.connection.get(),
                        active_dc_id: auth_cur.active_dc_id,
                        active_layer: auth_cur.active_layer,
                        saved_api_id: auth_cur.saved_api_id,
                        dark_theme_override: auth_cur.dark_theme_override,
                    },
                    colors,
                    Callback::new(move || show_settings.set(false)),
                    dispatch.clone(),
                );
            }
            if let Some(highlight_secret) = show_new_chat.get() {
                NewChatDialog(
                    slices.dialogs,
                    highlight_secret,
                    colors,
                    Callback::new(move || show_new_chat.set(None)),
                    dispatch.clone(),
                );
            }
            if show_secret_sheet.get()
                && let Some(info) = slices.messages.get().active_secret_info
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

#[derive(Clone)]
struct WorkspaceContext {
    slices: UiSlices,
    search_state: TextFieldState,
    search_focus: FocusRef,
    composer_state: TextFieldState,
    composer_mode: MutableState<ComposerMode>,
    selected_msg: MutableState<Option<ChatMessage>>,
    lightbox_photo: MutableState<Option<LightboxPhoto>>,
    is_split_ref: Rc<Cell<bool>>,
    colors: CrangramPalette,
    on_open_settings: Callback,
    on_open_new_chat: FlagCallback,
    on_open_secret_sheet: Callback,
    on_back: Callback,
    dispatch: Dispatch,
}

impl PartialEq for WorkspaceContext {
    fn eq(&self, other: &Self) -> bool {
        self.slices == other.slices
            && self.search_state == other.search_state
            && self.search_focus == other.search_focus
            && self.composer_state == other.composer_state
            && self.composer_mode == other.composer_mode
            && self.selected_msg == other.selected_msg
            && self.lightbox_photo == other.lightbox_photo
            && Rc::ptr_eq(&self.is_split_ref, &other.is_split_ref)
            && self.colors == other.colors
            && self.on_open_settings == other.on_open_settings
            && self.on_open_new_chat == other.on_open_new_chat
            && self.on_open_secret_sheet == other.on_open_secret_sheet
            && self.on_back == other.on_back
            && self.dispatch == other.dispatch
    }
}

#[composable]
fn AdaptiveWorkspace(ctx: WorkspaceContext) {
    BoxWithConstraints(
        Modifier::empty().fill_max_width().weight(1.0),
        move |scope| {
            let scale = density().density().max(0.01);
            let width_dp = scope.constraints().max_width / scale;
            let split_layout = width_dp >= SPLIT_BREAKPOINT_DP;
            ctx.is_split_ref.set(split_layout);
            let sidebar_width = (width_dp * 0.34).clamp(SIDEBAR_MIN_DP, SIDEBAR_MAX_DP);
            let msg_width = if split_layout {
                (width_dp - sidebar_width - 1.0).max(260.0)
            } else {
                width_dp.max(260.0)
            };

            let c = ctx.clone();
            if split_layout {
                Row(
                    Modifier::empty().fill_max_size(),
                    RowSpec::new(),
                    move || {
                        DialogListPane(
                            c.slices.dialogs,
                            c.slices.active_chat,
                            c.slices.connection,
                            c.search_state,
                            c.search_focus.clone(),
                            SidebarEdgeMode::Split,
                            Modifier::empty().width(sidebar_width),
                            c.colors,
                            DialogListActions {
                                on_open_settings: c.on_open_settings.clone(),
                                on_open_new_chat: c.on_open_new_chat.clone(),
                                dispatch: c.dispatch.clone(),
                            },
                        );
                        Box(
                            Modifier::empty()
                                .width(1.0)
                                .fill_max_height()
                                .background(c.colors.divider),
                            BoxSpec::new(),
                            || {},
                        );
                        MessagePane(
                            c.slices.active_chat,
                            c.slices.messages,
                            c.slices.dialogs,
                            c.slices.recording,
                            c.composer_state,
                            c.composer_mode,
                            c.selected_msg,
                            c.lightbox_photo,
                            Modifier::empty().weight(1.0),
                            c.colors,
                            MessagePaneConfig {
                                show_back: false,
                                auto_focus_composer: true,
                                max_width_dp: msg_width,
                                on_back: c.on_back.clone(),
                                on_open_secret_sheet: c.on_open_secret_sheet.clone(),
                                dispatch: c.dispatch.clone(),
                            },
                        );
                    },
                );
            } else {
                let active_chat = c.slices.active_chat.get();
                let back_reg = c.on_back.clone();
                DisposableEffect(active_chat.is_some(), move |disposable| {
                    let registration = active_chat
                        .is_some()
                        .then(|| register_modal(Rc::new(move || back_reg.call())));
                    disposable.on_dispose(move || drop(registration))
                });
                if active_chat.is_some() {
                    MessagePane(
                        c.slices.active_chat,
                        c.slices.messages,
                        c.slices.dialogs,
                        c.slices.recording,
                        c.composer_state,
                        c.composer_mode,
                        c.selected_msg,
                        c.lightbox_photo,
                        Modifier::empty().fill_max_size(),
                        c.colors,
                        MessagePaneConfig {
                            show_back: true,
                            auto_focus_composer: false,
                            max_width_dp: msg_width,
                            on_back: c.on_back,
                            on_open_secret_sheet: c.on_open_secret_sheet,
                            dispatch: c.dispatch,
                        },
                    );
                } else {
                    DialogListPane(
                        c.slices.dialogs,
                        c.slices.active_chat,
                        c.slices.connection,
                        c.search_state,
                        c.search_focus,
                        SidebarEdgeMode::FullScreen,
                        Modifier::empty().fill_max_size(),
                        c.colors,
                        DialogListActions {
                            on_open_settings: c.on_open_settings,
                            on_open_new_chat: c.on_open_new_chat,
                            dispatch: c.dispatch,
                        },
                    );
                }
            }
        },
    );
}

#[composable]
fn StatusBannerSlot(
    banner_state: MutableState<Option<String>>,
    colors: CrangramPalette,
    dispatch: Dispatch,
) {
    let Some(message) = banner_state.get() else {
        return;
    };
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(colors.accent_soft)
            .padding_symmetric(12.0, 5.0),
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
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::compact(
                    Color::from_rgba_u8(0, 0, 0, 0),
                    colors.text_secondary,
                    30.0,
                ),
                move || d.send(ClientCommand::DismissBanner),
            );
        },
    );
}

#[cfg(feature = "preview")]
#[composable]
pub(crate) fn render_snapshot_preview(
    snapshot: AppSnapshot,
    overlays: crate::preview::PreviewOverlays,
) {
    let slices = remember(|| {
        let init = split_snapshot(snapshot);
        UiSlices {
            auth: mutableStateOf(init.auth),
            connection: mutableStateOf(init.connection),
            profile: mutableStateOf(init.profile),
            dialogs: mutableStateOf(init.dialogs),
            active_chat: mutableStateOf(init.active_chat),
            messages: mutableStateOf(init.messages),
            call: mutableStateOf(init.call),
            recording: mutableStateOf(init.recording),
            banner: mutableStateOf(init.banner),
            export: mutableStateOf(init.export),
        }
    })
    .with(Clone::clone);

    let show_settings = remember(|| mutableStateOf(overlays.show_settings)).with(|s| *s);
    let show_secret_sheet = remember(|| mutableStateOf(overlays.show_secret_sheet)).with(|s| *s);
    let call_minimized = remember(|| mutableStateOf(overlays.call_minimized)).with(|s| *s);
    let selected_msg = remember(|| mutableStateOf(None::<ChatMessage>)).with(|s| *s);
    let lightbox_photo = remember(|| mutableStateOf(None::<LightboxPhoto>)).with(|s| *s);
    let search_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let search_focus = remember(FocusRef::new).with(Clone::clone);
    let composer_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let composer_mode = remember(|| mutableStateOf(ComposerMode::Normal)).with(|s| *s);
    let is_split_ref = remember(|| Rc::new(Cell::new(true))).with(Rc::clone);
    let dispatch = remember(|| Dispatch::new(|_| {})).with(Clone::clone);

    let auth_slice = slices.auth.get();
    let colors = palette(auth_slice.dark_theme_override);
    ApplySystemBars(colors.is_dark);

    if !matches!(auth_slice.auth, AuthStage::Authorized) {
        AuthView(
            AuthViewState {
                auth: auth_slice.auth,
                connection: slices.connection.get(),
                saved_api_id: auth_slice.saved_api_id,
                auth_busy: auth_slice.auth_busy,
                auth_error: auth_slice.auth_error,
                status_banner: slices.banner.get(),
            },
            colors,
            dispatch,
        );
        return;
    }

    let on_open_settings = Callback::new(move || show_settings.set(true));
    let on_open_new_chat = FlagCallback::new(|_| {});
    let on_open_secret_sheet = Callback::new(move || show_secret_sheet.set(true));
    let on_back = Callback::new(|| {});
    let on_toggle_call = Callback::new(move || call_minimized.set(!call_minimized.get()));

    Box(
        Modifier::empty()
            .fill_max_size()
            .background(colors.sidebar_bg),
        BoxSpec::new(),
        move || {
            let sl_main = slices.clone();
            let d_main = dispatch.clone();
            let open_settings = on_open_settings.clone();
            let open_new = on_open_new_chat.clone();
            let open_secret = on_open_secret_sheet.clone();
            let back_cb = on_back.clone();
            let call_cb = on_toggle_call.clone();
            let sf_main = search_focus.clone();
            let split_main = Rc::clone(&is_split_ref);

            Column(
                Modifier::empty()
                    .fill_max_size()
                    .background(colors.window_bg),
                ColumnSpec::new(),
                move || {
                    if call_minimized.get() {
                        CallOverlaySlot(
                            sl_main.call,
                            CallPresentation::Minimized,
                            colors,
                            call_cb.clone(),
                            d_main.clone(),
                        );
                    }
                    StatusBannerSlot(sl_main.banner, colors, d_main.clone());
                    AdaptiveWorkspace(WorkspaceContext {
                        slices: sl_main.clone(),
                        search_state,
                        search_focus: sf_main.clone(),
                        composer_state,
                        composer_mode,
                        selected_msg,
                        lightbox_photo,
                        is_split_ref: Rc::clone(&split_main),
                        colors,
                        on_open_settings: open_settings.clone(),
                        on_open_new_chat: open_new.clone(),
                        on_open_secret_sheet: open_secret.clone(),
                        on_back: back_cb.clone(),
                        dispatch: d_main.clone(),
                    });
                },
            );

            if !call_minimized.get() {
                CallOverlaySlot(
                    slices.call,
                    CallPresentation::FullScreen,
                    colors,
                    on_toggle_call.clone(),
                    dispatch.clone(),
                );
            }
            if show_settings.get() {
                let auth_cur = slices.auth.get();
                SettingsDialog(
                    SettingsViewData {
                        profile: slices.profile.get(),
                        connection: slices.connection.get(),
                        active_dc_id: auth_cur.active_dc_id,
                        active_layer: auth_cur.active_layer,
                        saved_api_id: auth_cur.saved_api_id,
                        dark_theme_override: auth_cur.dark_theme_override,
                    },
                    colors,
                    Callback::new(move || show_settings.set(false)),
                    dispatch.clone(),
                );
            }
            if show_secret_sheet.get()
                && let Some(info) = slices.messages.get().active_secret_info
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
