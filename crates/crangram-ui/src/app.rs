// Root CranGram composable shell on coroflow ViewModels, Flows, and cranpose-navigation.

use coroflow::MainScope;
#[cfg(feature = "preview")]
use crangram_client::model::AppSnapshot;
use crangram_client::{
    AttachmentOptions, DiscussionAction, Posting,
    client::DraftTarget,
    model::{AuthStage, ChatId, ClientCommand},
};
use cranpose::{
    MutableState,
    liquid::LiquidTheme,
    prelude::{
        Alignment, AppBadgeCount, BackGesture, BackHandler, Box, BoxSpec, CollectEvents, Column,
        ColumnSpec, CompositionLocalProvider, EdgeInsets, FileFilter, FilePickerOptions, Key,
        KeyEvent, KeyEventType, Modifier, PredictiveBackHandler, ProtectScreenCapture, Row,
        RowSpec, Size, UnhandledKeyEvents, composable, derivedStateOf, key, local_indication,
        local_safe_area_insets, rememberDragAndDropDrops, rememberMutableStateOf,
        rememberOpenFileLauncher, window_insets,
    },
    widgets::DialogSpec,
};
use cranpose_coroflow::{
    CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, rememberCoroutineScope,
    rememberHandle, snapshotFlow, viewModel,
};
use cranpose_navigation::{
    NavController, NavHostWithTransitions, NavOptions, NavTransitions, SwipeBackArea,
    rememberNavController,
};

use crate::{
    auth_view::AuthView,
    call_view::CallOverlaySlot,
    chat_info_view::ChatInfoSlot,
    comment_thread_view::DiscussionSlot,
    cover::{local_cover, rememberCover},
    data::{AppServices, GlassStyle, TelegramRepository},
    deep_link_sheet::DeepLinkSlot,
    dialog_list::{DialogListPane, NewChatDialog, SidebarEdgeMode},
    drop_handler::{DropDispatchGate, dropped_text_payload, send_dropped_items},
    glass::soft_indication,
    glass_panel::GlassPanelSlot,
    instant_view_sheet::InstantViewSlot,
    live_glass::{LiveGlass, provide_live_glass},
    media_player::{GlobalAudioBar, VideoPlayerSlot},
    message_view::{
        EmptyChatPlaceholder, MessagePane, MessagePaneDeps, MessagePaneDrop, MessagePaneLayout,
    },
    motion::{screen_fade, screen_push},
    poll_dialogs::PollVotersSlot,
    presentation::{
        AppEvent, AppMessages, AttachmentKind, AttachmentTarget, CallPresentation, CallViewModel,
        GlassPanel, GlassViewModel, MediaPlayerViewModel,
    },
    report_dialog::ReportSlot,
    save_files::SaveExportedFiles,
    scheduled_view::ScheduledSlot,
    search_header::HEADER_HEIGHT,
    secret_sheet::SecretChatSheet,
    settings_view::SettingsDialog,
    swipe_out::rememberSwipeOut,
    theme::{ApplySystemBars, CrangramPalette, palette},
    tide::TideSurface,
    wallpaper::{Wallpaper, local_appearance},
    widgets::Callback,
};

const SPLIT_BREAKPOINT_DP: f32 = 720.0;
const SIDEBAR_MIN_DP: f32 = 260.0;
const SIDEBAR_MAX_DP: f32 = 340.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    List,
    Chat(ChatId),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InitialOverlays {
    show_settings: bool,
    show_secret_sheet: bool,
    call_minimized: bool,
}

struct AppDriver {
    _scope: MainScope,
}

impl AppDriver {
    fn start(scope: MainScope, telegram: &TelegramRepository) -> Self {
        telegram.start(&scope);
        Self { _scope: scope }
    }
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
    ViewModelStoreOwner(|| {
        let services = rememberHandle(AppServices::live);
        CrangramRoot(services, InitialOverlays::default());
    });
}

#[cfg(feature = "preview")]
#[composable]
pub(crate) fn render_snapshot_preview(
    snapshot: AppSnapshot,
    overlays: crate::preview::PreviewOverlays,
) {
    let observer = viewModel((), |_| crate::preview::PreviewCommands::default());
    ViewModelStoreOwner(move || {
        let services = rememberHandle(move || {
            AppServices::from_snapshot(snapshot, observer.get().as_ref().clone())
        });
        if let Some(locations) = &observer.get().locations
            && let Some(owner) = services
                .get()
                .telegram
                .accounts()
                .collectAsState()
                .read(|accounts| accounts.active_account)
        {
            let shares = locations.collectAsState().get();
            cranpose::prelude::key(owner, move || {
                crate::live_location_effects::AccountShares(
                    services,
                    owner,
                    shares
                        .iter()
                        .map(|row| (row.chat, row.message_id, row.sent, row.expires)),
                );
            });
        }
        CrangramRoot(
            services,
            InitialOverlays {
                show_settings: overlays.show_settings,
                show_secret_sheet: overlays.show_secret_sheet,
                call_minimized: overlays.call_minimized,
            },
        );
    });
}

