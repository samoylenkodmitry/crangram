// Liquid Glass UI for Telegram Mini App permission prompts, active Mini App sessions with
// close confirmation guards, and attachment-menu bot management (B02).

use std::{cell::Cell, rc::Rc};

use crangram_client::{
    ActiveMiniAppSession, AttachMenuBotEntry, AttachMenuToggleAction, BrowserTabSource, ChatId,
    MiniAppCloseGuard, MiniAppDevicePermissions, MiniAppLaunchRequest, MiniAppLaunchSource,
    MiniAppPermissionPrompt, WriteAccessConsent, mini_app_display_host,
};
use cranpose::{
    WebViewEvent, WebViewWithController,
    prelude::{
        Alignment, Box, BoxSpec, BoxWithConstraints, BoxWithConstraintsScope, Column, ColumnSpec,
        LaunchedEffect, LinearArrangement, Modifier, Row, RowSpec, ScrollState, Text,
        VerticalAlignment, composable, key, local_uri_handler, remember, rememberMutableStateOf,
        rememberWebViewController,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};
use cranpose_services::local_haptics;

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton, VectorIconButtonWithModifier},
    mini_app_bridge::{
        BridgeAccess, BridgeAvailability, MiniAppBridgeEvent, MiniAppMainButton, MiniAppViewport,
        TELEGRAM_WEBVIEW_INIT_SCRIPT, device_motion_status_js, file_picker_result_js,
        home_screen_checked_js, location_data_js, parse_bridge_message, simple_event_js,
        theme_changed_js, viewport_changed_js,
    },
    mini_apps_dock::{
        MiniAppShortcutSection, MiniAppSwitcherStrip, MinimizedMiniAppsTray, ShortcutFeedback,
        pin_mini_app_shortcut,
    },
    presentation::{AppEvent, AppMessages, MiniAppsViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, PillButton, PillButtonEnabled, glass_modal_modifier,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LaunchActivity {
    Idle,
    Launching,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToggleActivity {
    Idle,
    Updating,
}

#[composable]
pub(crate) fn MiniAppsSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    ViewModelStoreOwner(move || {
        let vm = viewModel("mini-apps-slot", move |scope| {
            MiniAppsViewModel::new(scope, services.get().telegram.clone())
        });
        let state = vm.get().state().collectAsStateWithLifecycle().get();

        if !matches!(
            state.age_check,
            crangram_client::AgeCheck::Closed | crangram_client::AgeCheck::Active(_)
        ) {
            AgeCheckDialog(state.age_check, vm, palette);
        } else if let Some(prompt) = state.permission_prompt {
            let activity = if state.launching {
                LaunchActivity::Launching
            } else {
                LaunchActivity::Idle
            };
            MiniAppPermissionDialog(prompt, activity, vm, palette);
        } else if let Some(session) = state.active_session.clone() {
            let device_perms = state.device_permissions_for(session.bot_id);
            ActiveMiniAppDialog(
                session,
                device_perms,
                state.minimized_sessions,
                state.status_message,
                state.error,
                vm,
                messages,
                palette,
            );
        } else if !state.minimized_sessions.is_empty() {
            MinimizedMiniAppsTray(state.minimized_sessions, vm, palette);
        }
    });
}

#[composable]
fn AgeCheckDialog(
    check: crangram_client::AgeCheck,
    vm: Handle<MiniAppsViewModel>,
    palette: CrangramPalette,
) {
    use crangram_client::AgeCheck;
    let message = match &check {
        AgeCheck::Profile(_) => {
            "Telegram has restricted this profile. Check access before viewing its details."
                .to_owned()
        }
        AgeCheck::Checking => "Checking the requirements with Telegram…".to_owned(),
        AgeCheck::Unavailable => "Telegram could not confirm the current age requirements.".into(),
        AgeCheck::NotRequired => {
            "Telegram does not currently require video verification for this account.".into()
        }
        AgeCheck::Offer {
            username,
            region,
            minimum,
        } => {
            let location = if region.is_empty() {
                String::new()
            } else {
                format!(" in {region}")
            };
            format!(
                "Telegram requires a minimum age of {minimum}{location}. The verification Mini App @{username} may request camera access for a video check. Continue only if you agree to share video with this service."
            )
        }
        _ => return,
    };
    let offer = matches!(check, AgeCheck::Offer { .. });
    let profile = matches!(check, AgeCheck::Profile(_));
    let retry = check == AgeCheck::Unavailable;
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close_age(),
        move || {
            let body = message.clone();
            Column(
                glass_modal_modifier(
                    Modifier::empty()
                        .width_in(0.0, 420.0)
                        .test_tag("age-check-dialog"),
                    20.0,
                    palette,
                )
                .padding(16.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    Text(
                        "Age verification",
                        Modifier::empty(),
                        text_style(18.0, FontWeight::BOLD, palette.text_primary),
                    );
                    Text(
                        body.clone(),
                        Modifier::empty(),
                        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    if offer || profile || retry {
                        PillButton(
                            if profile {
                                "18+ · Check access"
                            } else if offer {
                                "Open verification app"
                            } else {
                                "Retry"
                            }
                            .into(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty().test_tag("age-check-continue"),
                            move || {
                                if offer || profile {
                                    vm.get().on_accept_age();
                                } else {
                                    vm.get().on_check_age();
                                }
                            },
                        );
                    }
                    PillButton(
                        if offer { "Cancel" } else { "Close" }.into(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty().test_tag("age-check-close"),
                        move || vm.get().on_close_age(),
                    );
                },
            );
        },
    );
}

#[composable]
fn MiniAppPermissionDialog(
    prompt: MiniAppPermissionPrompt,
    activity: LaunchActivity,
    vm: Handle<MiniAppsViewModel>,
    palette: CrangramPalette,
) {
    let launching = activity == LaunchActivity::Launching;
    let write_consent = rememberMutableStateOf(|| WriteAccessConsent::Declined);
    let host_label = prompt
        .url
        .as_deref()
        .map(mini_app_display_host)
        .unwrap_or_else(|| "Telegram Mini App".to_owned());

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_cancel_prompt(),
        move || {
            let prompt = prompt.clone();
            let host_label = host_label.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("mini-app-permission-dialog")
                        .width_in(0.0, 420.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let title = prompt.title.clone();
                    let bot_name = prompt.bot_name.clone();
                    let host = host_label.clone();
                    let req_write = prompt.requests_write_access;
                    let needs_install = prompt.needs_attach_install;
                    let side_disclaimer = prompt.side_menu_disclaimer;
                    let consent = write_consent.get();
                    Column(
                        Modifier::empty().fill_max_width().padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            Text(
                                format!("Open Mini App · {title}"),
                                Modifier::empty(),
                                text_style(17.0, FontWeight::BOLD, palette.text_primary),
                            );
                            Text(
                                format!("Bot: {bot_name} · Origin: {host}"),
                                Modifier::empty().test_tag("mini-app-permission-origin"),
                                text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                            );
                            Text(
                                "This Mini App will receive your public Telegram display name, language, and theme colors. Paid Telegram Stars and wallet payments are never authorized.",
                                Modifier::empty(),
                                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                            );
                            if needs_install {
                                Text(
                                    "Launching will also add this bot to your attachment menu.",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
                                );
                            }
                            if side_disclaimer {
                                Text(
                                    "This bot is provided by a third-party developer outside Telegram.",
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.warning_amber),
                                );
                            }
                            if req_write {
                                let granted = consent == WriteAccessConsent::Granted;
                                PillButton(
                                    if granted {
                                        "Allow bot to send messages: Granted"
                                    } else {
                                        "Allow bot to send messages: Declined"
                                    }
                                    .to_owned(),
                                    if granted {
                                        palette.accent_soft
                                    } else {
                                        palette.surface
                                    },
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .semantics(move |cfg| cfg.selected = Some(granted))
                                        .test_tag("mini-app-write-toggle"),
                                    move || {
                                        write_consent.set(if granted {
                                            WriteAccessConsent::Declined
                                        } else {
                                            WriteAccessConsent::Granted
                                        });
                                    },
                                );
                            }
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    PillButton(
                                        "Cancel".to_owned(),
                                        palette.surface,
                                        palette.text_primary,
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("mini-app-permission-cancel"),
                                        move || vm.get().on_cancel_prompt(),
                                    );
                                    PillButtonEnabled(
                                        if launching {
                                            "Launching..."
                                        } else {
                                            "Launch Mini App"
                                        }
                                        .to_owned(),
                                        palette.accent,
                                        palette.text_on_accent,
                                        !launching,
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("mini-app-permission-confirm"),
                                        move || vm.get().on_confirm_launch(consent),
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

#[derive(Clone, PartialEq, Eq)]
enum WebViewLoadState {
    Loading,
    Loaded(String),
    Failed(String),
}

const MINI_APP_COMPACT_HEIGHT: f32 = 280.0;
const MINI_APP_EXPANDED_HEIGHT: f32 = 420.0;
const MINI_APP_MIN_HEIGHT: f32 = 120.0;
const MINI_APP_DIALOG_CHROME_HEIGHT: f32 = 240.0;

fn constrained_webview_height(max_window_height: f32, is_expanded: bool, extra_chrome: f32) -> f32 {
    let desired = if is_expanded {
        MINI_APP_EXPANDED_HEIGHT
    } else {
        MINI_APP_COMPACT_HEIGHT
    };
    if max_window_height.is_finite() && max_window_height > 0.0 {
        let available = (max_window_height - MINI_APP_DIALOG_CHROME_HEIGHT - extra_chrome)
            .max(MINI_APP_MIN_HEIGHT);
        desired.min(available)
    } else {
        desired
    }
}

fn mini_app_viewport(height: f32, is_expanded: bool) -> MiniAppViewport {
    MiniAppViewport {
        height,
        is_expanded,
        is_state_stable: true,
    }
}

#[composable]
#[expect(
    clippy::too_many_arguments,
    reason = "session, permissions, minimized tray, banners, vm, messages, and palette are distinct UI inputs"
)]
fn ActiveMiniAppDialog(
    session: ActiveMiniAppSession,
    device_perms: MiniAppDevicePermissions,
    minimized_sessions: Vec<ActiveMiniAppSession>,
    status_message: Option<String>,
    error: Option<String>,
    vm: Handle<MiniAppsViewModel>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let host = mini_app_display_host(&session.url);
    let web_state = rememberMutableStateOf(|| WebViewLoadState::Loading);
    let controller = rememberWebViewController();
    let expanded = rememberMutableStateOf(|| session.fullsize || session.fullscreen);
    let back_visible = rememberMutableStateOf(|| false);
    let main_button = rememberMutableStateOf(MiniAppMainButton::default);
    let bridge_ready = rememberMutableStateOf(|| false);
    let shortcut_feedback = rememberMutableStateOf(|| ShortcutFeedback::None);
    let measured_height = remember(|| Rc::new(Cell::new(0.0_f32))).with(Rc::clone);
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_request_close(),
        move || {
            let session = session.clone();
            let minimized_sessions = minimized_sessions.clone();
            let status_message = status_message.clone();
            let error = error.clone();
            let host = host.clone();
            let controller = controller.clone();
            let measured_height = Rc::clone(&measured_height);
            BoxWithConstraints(Modifier::empty(), move |outer| {
                let window_max_height = outer.constraints().max_height;
                let session = session.clone();
                let minimized_sessions = minimized_sessions.clone();
                let status_message = status_message.clone();
                let error = error.clone();
                let host = host.clone();
                let controller = controller.clone();
                let measured_height = Rc::clone(&measured_height);
                Box(
                    glass_modal_modifier(
                        Modifier::empty()
                            .padding_symmetric(8.0, 0.0)
                            .test_tag("mini-app-session-dialog")
                            .width_in(0.0, 460.0),
                        20.0,
                        palette,
                    )
                    .clip_to_bounds(),
                    BoxSpec::new(),
                    move || {
                        let session_for_actions = session.clone();
                        let minimized_for_strip = minimized_sessions.clone();
                        let title = session.title.clone();
                        let bot_name = session.bot_name.clone();
                        let url = session.url.clone();
                        let host = host.clone();
                        let query_id = session.query_id;
                        let guard = session.close_guard;
                        let pending_close = session.close_confirmation_pending;
                        let status_message = status_message.clone();
                        let error = error.clone();
                        let controller = controller.clone();
                        let measured_height = Rc::clone(&measured_height);
                        Column(
                            Modifier::empty().fill_max_width().padding(20.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                            move || {
                                let hdr_title = title.clone();
                                let back_ctrl = controller.clone();
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        let row_title = hdr_title.clone();
                                        let ctrl = back_ctrl.clone();
                                        Row(
                                            Modifier::empty().weight(1.0),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(8.0),
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                if back_visible.get() {
                                                    let ctrl_click = ctrl.clone();
                                                    VectorIconButtonWithModifier(
                                                        IconKind::Back,
                                                        IconButtonSpec::round(
                                                            palette.surface,
                                                            palette.text_primary,
                                                            32.0,
                                                        ),
                                                        Modifier::empty()
                                                            .test_tag("mini-app-back-btn"),
                                                        move || {
                                                            ctrl_click.eval_js(simple_event_js(
                                                                "back_button_pressed",
                                                            ));
                                                        },
                                                    );
                                                }
                                                Text(
                                                    row_title.clone(),
                                                    Modifier::empty().weight(1.0),
                                                    text_style(
                                                        17.0,
                                                        FontWeight::BOLD,
                                                        palette.text_primary,
                                                    ),
                                                );
                                            },
                                        );
                                        Row(
                                            Modifier::empty(),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(6.0),
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                PillButton(
                                                    "Minimize".to_owned(),
                                                    palette.surface,
                                                    palette.text_primary,
                                                    Modifier::empty()
                                                        .test_tag("mini-app-minimize-btn"),
                                                    move || vm.get().on_minimize(),
                                                );
                                                VectorIconButton(
                                                    IconKind::Close,
                                                    IconButtonSpec::round(
                                                        palette.surface,
                                                        palette.text_secondary,
                                                        34.0,
                                                    ),
                                                    move || vm.get().on_request_close(),
                                                );
                                            },
                                        );
                                    },
                                );
                                Text(
                                    format!("{bot_name} · HTTPS · {host}"),
                                    Modifier::empty().test_tag("mini-app-session-host"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                                );
                                if let Some(err) = error.clone() {
                                    Text(
                                        err,
                                        Modifier::empty(),
                                        text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                    );
                                } else if let Some(msg) = status_message.clone() {
                                    Text(
                                        msg,
                                        Modifier::empty(),
                                        text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                    );
                                }
                                let url_box = url.clone();
                                let is_expanded = expanded.get();
                                let extra_chrome = if main_button.get().is_visible {
                                    48.0
                                } else {
                                    0.0
                                };
                                let webview_height = constrained_webview_height(
                                    window_max_height,
                                    is_expanded,
                                    extra_chrome,
                                );
                                let box_controller = controller.clone();
                                let box_measured = Rc::clone(&measured_height);
                                let session_for_bridge = session_for_actions.clone();
                                Box(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(12.0)
                                        .padding(10.0),
                                    BoxSpec::new(),
                                    move || {
                                        let url_display = url_box.clone();
                                        let url_open = url_box.clone();
                                        let url_webview = url_box.clone();
                                        let col_controller = box_controller.clone();
                                        let col_measured = Rc::clone(&box_measured);
                                        let col_session = session_for_bridge.clone();
                                        Column(
                                            Modifier::empty().fill_max_width(),
                                            ColumnSpec::new().vertical_arrangement(
                                                LinearArrangement::SpacedBy(8.0),
                                            ),
                                            move || {
                                                if !pending_close {
                                                    let slot_url = url_webview.clone();
                                                    let slot_ctrl = col_controller.clone();
                                                    let slot_measured = Rc::clone(&col_measured);
                                                    let slot_session = col_session.clone();
                                                    let is_active = bridge_ready.get()
                                                        || matches!(
                                                            web_state.get(),
                                                            WebViewLoadState::Loaded(_)
                                                        );
                                                    BoxWithConstraints(
                                                        Modifier::empty()
                                                            .fill_max_width()
                                                            .height(webview_height),
                                                        move |slot| {
                                                            let actual_h = slot
                                                                .constraints()
                                                                .max_height
                                                                .min(webview_height);
                                                            slot_measured.set(actual_h);
                                                            let sync_ctrl = slot_ctrl.clone();
                                                            let rounded_h = actual_h.round() as i32;
                                                            LaunchedEffect(
                                                                (rounded_h, is_expanded, is_active),
                                                                move |_| async move {
                                                                    if is_active && rounded_h > 0 {
                                                                        sync_ctrl.eval_js(
                                                                            viewport_changed_js(
                                                                                mini_app_viewport(
                                                                                    actual_h,
                                                                                    is_expanded,
                                                                                ),
                                                                            ),
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                            let event_ctrl = slot_ctrl.clone();
                                                            let event_measured =
                                                                Rc::clone(&slot_measured);
                                                            let event_session =
                                                                slot_session.clone();
                                                            let uri_bridge =
                                                                local_uri_handler().current();
                                                            let haptics = local_haptics().current();
                                                            WebViewWithController(
                                                                &slot_url,
                                                                &slot_ctrl,
                                                                TELEGRAM_WEBVIEW_INIT_SCRIPT,
                                                                Modifier::empty()
                                                                    .fill_max_size()
                                                                    .test_tag("mini-app-webview"),
                                                                move |event| match event {
                                                                    WebViewEvent::Loaded(
                                                                        loaded_url,
                                                                    ) => {
                                                                        web_state.set(
                                                                        WebViewLoadState::Loaded(
                                                                            loaded_url,
                                                                        ),
                                                                    );
                                                                        let exp = expanded
                                                                            .get_non_reactive();
                                                                        event_ctrl.eval_js(
                                                                            theme_changed_js(
                                                                                palette,
                                                                            ),
                                                                        );
                                                                        event_ctrl.eval_js(
                                                                            viewport_changed_js(
                                                                                mini_app_viewport(
                                                                                    event_measured
                                                                                        .get(),
                                                                                    exp,
                                                                                ),
                                                                            ),
                                                                        );
                                                                    }
                                                                    WebViewEvent::Failed(
                                                                        reason,
                                                                    ) => {
                                                                        web_state.set(
                                                                        WebViewLoadState::Failed(
                                                                            reason,
                                                                        ),
                                                                    );
                                                                    }
                                                                    WebViewEvent::Message(
                                                                        payload,
                                                                    ) => {
                                                                        if let Some(msg) =
                                                                            parse_bridge_message(
                                                                                &payload,
                                                                            )
                                                                        {
                                                                            match msg {
                                                                            MiniAppBridgeEvent::Ready => {
                                                                                bridge_ready
                                                                                    .set(true);
                                                                                let exp = expanded
                                                                                    .get_non_reactive();
                                                                                event_ctrl.eval_js(
                                                                                    theme_changed_js(
                                                                                        palette,
                                                                                    ),
                                                                                );
                                                                                event_ctrl.eval_js(
                                                                                    viewport_changed_js(
                                                                                        mini_app_viewport(
                                                                                            event_measured
                                                                                                .get(),
                                                                                            exp,
                                                                                        ),
                                                                                    ),
                                                                                );
                                                                            }
                                                                            MiniAppBridgeEvent::Expand => {
                                                                                expanded.set(true);
                                                                            }
                                                                            MiniAppBridgeEvent::VerifyAge=>vm.get().on_age_event(event_session.bot_id),
                                                                            MiniAppBridgeEvent::Close => {
                                                                                vm.get()
                                                                                    .on_request_close();
                                                                            }
                                                                            MiniAppBridgeEvent::SetupClosingBehavior {
                                                                                need_confirmation,
                                                                            } => {
                                                                                vm.get()
                                                                                    .on_set_close_guard(
                                                                                        if need_confirmation {
                                                                                            MiniAppCloseGuard::RequireConfirm
                                                                                        } else {
                                                                                            MiniAppCloseGuard::AllowImmediate
                                                                                        },
                                                                                    );
                                                                            }
                                                                            MiniAppBridgeEvent::SetupBackButton {
                                                                                is_visible,
                                                                            } => {
                                                                                back_visible.set(
                                                                                    is_visible,
                                                                                );
                                                                            }
                                                                            MiniAppBridgeEvent::SetupMainButton(
                                                                                btn,
                                                                            ) => {
                                                                                main_button
                                                                                    .set(btn);
                                                                            }
                                                                            MiniAppBridgeEvent::TriggerHaptic(
                                                                                feedback,
                                                                            ) => {
                                                                                haptics.perform(
                                                                                    feedback,
                                                                                );
                                                                            }
                                                                            MiniAppBridgeEvent::OpenLink {
                                                                                url,
                                                                            } => {
                                                                                let _ = &uri_bridge;
                                                                                messages.get().send(
                                                                                    AppEvent::OpenInAppBrowserTab {
                                                                                        url,
                                                                                        title: None,
                                                                                        source: BrowserTabSource::MiniApp {
                                                                                            bot_id: event_session.bot_id,
                                                                                            bot_name: event_session.bot_name.clone(),
                                                                                        },
                                                                                    },
                                                                                );
                                                                            }
                                                                            MiniAppBridgeEvent::OpenTgLink {
                                                                                path_full,
                                                                            } => {
                                                                                vm.get()
                                                                                    .on_open_tg_link(
                                                                                        &path_full,
                                                                                    );
                                                                            }
                                                                            MiniAppBridgeEvent::RequestTheme => {
                                                                                event_ctrl.eval_js(
                                                                                    theme_changed_js(
                                                                                        palette,
                                                                                    ),
                                                                                );
                                                                            }
                                                                            MiniAppBridgeEvent::RequestViewport => {
                                                                                let exp = expanded
                                                                                    .get_non_reactive();
                                                                                event_ctrl.eval_js(
                                                                                    viewport_changed_js(
                                                                                        mini_app_viewport(
                                                                                            event_measured
                                                                                                .get(),
                                                                                            exp,
                                                                                        ),
                                                                                    ),
                                                                                );
                                                                            }
                                                                            MiniAppBridgeEvent::AddToHomeScreen => {
                                                                                let (fb, ev) =
                                                                                    pin_mini_app_shortcut(
                                                                                        &event_session,
                                                                                    );
                                                                                shortcut_feedback
                                                                                    .set(fb);
                                                                                event_ctrl.eval_js(
                                                                                    simple_event_js(
                                                                                        ev,
                                                                                    ),
                                                                                );
                                                                            }
                                                                            MiniAppBridgeEvent::CheckHomeScreenStatus => {
                                                                                let status = if cranpose_services::home_shortcut_supported() {
                                                                                    "unknown"
                                                                                } else {
                                                                                    "unsupported"
                                                                                };
                                                                                event_ctrl.eval_js(
                                                                                    home_screen_checked_js(
                                                                                        status,
                                                                                    ),
                                                                                );
                                                                            }
                                                                            MiniAppBridgeEvent::CheckLocation
                                                                            | MiniAppBridgeEvent::RequestLocation => {
                                                                                let avail = if cranpose_services::location::location_available() {
                                                                                    BridgeAvailability::Available
                                                                                } else {
                                                                                    BridgeAvailability::Unavailable
                                                                                };
                                                                                let granted = device_perms.location.is_granted();
                                                                                let fix = if granted {
                                                                                    cranpose_services::location::location()
                                                                                        .live_fix()
                                                                                        .map(|f| (f.latitude, f.longitude))
                                                                                } else {
                                                                                    None
                                                                                };
                                                                                event_ctrl.eval_js(location_data_js(
                                                                                    avail,
                                                                                    if granted {
                                                                                        BridgeAccess::Granted
                                                                                    } else {
                                                                                        BridgeAccess::Denied
                                                                                    },
                                                                                    fix,
                                                                                ));
                                                                            }
                                                                            MiniAppBridgeEvent::StartDeviceMotion => {
                                                                                let avail = if cranpose_services::device_motion::device_motion_available() {
                                                                                    BridgeAvailability::Available
                                                                                } else {
                                                                                    BridgeAvailability::Unavailable
                                                                                };
                                                                                event_ctrl.eval_js(device_motion_status_js(
                                                                                    avail,
                                                                                    if device_perms.device_motion.is_granted() {
                                                                                        BridgeAccess::Granted
                                                                                    } else {
                                                                                        BridgeAccess::Denied
                                                                                    },
                                                                                ));
                                                                            }
                                                                            MiniAppBridgeEvent::StopDeviceMotion => {
                                                                                event_ctrl.eval_js(device_motion_status_js(
                                                                                    BridgeAvailability::Available,
                                                                                    BridgeAccess::Denied,
                                                                                ));
                                                                            }
                                                                            MiniAppBridgeEvent::OpenFilePicker => {
                                                                                if !device_perms.file_attachment.is_granted() {
                                                                                    event_ctrl.eval_js(file_picker_result_js(None));
                                                                                }
                                                                            }
                                                                            MiniAppBridgeEvent::Unknown => {}
                                                                        }
                                                                        }
                                                                    }
                                                                },
                                                            );
                                                        },
                                                    );
                                                    let web_hint = match web_state.get() {
                                                        WebViewLoadState::Loading => {
                                                            "Embedded WebView loading…".to_owned()
                                                        }
                                                        WebViewLoadState::Loaded(loaded) => {
                                                            if bridge_ready.get() {
                                                                format!(
                                                                    "Ready · {}",
                                                                    mini_app_display_host(&loaded)
                                                                )
                                                            } else {
                                                                format!(
                                                                    "Embedded · {}",
                                                                    mini_app_display_host(&loaded)
                                                                )
                                                            }
                                                        }
                                                        WebViewLoadState::Failed(reason) => {
                                                            format!(
                                                                "Embedded WebView unavailable: {reason}"
                                                            )
                                                        }
                                                    };
                                                    Text(
                                                        web_hint,
                                                        Modifier::empty()
                                                            .test_tag("mini-app-webview-status"),
                                                        text_style(
                                                            11.0,
                                                            FontWeight::MEDIUM,
                                                            palette.text_secondary,
                                                        ),
                                                    );
                                                    let current_main = main_button.get();
                                                    if current_main.is_visible {
                                                        let main_ctrl = col_controller.clone();
                                                        PillButtonEnabled(
                                                            current_main.text.clone(),
                                                            current_main
                                                                .color
                                                                .unwrap_or(palette.accent),
                                                            current_main
                                                                .text_color
                                                                .unwrap_or(palette.text_on_accent),
                                                            current_main.is_active,
                                                            Modifier::empty()
                                                                .fill_max_width()
                                                                .test_tag("mini-app-main-btn"),
                                                            move || {
                                                                main_ctrl.eval_js(simple_event_js(
                                                                    "main_button_pressed",
                                                                ));
                                                            },
                                                        );
                                                    }
                                                }
                                                Text(
                                                    url_display.clone(),
                                                    Modifier::empty(),
                                                    text_style(
                                                        11.5,
                                                        FontWeight::NORMAL,
                                                        palette.text_secondary,
                                                    ),
                                                );
                                                let open_target = url_open.clone();
                                                let uri = local_uri_handler().current();
                                                PillButton(
                                                    "Open Verified Mini App in Browser".to_owned(),
                                                    palette.accent,
                                                    palette.text_on_accent,
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .test_tag("mini-app-open-browser"),
                                                    move || {
                                                        if let Err(err) = uri.open_uri(&open_target)
                                                        {
                                                            log::warn!(
                                                                "failed to open Mini App URL: {err}"
                                                            );
                                                        }
                                                    },
                                                );
                                            },
                                        );
                                    },
                                );
                                let tab_open_url = session_for_actions.url.clone();
                                let tab_open_title = session_for_actions.title.clone();
                                let tab_open_bot_id = session_for_actions.bot_id;
                                let tab_open_bot_name = session_for_actions.bot_name.clone();
                                PillButton(
                                    "Open Link in In-App Tab".to_owned(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("mini-app-open-in-app-tab"),
                                    move || {
                                        vm.get().on_minimize();
                                        messages.get().send(AppEvent::OpenInAppBrowserTab {
                                            url: tab_open_url.clone(),
                                            title: Some(tab_open_title.clone()),
                                            source: BrowserTabSource::MiniApp {
                                                bot_id: tab_open_bot_id,
                                                bot_name: tab_open_bot_name.clone(),
                                            },
                                        });
                                    },
                                );
                                MiniAppShortcutSection(
                                    session_for_actions.clone(),
                                    shortcut_feedback,
                                    palette,
                                );
                                crate::mini_app_device_ui::MiniAppDevicePermissionsSection(
                                    session_for_actions.bot_id,
                                    device_perms,
                                    controller.clone(),
                                    vm,
                                    palette,
                                );
                                MiniAppSwitcherStrip(minimized_for_strip.clone(), vm, palette);
                                let require_confirm = guard == MiniAppCloseGuard::RequireConfirm;
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                    move || {
                                        PillButton(
                                            if require_confirm {
                                                "Close Guard: On"
                                            } else {
                                                "Close Guard: Off"
                                            }
                                            .to_owned(),
                                            if require_confirm {
                                                palette.accent_soft
                                            } else {
                                                palette.surface
                                            },
                                            palette.accent_text,
                                            Modifier::empty()
                                                .weight(1.0)
                                                .test_tag("mini-app-close-guard-toggle"),
                                            move || {
                                                vm.get().on_set_close_guard(if require_confirm {
                                                    MiniAppCloseGuard::AllowImmediate
                                                } else {
                                                    MiniAppCloseGuard::RequireConfirm
                                                });
                                            },
                                        );
                                        if query_id.is_some() {
                                            PillButton(
                                                "Keep Alive".to_owned(),
                                                palette.surface,
                                                palette.accent_text,
                                                Modifier::empty().test_tag("mini-app-prolong-btn"),
                                                move || vm.get().on_prolong(),
                                            );
                                        }
                                        PillButton(
                                            "Close".to_owned(),
                                            palette.danger_soft,
                                            palette.danger_red,
                                            Modifier::empty().test_tag("mini-app-close-btn"),
                                            move || vm.get().on_request_close(),
                                        );
                                    },
                                );
                                if pending_close {
                                    Column(
                                        Modifier::empty()
                                            .fill_max_width()
                                            .background(palette.danger_soft)
                                            .rounded_corners(12.0)
                                            .padding(12.0)
                                            .test_tag("mini-app-close-confirm-card"),
                                        ColumnSpec::new()
                                            .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                                        move || {
                                            Text(
                                                "Close this Mini App? Unsaved changes inside the Mini App may be lost.",
                                                Modifier::empty(),
                                                text_style(
                                                    12.5,
                                                    FontWeight::MEDIUM,
                                                    palette.text_primary,
                                                ),
                                            );
                                            Row(
                                                Modifier::empty().fill_max_width(),
                                                RowSpec::new().horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(8.0),
                                                ),
                                                move || {
                                                    PillButton(
                                                        "Keep Open".to_owned(),
                                                        palette.surface,
                                                        palette.text_primary,
                                                        Modifier::empty()
                                                            .weight(1.0)
                                                            .test_tag("mini-app-close-cancel-btn"),
                                                        move || vm.get().on_cancel_close(),
                                                    );
                                                    PillButton(
                                                        "Close Mini App".to_owned(),
                                                        palette.danger_red,
                                                        palette.text_on_accent,
                                                        Modifier::empty()
                                                            .weight(1.0)
                                                            .test_tag("mini-app-close-confirm-btn"),
                                                        move || vm.get().on_confirm_close(),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                }
                            },
                        );
                    },
                );
            });
        },
    );
}

#[composable]
pub(crate) fn AttachMenuBotsDialog(
    services: Handle<AppServices>,
    active_chat: Option<ChatId>,
    palette: CrangramPalette,
    on_dismiss: Callback,
) {
    let vm = viewModel("attach-menu-bots", move |scope| {
        MiniAppsViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let dismiss_bg = on_dismiss.clone();

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let state = state.clone();
            let close = on_dismiss.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("attach-menu-bots-dialog")
                        .width_in(0.0, 440.0)
                        .height_in(0.0, 620.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let state = state.clone();
                    let close_hdr = close.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let close_row = close_hdr.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Mini Apps & Attachment Menu",
                                        Modifier::empty().weight(1.0),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let close = close_row.clone();
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || close.call(),
                                    );
                                },
                            );
                            if let Some(err) = state.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("attach-menu-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            } else if let Some(msg) = state.status_message.clone() {
                                Text(
                                    msg,
                                    Modifier::empty().test_tag("attach-menu-status"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    if state.loading_attach_menu {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(16.0, 16.0),
                                            palette.accent,
                                            2.0,
                                        );
                                    }
                                    PillButton(
                                        if state.loading_attach_menu {
                                            "Loading Mini Apps..."
                                        } else {
                                            "Refresh Attachment-Menu Bots"
                                        }
                                        .to_owned(),
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("attach-menu-refresh-btn"),
                                        move || vm.get().on_load_attach_menu(),
                                    );
                                },
                            );
                            if state.attach_menu_bots.is_empty() {
                                Text(
                                    "No attachment-menu Mini Apps loaded yet. Tap Refresh to sync bots available for your account.",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            } else {
                                for bot in &state.attach_menu_bots {
                                    let entry = bot.clone();
                                    let activity = if state.toggling_bot_id == Some(entry.bot_id) {
                                        ToggleActivity::Updating
                                    } else {
                                        ToggleActivity::Idle
                                    };
                                    key(entry.bot_id, move || {
                                        AttachMenuBotRow(
                                            entry.clone(),
                                            active_chat,
                                            activity,
                                            vm,
                                            palette,
                                        );
                                    });
                                }
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn AttachMenuBotRow(
    bot: AttachMenuBotEntry,
    active_chat: Option<ChatId>,
    activity: ToggleActivity,
    vm: Handle<MiniAppsViewModel>,
    palette: CrangramPalette,
) {
    let toggling = activity == ToggleActivity::Updating;
    let bot_id = bot.bot_id;
    let launch_chat = active_chat.unwrap_or(ChatId::User(bot_id));
    let compatible = bot.supports_chat(launch_chat);
    let installed = !bot.inactive;
    let title = bot.short_name.clone();
    let subtitle = match &bot.username {
        Some(u) => format!("{} · @{u}", bot.display_name),
        None => bot.display_name.clone(),
    };
    let display_name = bot.display_name;
    let short_name = bot.short_name;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                title.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                subtitle.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
            let launch_bot_name = display_name.clone();
            let launch_title = short_name.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButtonEnabled(
                        if toggling {
                            "Updating..."
                        } else if installed {
                            "Remove from Menu"
                        } else {
                            "Add to Attach Menu"
                        }
                        .to_owned(),
                        if installed {
                            palette.danger_soft
                        } else {
                            palette.surface_elevated
                        },
                        if installed {
                            palette.danger_red
                        } else {
                            palette.accent_text
                        },
                        !toggling,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("attach-bot-toggle-{bot_id}")),
                        move || {
                            let action = if installed {
                                AttachMenuToggleAction::Remove
                            } else {
                                AttachMenuToggleAction::Install(WriteAccessConsent::Declined)
                            };
                            vm.get().on_toggle_attach_bot(bot_id, action);
                        },
                    );
                    let req_bot_name = launch_bot_name.clone();
                    let req_title = launch_title.clone();
                    PillButtonEnabled(
                        "Launch".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        compatible,
                        Modifier::empty().test_tag(format!("attach-bot-launch-{bot_id}")),
                        move || {
                            vm.get().on_prompt_launch(MiniAppLaunchRequest {
                                chat: launch_chat,
                                bot_id,
                                bot_name: req_bot_name.clone(),
                                title: req_title.clone(),
                                url: None,
                                start_param: None,
                                source: MiniAppLaunchSource::AttachMenu,
                            });
                        },
                    );
                },
            );
        },
    );
}