#[composable]
fn CrangramRoot(services: Handle<AppServices>, initial_overlays: InitialOverlays) {
    CollectEvents(
        cranpose_services::rememberMemoryPressure(),
        (),
        move |level| {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::TrimMemory(level));
        },
    );
    // A loss followed by a gain can happen before the next frame. Keep both events.
    let voice_focus = cranpose::prelude::rememberEventStream((), |sender| {
        cranpose_services::observe_audio_focus(move |focus| sender.send(focus))
    });
    CollectEvents(voice_focus, (), move |focus| {
        services
            .get()
            .telegram
            .dispatch(ClientCommand::VoiceAudioFocus(focus));
    });
    let _driver = viewModel((), move |scope| {
        AppDriver::start(scope, &services.get().telegram)
    });

    let glass_vm = viewModel((), move |scope| {
        GlassViewModel::new(scope, services.get().as_ref())
    });

    let gate = services.get().telegram.app_lock().map(|gate| {
        viewModel((), move |scope| {
            crate::presentation::LockViewModel::new(scope, gate)
        })
    });
    let lock_state = gate.map(|vm| vm.get().state().collectAsState().get());
    if let (Some(vm), Some(crangram_client::LockState::Open)) = (gate, lock_state) {
        cranpose::DisposableEffect((), move |scope| {
            let owner = vm.get();
            let activity = cranpose::observe_input_activity(move || owner.on_input_activity());
            scope.on_dispose(move || drop(activity))
        });
    }

    let auth_slice = services
        .get()
        .telegram
        .auth()
        .collectAsStateWithLifecycle()
        .get();
    let look = services
        .get()
        .appearance
        .look()
        .collectAsStateWithLifecycle()
        .get();
    let appearance_prefs = services
        .get()
        .telegram
        .appearance_prefs()
        .collectAsStateWithLifecycle()
        .get();
    let localization = services
        .get()
        .telegram
        .localization()
        .collectAsStateWithLifecycle()
        .get();
    let text_scale = appearance_prefs.text_scale_factor();
    crate::theme::set_active_text_scale(text_scale);
    let power_state = cranpose_services::rememberPowerState().value();
    let power_active = look.power_saving.is_active(power_state);
    crate::motion::set_power_saving_effect(if power_active {
        crate::motion::PowerSavingEffect::Active(look.power_saving)
    } else {
        crate::motion::PowerSavingEffect::Inactive
    });
    crate::motion::set_user_reduce_motion(appearance_prefs.reduce_motion);
    let layout_direction = if localization.rtl {
        cranpose::LayoutDirection::Rtl
    } else {
        cranpose::LayoutDirection::Ltr
    };
    crate::widgets::set_active_localization(localization);
    let effective_dark = auth_slice.dark_theme_override.or_else(|| {
        look.night_mode.resolve_dark(
            cranpose_services::unix_time_secs() as i64,
            look.night_start_hour,
            look.night_end_hour,
        )
    });
    let colors = palette(effective_dark, look)
        .with_accent_and_scale(appearance_prefs.accent_theme, text_scale);
    let glass = glass_vm.get().glass().collectAsState();
    let has_clear_glass =
        derivedStateOf(move || glass.with(|tuning| tuning.style() == GlassStyle::Clear)).get();
    let is_clear = has_clear_glass && !appearance_prefs.reduce_transparency;
    let colors = if is_clear {
        colors.on_clear_glass()
    } else {
        colors
    };
    crate::theme::set_type_on_clear_glass(is_clear.then_some(colors.window_bg));
    ApplySystemBars(colors.is_dark);
    let locked = lock_state.is_some_and(|state| !state.admits_content());
    ProtectScreenCapture(locked);
    if !matches!(auth_slice.auth, AuthStage::Authorized) {
        AppBadgeCount(0);
    }

    let safe_area = crate::lifted_insets::lifted_safe_area();
    let cover = rememberCover();
    cranpose::ProvideLayoutDirection(layout_direction, move || {
        LiquidTheme(colors.liquid_theme(), move || {
            let signed_in = matches!(auth_slice.auth, AuthStage::Authorized);
            let live = LiveGlass {
                tuning: glass,
                is_dark: colors.is_dark,
                reduce_transparency: appearance_prefs.reduce_transparency,
            };
            TideSurface(move || {
                provide_live_glass(live, || {
                    CompositionLocalProvider(
                        [
                            local_indication().provides(soft_indication(colors)),
                            local_appearance().provides(look),
                            crate::device_lock::local_lock().provides(gate),
                            local_safe_area_insets().provides(safe_area),
                            local_cover().provides(Some(cover)),
                        ],
                        move || {
                            Box(
                                cover.hides(Modifier::empty().fill_max_size()),
                                BoxSpec::new(),
                                move || Wallpaper(colors),
                            );
                            if let (Some(vm), Some(state)) = (gate, lock_state)
                                && !state.admits_content()
                            {
                                crate::device_lock::LockScreen(vm, state, colors);
                            } else if signed_in {
                                AuthorizedShell(services, glass_vm, initial_overlays, colors);
                            } else {
                                ViewModelStoreOwner(move || {
                                    SwipeBackArea(Modifier::empty().fill_max_size(), move || {
                                        AuthView(services, colors);
                                    });
                                });
                            }
                        },
                    );
                });
            });
        });
    });
}

#[derive(Clone, Copy, PartialEq)]
struct ShellContext {
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    media_vm: Handle<MediaPlayerViewModel>,
    drop_gate: Handle<DropDispatchGate>,
    nav: NavController<Route>,
    pending_search: MutableState<Option<String>>,
    pending_dropped_text: MutableState<Option<(ChatId, String)>>,
    width_dp: f32,
    colors: CrangramPalette,
}

#[composable]
fn AuthorizedShell(
    services: Handle<AppServices>,
    glass_vm: Handle<GlassViewModel>,
    initial_overlays: InitialOverlays,
    colors: CrangramPalette,
) {
    let messages = viewModel((), |_| AppMessages::default());
    let media_editor_vm = viewModel((), move |_| {
        crate::presentation::MediaEditorViewModel::new(services.get().telegram.clone())
    });
    let media_vm = viewModel((), move |scope| {
        MediaPlayerViewModel::new(scope, services.get().telegram.clone(), messages.get())
    });
    cranpose::DisposableEffect((), move |scope| {
        scope.on_dispose(move || media_vm.get().on_leave_session())
    });
    let initial_call = if initial_overlays.call_minimized {
        CallPresentation::Minimized
    } else {
        CallPresentation::FullScreen
    };
    let call_vm = viewModel((), move |scope| {
        CallViewModel::new(scope, services.get().telegram.clone(), initial_call)
    });

    let show_settings = rememberMutableStateOf(|| {
        initial_overlays
            .show_settings
            .then_some(crangram_client::SettingsLink::Overview)
    });
    let keyboard_nav = rememberMutableStateOf(crate::keyboard_nav::KeyboardNavState::default);
    crate::watch_companion_effects::WatchCompanionEffects(services);
    let show_new_chat = rememberMutableStateOf(|| None::<crate::presentation::NewChatStart>);
    let show_secret_sheet = rememberMutableStateOf(|| initial_overlays.show_secret_sheet);
    let pending_search = rememberMutableStateOf(|| None::<String>);
    let pending_dropped_text = rememberMutableStateOf(|| None::<(ChatId, String)>);
    let drop_gate = rememberHandle(DropDispatchGate::default);
    let shell_size = rememberMutableStateOf(|| Size {
        width: 0.0,
        height: 0.0,
    });
    let nav = rememberNavController(Route::List);

    let synced_initial = rememberMutableStateOf(|| false);
    if !synced_initial.get_non_reactive() {
        synced_initial.set(true);
        if let Some(chat_id) = services.get().telegram.active_chat().value() {
            nav.navigate_with(
                Route::Chat(chat_id),
                NavOptions::new()
                    .pop_up_to(Route::List, false)
                    .launch_single_top(),
            );
        }
    }

    CollectFlow(
        (),
        services.get().telegram.active_chat(),
        move |active_chat| match active_chat {
            Some(chat_id) => {
                if nav.current_route() != Some(Route::Chat(chat_id)) {
                    nav.navigate_with(
                        Route::Chat(chat_id),
                        NavOptions::new()
                            .pop_up_to(Route::List, false)
                            .launch_single_top(),
                    );
                }
            }
            None => {
                if nav.current_route() != Some(Route::List) {
                    nav.pop_back_stack_to(&Route::List, false);
                }
            }
        },
    );

    let mut prev_was_chat = false;
    CollectFlow(
        (),
        snapshotFlow(move || nav.current_route()),
        move |route| {
            let is_chat = matches!(route, Some(Route::Chat(_)));
            if prev_was_chat && !is_chat && services.get().telegram.active_chat().value().is_some()
            {
                services
                    .get()
                    .telegram
                    .dispatch(ClientCommand::OpenChat(None));
            }
            prev_was_chat = is_chat;
        },
    );

    SaveExportedFiles(services);
    crate::platform_effects::AppPrivacyAndBadgeEffects(services);
    crate::live_location_effects::LiveLocationEffects(services);
    crate::contacts_sync_effects::ContactsSyncEffects(services);
    let notifications_allowed = cranpose_services::rememberNotificationsAllowed().get();
    cranpose::LaunchedEffect(notifications_allowed, async move |_| {
        let permission = if notifications_allowed {
            ClientCommand::NotificationPermissionGranted
        } else {
            ClientCommand::NotificationPermissionRevoked
        };
        services.get().telegram.dispatch(permission);
    });
    CollectEvents(
        cranpose_services::rememberCallUiEvents(),
        (),
        move |event| {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::HandleCallUiEvent(event));
        },
    );
    let file_scope = rememberCoroutineScope();
    CollectEvents(rememberDragAndDropDrops(), (), move |dropped| {
        if drop_gate.get().take_handled() {
            return;
        }
        if let Some(disc) = services.get().telegram.discussion().value() {
            if disc.posting != Posting::Allowed {
                return;
            }
            let target = disc.target;
            let group_chat = disc
                .group_chat
                .unwrap_or(ChatId::Channel(target.channel_id));
            if !dropped.items.is_empty() {
                drop_gate.get().suppress_incoming(dropped.items.len());
                let repo = services.get().telegram.clone();
                send_dropped_items(
                    file_scope,
                    group_chat,
                    dropped.items,
                    move |_, file_name, mime_type, bytes| {
                        repo.dispatch(AttachmentTarget::Discussion(target).send(
                            AttachmentOptions::default(),
                            file_name,
                            mime_type,
                            bytes,
                        ));
                    },
                );
            } else if let Some(text) = dropped_text_payload(&dropped) {
                pending_dropped_text.set(Some((group_chat, text)));
            }
            return;
        }
        if services.get().telegram.chat_dialog_open() {
            return;
        }
        let Some(chat_id) = services.get().telegram.active_chat().value() else {
            return;
        };
        let dialogs_slice = services.get().telegram.dialogs().value();
        let can_post = dialogs_slice
            .find_dialog(chat_id)
            .is_none_or(|d| d.can_post);
        if !can_post {
            return;
        }
        if !dropped.items.is_empty() {
            drop_gate.get().suppress_incoming(dropped.items.len());
            let repo = services.get().telegram.clone();
            let topic_id = repo.messages().value().active_forum_topic_id;
            send_dropped_items(
                file_scope,
                chat_id,
                dropped.items,
                move |chat, file_name, mime_type, bytes| {
                    repo.dispatch(AttachmentTarget::Chat(DraftTarget { chat, topic_id }).send(
                        AttachmentOptions::default(),
                        file_name,
                        mime_type,
                        bytes,
                    ));
                },
            );
        } else if let Some(text) = dropped_text_payload(&dropped) {
            pending_dropped_text.set(Some((chat_id, text)));
        }
    });
    // A layout change can briefly mount two chat panes. Keep the picker and its
    // original destination alive across the transition.
    let pick_target = rememberMutableStateOf(|| None::<(AttachmentTarget, AttachmentOptions)>);
    let attachment = rememberOpenFileLauncher("crangram.attach-file", move |picked| {
        let target = pick_target.get_non_reactive();
        pick_target.set(None);
        let (Some((dest, options)), Ok(Some(handle))) = (target, picked) else {
            return;
        };
        let repo = services.get().telegram.clone();
        file_scope.get().launch(async move {
            let meta = handle.metadata();
            let (name, mime) = match options.kind {
                _ if matches!(
                    &dest,
                    AttachmentTarget::ProfileVideo(_) | AttachmentTarget::RoundVideo(_)
                ) =>
                {
                    ("video_note.mp4", "video/mp4")
                }
                AttachmentKind::Media => ("photo.jpg", "image/jpeg"),
                AttachmentKind::File => ("attachment", "application/octet-stream"),
            };
            let file_name = if meta.name.is_empty() {
                name.into()
            } else {
                meta.name
            };
            let mime_type = meta.mime_type.unwrap_or_else(|| mime.into());
            match handle.read_all().await {
                Ok(bytes) => {
                    if let AttachmentTarget::MediaEditor(target) = dest {
                        media_editor_vm
                            .get()
                            .on_open(target, file_name, mime_type, bytes);
                    } else {
                        let valid_target = !matches!(
                            &dest,
                            AttachmentTarget::ReplaceMessageMedia {
                                chat, message_id, ..
                            } if !can_replace_media_target(&repo, *chat, *message_id)
                        );
                        if valid_target {
                            repo.dispatch(dest.send(options, file_name, mime_type, bytes));
                        }
                    }
                }
                Err(err) => log::warn!("failed to read picked attachment: {err}"),
            }
        });
    });
    CollectFlow((), messages.get().events(), move |event| match event {
        AppEvent::PickAttachment(destination, options) => {
            if attachment.is_in_flight() {
                return;
            }
            let kind = options.kind;
            let editing = matches!(destination, AttachmentTarget::MediaEditor(_));
            let private_photo = matches!(destination, AttachmentTarget::Disappearing(..));
            let replacing = matches!(destination, AttachmentTarget::ReplaceMessageMedia { .. });
            pick_target.set(Some((destination, options)));
            let picker = FilePickerOptions::default();
            attachment.launch(match kind {
                AttachmentKind::Media if editing => picker
                    .with_title("Edit photo before sending")
                    .with_filter(FileFilter::new(
                        "Images",
                        &["jpg", "jpeg", "png", "webp", "bmp"],
                    )),
                AttachmentKind::Media if private_photo => picker
                    .with_title("Choose disappearing photo")
                    .with_filter(FileFilter::new("Photos", &["jpg", "jpeg", "png", "webp"])),
                AttachmentKind::Media if replacing => picker
                    .with_title("Choose replacement photo or video")
                    .with_filter(FileFilter::new(
                        "Photos & Videos",
                        &[
                            "jpg", "jpeg", "png", "webp", "gif", "bmp", "mp4", "mov", "webm",
                        ],
                    )),
                AttachmentKind::Media => {
                    picker
                        .with_title("Choose photo")
                        .with_filter(FileFilter::new(
                            "Images",
                            &["jpg", "jpeg", "png", "webp", "gif", "bmp"],
                        ))
                }
                AttachmentKind::File => picker.with_title(if replacing {
                    "Choose replacement media"
                } else {
                    "Choose file"
                }),
            });
        }
        AppEvent::EditGif { target, gif } => {
            media_editor_vm.get().on_open_gif_editor(target, gif);
        }
        AppEvent::PickRoundVideo(draft_target, options) => {
            if attachment.is_in_flight() {
                return;
            }
            pick_target.set(Some((AttachmentTarget::RoundVideo(draft_target), options)));
            attachment.launch(
                FilePickerOptions::default()
                    .with_title("Choose round video note")
                    .with_filter(FileFilter::new("Videos", &["mp4", "mov"])),
            );
        }
        AppEvent::PickContactPhoto { user_id, action } => {
            if attachment.is_in_flight() {
                return;
            }
            pick_target.set(Some((
                AttachmentTarget::ContactPhoto { user_id, action },
                AttachmentOptions::default(),
            )));
            attachment.launch(
                FilePickerOptions::default()
                    .with_title("Choose contact photo")
                    .with_filter(FileFilter::new(
                        "Images",
                        &["jpg", "jpeg", "png", "webp", "bmp"],
                    )),
            );
        }
        AppEvent::PickProfilePhoto { visibility } => {
            if attachment.is_in_flight() {
                return;
            }
            pick_target.set(Some((
                AttachmentTarget::ProfilePhoto(visibility),
                AttachmentOptions::default(),
            )));
            attachment.launch(
                FilePickerOptions::default()
                    .with_title("Choose profile photo")
                    .with_filter(FileFilter::new("Images", &["jpg", "jpeg", "png", "webp"])),
            );
        }
        AppEvent::PickProfileVideo { visibility } => {
            if attachment.is_in_flight() {
                return;
            }
            pick_target.set(Some((
                AttachmentTarget::ProfileVideo(visibility),
                AttachmentOptions::default(),
            )));
            attachment.launch(
                FilePickerOptions::default()
                    .with_title("Choose profile video")
                    .with_filter(FileFilter::new("Videos", &["mp4", "mov"])),
            );
        }
        AppEvent::PickRingtone => {
            if attachment.is_in_flight() {
                return;
            }
            pick_target.set(Some((
                AttachmentTarget::Ringtone,
                AttachmentOptions::default(),
            )));
            attachment.launch(
                FilePickerOptions::default()
                    .with_title("Choose notification sound")
                    .with_filter(FileFilter::new(
                        "Audio",
                        &["mp3", "ogg", "m4a", "wav", "opus", "aac"],
                    )),
            );
        }
        AppEvent::PickAlbumMedia(chat) => {
            if attachment.is_in_flight() {
                return;
            }
            pick_target.set(Some((
                AttachmentTarget::Album(chat),
                AttachmentOptions::default(),
            )));
            attachment.launch(
                FilePickerOptions::default()
                    .with_title("Add photo or video to album")
                    .with_filter(FileFilter::new(
                        "Photos & Videos",
                        &["jpg", "jpeg", "png", "webp", "mp4", "mov", "webm"],
                    )),
            );
        }
        AppEvent::OpenAudioQueue => media_vm.get().on_audio_queue_panel(true),
        AppEvent::OpenSettings(page) => show_settings.set(Some(page)),
        AppEvent::OpenNewChat(start) => show_new_chat.set(Some(start)),
        AppEvent::OpenSecretSheet => show_secret_sheet.set(true),
        AppEvent::CloseActiveChat => {
            nav.pop_back_stack_to(&Route::List, false);
            services
                .get()
                .telegram
                .dispatch(ClientCommand::OpenChat(None));
        }
        AppEvent::SearchInChat(_) => {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseChatInfo);
        }
        AppEvent::FocusSearch => {
            let is_split = shell_size.get_non_reactive().width >= SPLIT_BREAKPOINT_DP;
            if !is_split && nav.current_route() != Some(Route::List) {
                nav.pop_back_stack_to(&Route::List, false);
                services
                    .get()
                    .telegram
                    .dispatch(ClientCommand::OpenChat(None));
            }
            pending_search.set(Some(String::new()));
        }
        AppEvent::SearchQuery(query) => {
            let is_split = shell_size.get_non_reactive().width >= SPLIT_BREAKPOINT_DP;
            if !is_split && nav.current_route() != Some(Route::List) {
                nav.pop_back_stack_to(&Route::List, false);
                services
                    .get()
                    .telegram
                    .dispatch(ClientCommand::OpenChat(None));
            }
            pending_search.set(Some(query));
        }
        AppEvent::PopoutChat { .. } => {}
        AppEvent::ToggleShortcutHints => {
            crate::keyboard_nav::toggle_shortcut_hints(keyboard_nav);
        }
        AppEvent::OpenExternalLink { .. }
        | AppEvent::OpenInAppBrowserTab { .. }
        | AppEvent::DismissBrowserOverlay
        | AppEvent::ApplyAiComposedText(_) => {}
    });

    UnhandledKeyEvents(move |event| {
        if is_cmd_or_ctrl_k(event) {
            messages.get().send(AppEvent::FocusSearch);
            return true;
        }
        if crate::keyboard_nav::is_shortcut_hints_key(event) {
            crate::keyboard_nav::toggle_shortcut_hints(keyboard_nav);
            return true;
        }
        if let Some(dir) = crate::keyboard_nav::focus_cycle_direction(event) {
            let region = crate::keyboard_nav::cycle_keyboard_focus(keyboard_nav, dir);
            if region == crate::keyboard_nav::KeyboardFocusRegion::SearchBar {
                messages.get().send(AppEvent::FocusSearch);
            }
            return true;
        }
        if event.type_() != KeyEventType::KeyDown || event.key() != Key::Escape {
            return false;
        }
        if keyboard_nav.get_non_reactive().show_hints {
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if services.get().telegram.ai_assist().value().edit.open {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseAiTextEditor);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if services.get().telegram.ai_assist().value().summary.open {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseTextSummary);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if services.get().telegram.bot_management().value().open {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseBotManagement);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if services.get().telegram.channel_feed().value().open {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseChannelFeed);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if services.get().telegram.instant_view().value().is_open() {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseInstantView);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if media_vm.get().state().value().active_video.is_some() {
            media_vm.get().on_close_video();
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if media_editor_vm.get().session().value().is_some() {
            media_editor_vm.get().on_close();
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if glass_vm.get().state().value().panel != GlassPanel::Closed {
            glass_vm.get().on_show(GlassPanel::Closed);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if services.get().telegram.chat_info().value().is_some() {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::CloseChatInfo);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if show_settings.get_non_reactive().is_some() {
            show_settings.set(None);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if show_new_chat.get_non_reactive().is_some() {
            show_new_chat.set(None);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if show_secret_sheet.get_non_reactive() {
            show_secret_sheet.set(false);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        if call_vm.get().call().value().is_some() && !call_vm.get().minimized().value() {
            call_vm.get().on_set_minimized(true);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        let is_split = shell_size.get_non_reactive().width >= SPLIT_BREAKPOINT_DP;
        if !is_split
            && services.get().telegram.discussion().value().is_none()
            && services.get().telegram.active_chat().value().is_some()
        {
            messages.get().send(AppEvent::CloseActiveChat);
            crate::keyboard_nav::restore_focus_after_dismiss(keyboard_nav);
            return true;
        }
        messages.get().send(AppEvent::DismissBrowserOverlay);
        false
    });

    let width_dp = shell_size.get().width;
    let split = width_dp >= SPLIT_BREAKPOINT_DP;
    let ctx = ShellContext {
        services,
        messages,
        media_vm,
        drop_gate,
        nav,
        pending_search,
        pending_dropped_text,
        width_dp,
        colors,
    };
    let insets = window_insets();
    let global_top_size = rememberMutableStateOf(|| Size::ZERO);

    Box(
        Modifier::empty()
            .fill_max_size()
            .on_preview_key_event(move |event| {
                if is_cmd_or_ctrl_k(event) {
                    messages.get().send(AppEvent::FocusSearch);
                    return true;
                }
                if crate::keyboard_nav::is_shortcut_hints_key(event) {
                    crate::keyboard_nav::toggle_shortcut_hints(keyboard_nav);
                    return true;
                }
                if let Some(dir) = crate::keyboard_nav::focus_cycle_direction(event) {
                    let region = crate::keyboard_nav::cycle_keyboard_focus(keyboard_nav, dir);
                    if region == crate::keyboard_nav::KeyboardFocusRegion::SearchBar {
                        messages.get().send(AppEvent::FocusSearch);
                    }
                    return true;
                }
                false
            }),
        BoxSpec::new(),
        move || {
            let shell = Modifier::empty().fill_max_size();
            let shell = match local_cover().current() {
                Some(cover) => cover.hides(shell),
                None => shell,
            };
            Box(
                shell
                    .padding_each(insets.safe_area.left, 0.0, insets.safe_area.right, 0.0)
                    .report_size_state(shell_size),
                BoxSpec::new(),
                move || {
                    let global_top_h = global_top_size.get().height;
                    let content_safe = EdgeInsets {
                        top: insets.safe_area.top + global_top_h,
                        ..insets.safe_area
                    };
                    CompositionLocalProvider(
                        [local_safe_area_insets().provides(content_safe)],
                        move || {
                            crate::media_player::RoundVideoHost(
                                media_vm,
                                shell_size.get(),
                                colors,
                                move || {
                                    if split {
                                        SplitShell(ctx);
                                    } else {
                                        StackedShell(ctx);
                                    }
                                },
                            );
                        },
                    );
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .align(Alignment::TOP_CENTER)
                            .padding_each(0.0, insets.safe_area.top, 0.0, 0.0)
                            .report_size_state(global_top_size),
                        ColumnSpec::new(),
                        move || {
                            CallOverlaySlot(call_vm, CallPresentation::Minimized, colors);
                            GlobalAudioBar(media_vm, colors);
                        },
                    );
                },
            );

            VideoPlayerSlot(media_vm, colors);
            crate::media_editor_dialog::MediaEditorSlot(media_editor_vm, colors);
            ChatInfoSlot(services, messages, media_vm, colors);
            crate::chat_stats_dialog::ChatStatsSlot(services, colors);
            crate::community_discovery_dialog::CommunityDiscoverySlot(services, colors);
            crate::channel_feed_dialog::ChannelFeedSlot(services, colors);
            crate::stories_ui::StoriesSlot(services, colors);
            crate::bot_extensions_ui::BotExtensionsSlot(services, colors);
            crate::group_call_dialog::GroupCallSlot(services, colors);
            ScheduledSlot(services, colors);
            PollVotersSlot(services, colors);
            ReportSlot(services, colors);
            DeepLinkSlot(services, messages, colors);
            InstantViewSlot(services, messages, colors);
            crate::passport_dialog::PassportSlot(services, colors);
            crate::mini_apps_ui::MiniAppsSlot(services, messages, colors);
            crate::in_app_browser_ui::InAppBrowserSlot(services, messages, colors);
            crate::bot_management_dialog::BotManagementSlot(services, colors);
            crate::ai_assist_dialog::AiAssistSlot(services, messages, colors);
            crate::keyboard_nav::KeyboardNavigationSlot(
                keyboard_nav,
                Callback::new(move || {
                    let region = crate::keyboard_nav::cycle_keyboard_focus(
                        keyboard_nav,
                        crate::keyboard_nav::FocusCycleDirection::Forward,
                    );
                    if region == crate::keyboard_nav::KeyboardFocusRegion::SearchBar {
                        messages.get().send(AppEvent::FocusSearch);
                    }
                }),
                Callback::new(move || {
                    if keyboard_nav.get_non_reactive().active_region
                        == crate::keyboard_nav::KeyboardFocusRegion::SearchBar
                    {
                        messages.get().send(AppEvent::FocusSearch);
                    }
                }),
                colors,
            );
            crate::desktop_host_ui::DesktopHostSlot(services, messages, colors);
            crate::rich_documents_ui::RichDocumentsSlot(services, colors);
            crate::paid_text::ForwardReview(services, colors);
            crate::album_composer_dialog::AlbumComposerSlot(services, messages, colors);
            crate::channel_direct_messages_dialog::ChannelDirectMessagesSlot(services, colors);
            crate::group_ephemeral_dialog::GroupEphemeralSlot(services, colors);
            crate::incoming_share_sheet::IncomingShareSlot(services, drop_gate, colors);
            crate::incoming_link::IncomingLinkSlot(
                services,
                messages,
                call_vm,
                colors,
                move || {
                    show_settings.set(None);
                    show_new_chat.set(None);
                    show_secret_sheet.set(false);
                    pending_search.set(None);
                    media_vm.get().on_close_video();
                },
            );
            CallOverlaySlot(call_vm, CallPresentation::FullScreen, colors);
            let under_header = insets.safe_area.top + global_top_size.get().height + HEADER_HEIGHT;
            crate::notice::NoticeSlot(services, under_header, colors);
            if let Some(start) = show_settings.get() {
                key(start, move || {
                    ViewModelStoreOwner(move || {
                        SettingsDialog(
                            services,
                            messages,
                            glass_vm,
                            colors,
                            start,
                            Callback::new(move || show_settings.set(None)),
                            Callback::new(move || {
                                show_settings.set(None);
                                glass_vm.get().on_show(GlassPanel::Open);
                            }),
                        );
                    });
                });
            }
            if let Some(start) = show_new_chat.get() {
                ViewModelStoreOwner(move || {
                    NewChatDialog(
                        services,
                        start.clone(),
                        colors,
                        Callback::new(move || show_new_chat.set(None)),
                    );
                });
            }
            if show_secret_sheet.get() {
                ViewModelStoreOwner(move || {
                    SecretChatSheet(
                        services,
                        colors,
                        Callback::new(move || show_secret_sheet.set(false)),
                    );
                });
            }
            GlassPanelSlot(
                glass_vm,
                shell_size.get(),
                colors,
                Modifier::empty().align(if split {
                    Alignment::BOTTOM_END
                } else {
                    Alignment::BOTTOM_CENTER
                }),
            );
        },
    );
}

#[composable]
fn SplitShell(ctx: ShellContext) {
    let destination = ctx.nav.current_route().unwrap_or(Route::List);
    BackHandler(matches!(destination, Route::Chat(_)), move || {
        if let Some(disc) = ctx.services.get().telegram.discussion().value() {
            ctx.services
                .get()
                .telegram
                .dispatch(ClientCommand::Discussion(
                    disc.target,
                    DiscussionAction::Close,
                ));
            return;
        }
        ctx.messages.get().send(AppEvent::CloseActiveChat);
    });
    let sidebar_width = (ctx.width_dp * 0.34).clamp(SIDEBAR_MIN_DP, SIDEBAR_MAX_DP);
    let msg_width = (ctx.width_dp - sidebar_width - 1.0).max(260.0);

    Row(
        Modifier::empty().fill_max_size(),
        RowSpec::new(),
        move || {
            Box(
                Modifier::empty().width(sidebar_width).fill_max_height(),
                BoxSpec::new(),
                move || {
                    ViewModelStoreOwner(move || {
                        DialogListPane(
                            ctx.services,
                            ctx.messages,
                            MessagePaneDrop {
                                gate: ctx.drop_gate,
                                pending_text: ctx.pending_dropped_text,
                            },
                            ctx.pending_search,
                            SidebarEdgeMode::Split,
                            Modifier::empty().fill_max_size(),
                            ctx.colors,
                        );
                    });
                },
            );
            Box(
                Modifier::empty()
                    .width(1.0)
                    .fill_max_height()
                    .background(ctx.colors.divider),
                BoxSpec::new(),
                || {},
            );
            Box(
                Modifier::empty().weight(1.0).fill_max_height(),
                BoxSpec::new(),
                move || {
                    match destination {
                        Route::List => {
                            EmptyChatPlaceholder(Modifier::empty().fill_max_size(), ctx.colors);
                        }
                        Route::Chat(chat_id) => {
                            let chat_override = ctx
                                .services
                                .get()
                                .telegram
                                .appearance_prefs()
                                .collectAsStateWithLifecycle()
                                .get()
                                .chat_override(chat_id)
                                .cloned();
                            let chat_colors =
                                match chat_override.as_ref().and_then(|ov| ov.accent_override) {
                                    Some(accent) => ctx
                                        .colors
                                        .with_accent_and_scale(accent, ctx.colors.text_scale),
                                    None => ctx.colors,
                                };
                            if let Some(ov) = chat_override.as_ref() {
                                crate::wallpaper::ChatWallpaperBackdrop(ov, chat_colors);
                            }
                            key(chat_id, move || {
                                ViewModelStoreOwner(move || {
                                    MessagePane(
                                        chat_id,
                                        MessagePaneDeps {
                                            services: ctx.services,
                                            messages: ctx.messages,
                                            media_vm: ctx.media_vm,
                                        },
                                        MessagePaneDrop {
                                            gate: ctx.drop_gate,
                                            pending_text: ctx.pending_dropped_text,
                                        },
                                        MessagePaneLayout {
                                            show_back: false,
                                            auto_focus_composer: true,
                                            max_width_dp: msg_width,
                                        },
                                        chat_colors,
                                        Modifier::empty().fill_max_size(),
                                    );
                                });
                            });
                        }
                    }
                    DiscussionSlot(
                        MessagePaneDeps {
                            services: ctx.services,
                            messages: ctx.messages,
                            media_vm: ctx.media_vm,
                        },
                        MessagePaneDrop {
                            gate: ctx.drop_gate,
                            pending_text: ctx.pending_dropped_text,
                        },
                        msg_width,
                        ctx.colors,
                    );
                },
            );
        },
    );
}

#[composable]
fn StackedShell(ctx: ShellContext) {
    let msg_width = if ctx.width_dp > 0.0 {
        ctx.width_dp.max(260.0)
    } else {
        360.0
    };
    // The screens have no ground of their own, so they push each other aside and never overlap.
    let transitions = if crate::motion::is_motion_reduced() {
        NavTransitions::fade(screen_fade())
    } else {
        NavTransitions::slide(screen_push())
    };
    let screen = move |route| match route {
        Route::List => DialogListPane(
            ctx.services,
            ctx.messages,
            MessagePaneDrop {
                gate: ctx.drop_gate,
                pending_text: ctx.pending_dropped_text,
            },
            ctx.pending_search,
            SidebarEdgeMode::FullScreen,
            Modifier::empty().fill_max_size(),
            ctx.colors,
        ),
        Route::Chat(chat_id) => {
            let chat_override = ctx
                .services
                .get()
                .telegram
                .appearance_prefs()
                .collectAsStateWithLifecycle()
                .get()
                .chat_override(chat_id)
                .cloned();
            let chat_colors = match chat_override.as_ref().and_then(|ov| ov.accent_override) {
                Some(accent) => ctx
                    .colors
                    .with_accent_and_scale(accent, ctx.colors.text_scale),
                None => ctx.colors,
            };
            Box(
                Modifier::empty().fill_max_size(),
                BoxSpec::new(),
                move || {
                    if let Some(ov) = chat_override.as_ref() {
                        crate::wallpaper::ChatWallpaperBackdrop(ov, chat_colors);
                    }
                    MessagePane(
                        chat_id,
                        MessagePaneDeps {
                            services: ctx.services,
                            messages: ctx.messages,
                            media_vm: ctx.media_vm,
                        },
                        MessagePaneDrop {
                            gate: ctx.drop_gate,
                            pending_text: ctx.pending_dropped_text,
                        },
                        MessagePaneLayout {
                            show_back: true,
                            auto_focus_composer: false,
                            max_width_dp: msg_width,
                        },
                        chat_colors,
                        Modifier::empty().fill_max_size(),
                    );
                    SwipedDiscussion(ctx, msg_width, chat_colors);
                },
            );
        }
    };
    crate::veil::VeilUnder(ctx.colors, move || {
        let transitions = transitions.clone();
        SwipeBackArea(Modifier::empty().fill_max_size(), move || {
            NavHostWithTransitions(ctx.nav, transitions.clone(), |_| None::<DialogSpec>, screen);
        });
    });
}

/// The comments over a chat. They follow the back gesture.
#[composable]
fn SwipedDiscussion(ctx: ShellContext, width: f32, colors: CrangramPalette) {
    let discussion = move || ctx.services.get().telegram.discussion();
    let is_open = discussion().collectAsStateWithLifecycle().get().is_some();
    let close = move || {
        if let Some(open) = discussion().value() {
            ctx.services
                .get()
                .telegram
                .dispatch(ClientCommand::Discussion(
                    open.target,
                    DiscussionAction::Close,
                ));
        }
    };
    let out = rememberSwipeOut(close);
    let (followed, left) = (out.clone(), out.clone());
    PredictiveBackHandler(
        is_open,
        move |gesture| {
            followed.follow(match gesture {
                BackGesture::Started(event) | BackGesture::Progressed(event) => {
                    Some(event.progress)
                }
                BackGesture::Cancelled => None,
            });
        },
        move || {
            if !left.leaves() {
                close();
            }
        },
    );
    Box(
        out.carried(Modifier::empty().fill_max_size()),
        BoxSpec::new(),
        move || {
            DiscussionSlot(
                MessagePaneDeps {
                    services: ctx.services,
                    messages: ctx.messages,
                    media_vm: ctx.media_vm,
                },
                MessagePaneDrop {
                    gate: ctx.drop_gate,
                    pending_text: ctx.pending_dropped_text,
                },
                width,
                colors,
            );
        },
    );
}

/// Paints the current app wallpaper behind a full-screen page, including the system insets.
#[composable]
pub(crate) fn AppPage(palette: CrangramPalette, content: impl Fn() + 'static) {
    Box(
        Modifier::empty().fill_max_size(),
        BoxSpec::new().content_alignment(Alignment::TOP_CENTER),
        move || {
            Wallpaper(palette);
            content();
        },
    );
}

fn can_replace_media_target(repo: &TelegramRepository, chat: ChatId, message_id: i64) -> bool {
    let can_post = repo
        .dialogs()
        .value()
        .find_dialog(chat)
        .is_none_or(|d| d.can_post);
    let messages = repo.messages().value();
    let active_hit = (repo.active_chat().value() == Some(chat))
        .then(|| messages.active_messages.iter().find(|m| m.id == message_id))
        .flatten();
    let found = active_hit.cloned().or_else(|| {
        let disc = repo.discussion().value()?;
        if disc.group_chat == Some(chat) {
            disc.messages.iter().find(|m| m.id == message_id).cloned()
        } else if disc.root_chat == Some(chat) {
            disc.root_messages
                .iter()
                .find(|m| m.id == message_id)
                .cloned()
        } else {
            None
        }
    });
    can_post && found.is_some_and(|msg| msg.can_replace_media(chat))
}
