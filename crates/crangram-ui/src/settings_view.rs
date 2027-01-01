// Settings dialog showing account profile, edit profile, connection info, theme, and API credentials.

mod account_lifecycle;
mod account_limits;
mod accounts;
mod app_icon_prefs;
pub(crate) mod appearance_prefs;
mod archive;
mod blocked;
mod business_address;
mod business_audience;
mod business_bots;
mod business_fields;
mod business_grant;
mod business_hours;
mod business_links;
mod business_replies;
mod data_portability;
mod data_usage;
mod downloads;
mod emoji_status;
mod extended_profile;
mod inactivity;
mod localization;
pub(crate) mod notifications;
mod offline_export_viewer;
mod overview;
mod passkeys;
mod power_night_prefs;
mod profile_media;
mod proxy_diagnostics;
mod reaction_alerts;
mod stars_balance;
mod stars_history;
mod storage_usage;
mod translation;
mod two_step;
mod websites;

use std::{rc::Rc, sync::Arc};

use crangram_client::model::{AccountProfile, ActiveSessionSummary};
use crangram_mtproto::Environment;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, CompositionLocalProvider, ImeAction,
        KeyboardOptions, KeyboardType, LinearArrangement, Modifier, MutableState, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, TextObfuscationMode, TextWithOptions,
        VerticalAlignment, composable, remember, rememberMutableStateOf, window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    bubble_avatar::BubbleAvatar,
    cover::{local_cover, rememberCover},
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{AppMessages, GlassViewModel, SettingsViewData, SettingsViewModel},
    row_group::group_part,
    tab_lens::SegmentedChoice,
    theme::{CrangramPalette, text_style},
    widgets::{
        AvatarSpec, Callback, ConfirmActionRow, ConnectionDot, FocusRef, InputFieldSpec,
        PillButton, SecureFieldSpec, StyledSecureField, StyledTextField, connection_label,
        single_line_options,
    },
};

/// A page that Settings opens over itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SubPage {
    Accounts,
    AppLanguage,
    Appearance,
    Calls,
    ChangePhone,
    DataUsage,
    DeleteAccount,
    ExtendedProfile,
    MiniApps,
    Passkeys,
    Portability,
    ProfileMedia,
    Proxy,
    Translation,
    TwoStep,
    Watch,
}

impl SubPage {
    fn initial(link: crangram_client::SettingsLink) -> Option<Self> {
        use crangram_client::SettingsLink as Link;
        Some(match link {
            Link::Language => Self::AppLanguage,
            Link::Appearance => Self::Appearance,
            Link::Calls => Self::Calls,
            Link::Usage => Self::DataUsage,
            Link::Translation => Self::Translation,
            Link::Proxy => Self::Proxy,
            Link::Password => Self::TwoStep,
            Link::Passkeys => Self::Passkeys,
            Link::Profile => Self::ExtendedProfile,
            Link::ProfileMedia => Self::ProfileMedia,
            Link::Accounts => Self::Accounts,
            _ => return None,
        })
    }
}

/// What the parts of Settings share.
#[derive(Clone, Copy, PartialEq)]
struct SettingsContext {
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    vm: Handle<SettingsViewModel>,
    glass_vm: Handle<GlassViewModel>,
    page: MutableState<Option<SubPage>>,
    palette: CrangramPalette,
}

impl SettingsContext {
    fn open(self, page: SubPage) {
        self.page.set(Some(page));
    }
}

#[composable]
pub(crate) fn SettingsDialog(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    glass_vm: Handle<GlassViewModel>,
    palette: CrangramPalette,
    start: crangram_client::SettingsLink,
    on_dismiss: Callback,
    on_tune_glass: Callback,
) {
    let vm = viewModel((), move |scope| {
        let vm = SettingsViewModel::new(scope, services.get().as_ref());
        vm.on_open_link(start);
        vm
    });
    let page = rememberMutableStateOf(move || SubPage::initial(start));
    let ctx = SettingsContext {
        services,
        messages,
        vm,
        glass_vm,
        page,
        palette,
    };
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    // A page of the settings opens over the overview, and a swipe uncovers it.
    let cover = rememberCover();
    let (dismiss_bg, on_close) = (on_dismiss.clone(), on_dismiss.clone());
    crate::glass::GlassDialog(
        DialogSpec::default().with_window_insets(false),
        move |_| dismiss_bg.call(),
        move || {
            let close = on_close.clone();
            let tune_glass = on_tune_glass.clone();
            Box(
                cover.hides(Modifier::empty().fill_max_size()),
                BoxSpec::new(),
                move || {
                    let close = close.clone();
                    let tune_glass = tune_glass.clone();
                    crate::app::AppPage(palette, move || {
                        let close = close.clone();
                        let tune_glass = tune_glass.clone();
                        overview::SettingsOverview(ctx, scroll, close, tune_glass);
                    });
                },
            );
        },
    );
    CompositionLocalProvider([local_cover().provides(Some(cover))], move || {
        SettingsPages(ctx, on_dismiss.clone());
    });
}

/// The page that is open over the overview.
#[composable]
fn SettingsPages(ctx: SettingsContext, on_dismiss: Callback) {
    let SettingsContext {
        services,
        vm,
        page,
        palette,
        ..
    } = ctx;
    match vm.get().page().collectAsStateWithLifecycle().get() {
        crate::presentation::SettingsPage::Section(section) => {
            AccountPage(
                section.title(),
                "settings-section-back",
                vm,
                palette,
                move || {
                    overview::LinkedSection(ctx, section);
                },
            );
            if let Some(open) = page.get() {
                SubPageDialog(open, ctx, on_dismiss);
            }
            return;
        }
        crate::presentation::SettingsPage::Blocked => return blocked::BlockedDialog(vm, palette),
        crate::presentation::SettingsPage::Websites => {
            let data = vm.get().ui_state().collectAsStateWithLifecycle().get();
            return websites::WebsitesDialog(data.websites, vm, palette);
        }
        crate::presentation::SettingsPage::BusinessHours => {
            return business_hours::BusinessHoursPage(vm, palette);
        }
        crate::presentation::SettingsPage::BusinessAddress => {
            return business_address::BusinessAddressPage(vm, palette);
        }
        crate::presentation::SettingsPage::BusinessReplies => {
            return business_replies::BusinessRepliesPage(vm, palette);
        }
        crate::presentation::SettingsPage::QuickReplies => {
            return AccountPage(
                "Quick replies",
                "quick-replies-back",
                vm,
                palette,
                move || {
                    let picker =
                        viewModel("quick-replies", move |scope| vm.get().quick_replies(scope));
                    crate::quick_replies::QuickRepliesPanel(picker, palette);
                },
            );
        }
        crate::presentation::SettingsPage::BusinessBots => {
            return business_bots::BusinessBotsPage(vm, palette);
        }
        crate::presentation::SettingsPage::BusinessLinks => {
            return business_links::BusinessLinksPage(vm, palette);
        }
        crate::presentation::SettingsPage::StarsSubscriptions => {
            return stars_history::SubscriptionsDialog(vm, palette);
        }
        crate::presentation::SettingsPage::StarsHistory => {
            return stars_history::StarsHistoryDialog(vm, palette);
        }
        crate::presentation::SettingsPage::Downloads => {
            return downloads::DownloadsDialog(vm, palette);
        }
        crate::presentation::SettingsPage::Storage => {
            return storage_usage::StorageDialog(vm, palette);
        }
        crate::presentation::SettingsPage::Overview => {}
    }
    if vm
        .get()
        .showing_folders()
        .collectAsStateWithLifecycle()
        .get()
    {
        crate::folder_editor_dialog::FolderEditorDialog(vm, palette);
        return;
    }
    let editor = vm
        .get()
        .inactivity_editor()
        .collectAsStateWithLifecycle()
        .get();
    if editor != crate::presentation::InactivityEditor::Closed {
        inactivity::InactivityDialog(vm, editor, palette);
        return;
    }
    if vm
        .get()
        .showing_privacy()
        .collectAsStateWithLifecycle()
        .get()
    {
        crate::privacy_dialog::PrivacyDialog(vm, palette);
        return;
    }
    if let Some(open) = page.get() {
        SubPageDialog(open, ctx, on_dismiss);
        return;
    }
    let notify_vm = viewModel((), move |scope| {
        crate::presentation::NotifySettingsViewModel::new(scope, services.get().telegram.clone())
    });
    let notify_peer_open = notify_vm
        .get()
        .state()
        .collectAsStateWithLifecycle()
        .read(|s| s.peer_target.is_some());
    let chat_info_open = services
        .get()
        .telegram
        .chat_info()
        .collectAsStateWithLifecycle()
        .read(Option::is_some);
    if notify_peer_open && !chat_info_open {
        crate::peer_notify_dialog::PeerNotifyDialog(notify_vm, palette);
    }
}

#[composable]
fn SubPageDialog(open: SubPage, ctx: SettingsContext, on_dismiss: Callback) {
    let SettingsContext {
        services,
        messages,
        vm,
        page,
        palette,
        ..
    } = ctx;
    let back = Callback::new(move || page.set(None));
    let profile = move || {
        let data = vm.get().ui_state().collectAsStateWithLifecycle().get();
        data.profile
    };
    match open {
        SubPage::ExtendedProfile => {
            extended_profile::ExtendedProfileDialog(services, palette, back);
        }
        SubPage::Translation => translation::TranslationSettingsSlot(services, palette, back),
        SubPage::DataUsage => data_usage::DataUsageDialog(services, palette, back),
        SubPage::Proxy => proxy_diagnostics::ProxyDiagnosticsDialog(services, palette, back),
        SubPage::Portability => data_portability::DataPortabilityDialog(services, palette, back),
        SubPage::Appearance => appearance_prefs::AppearancePrefsDialog(services, palette, back),
        SubPage::AppLanguage => localization::LocalizationDialog(services, palette, back),
        SubPage::MiniApps => {
            let active_chat = services.get().telegram.active_chat().value();
            crate::mini_apps_ui::AttachMenuBotsDialog(services, active_chat, palette, back);
        }
        SubPage::Calls => crate::call_history_dialog::CallHistoryDialog(services, palette, back),
        SubPage::Watch => crate::watch_companion_ui::WatchCompanionDialog(services, palette, back),
        SubPage::TwoStep => two_step::TwoStepDialog(services, palette, back),
        SubPage::Passkeys => passkeys::PasskeysDialog(services, palette, back),
        SubPage::Accounts => accounts::AccountsDialog(
            services,
            palette,
            back,
            Callback::new(move || {
                page.set(None);
                on_dismiss.call();
            }),
        ),
        SubPage::ChangePhone => account_lifecycle::ChangePhoneDialog(
            services,
            profile().and_then(|known| known.phone),
            palette,
            back,
        ),
        SubPage::DeleteAccount => {
            account_lifecycle::DeleteAccountDialog(services, palette, back);
        }
        SubPage::ProfileMedia => profile_media::ProfileMediaDialog(
            services,
            messages,
            profile().and_then(|known| known.username),
            palette,
            back,
        ),
    }
}

// The name over the groups, as at the top of a profile.
#[composable]
fn ProfileHeading(profile: AccountProfile, palette: CrangramPalette, on_edit: impl Fn() + 'static) {
    const PHOTO: f32 = 76.0;
    let edit = Callback::new(on_edit);
    let full_name = format!("{} {}", profile.first_name, profile.last_name)
        .trim()
        .to_string();
    let display_name = if full_name.is_empty() {
        "Telegram User".to_string()
    } else {
        full_name
    };
    let subtitle = profile
        .username
        .as_deref()
        .map(|u| format!("@{u}"))
        .or_else(|| profile.phone.clone())
        .unwrap_or_else(|| format!("ID {}", profile.user_id));
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(6.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(14.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            BubbleAvatar(
                display_name.clone(),
                AvatarSpec {
                    color_index: (profile.user_id.unsigned_abs() % 8) as u8,
                    size: PHOTO,
                    online: false,
                    is_secret: false,
                    ring_color: palette.surface,
                    cache_key: Some(format!("avatar-self-{}", profile.user_id)),
                    image_bytes: profile.avatar_bytes.clone(),
                },
                palette,
            );
            let (name, detail) = (display_name.clone(), subtitle.clone());
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    TextWithOptions(
                        name.clone(),
                        Modifier::empty(),
                        text_style(23.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        detail.clone(),
                        Modifier::empty(),
                        text_style(15.0, FontWeight::NORMAL, palette.text_primary),
                        single_line_options(),
                    );
                },
            );
            let edit = edit.clone();
            Box(
                Modifier::empty()
                    .height(44.0)
                    .test_tag("settings-edit-profile")
                    .clickable(move |_: Point| edit.call())
                    .padding_symmetric(8.0, 0.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        "Edit",
                        Modifier::empty(),
                        text_style(17.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
        },
    );
}

#[composable]
fn ProfileEditorCard(
    profile: AccountProfile,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
    on_done: impl Fn() + 'static,
) {
    let first_state = remember(|| TextFieldState::new(profile.first_name.clone())).with(|s| *s);
    let last_state = remember(|| TextFieldState::new(profile.last_name.clone())).with(|s| *s);
    let about_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let error_msg = rememberMutableStateOf(|| None::<String>);
    let last_focus = remember(FocusRef::new).with(Clone::clone);
    let about_focus = remember(FocusRef::new).with(Clone::clone);
    let done = Rc::new(on_done);

    let done_save = Rc::clone(&done);
    let submit = Callback::new(move || {
        let first_name = first_state.text().trim().to_string();
        if first_name.is_empty() {
            error_msg.set(Some("First name cannot be empty.".to_string()));
            return;
        }
        error_msg.set(None);
        vm.get().on_update_profile(
            first_name,
            last_state.text().trim().to_string(),
            about_state.text().trim().to_string(),
        );
        done_save();
    });

    let lf_next = last_focus.clone();
    let focus_last = Callback::new(move || {
        lf_next.request_focus();
    });
    let af_next = about_focus.clone();
    let focus_about = Callback::new(move || {
        af_next.request_focus();
    });

    Column(
        group_part(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Edit Profile",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            StyledTextField(
                first_state,
                InputFieldSpec::single_line("First name")
                    .with_ime_action(ImeAction::Next)
                    .with_submit(focus_last.clone()),
                Modifier::empty().fill_max_width(),
                palette,
            );
            StyledTextField(
                last_state,
                InputFieldSpec::single_line("Last name (optional)")
                    .with_focus(last_focus.clone())
                    .with_ime_action(ImeAction::Next)
                    .with_submit(focus_about.clone()),
                Modifier::empty().fill_max_width(),
                palette,
            );
            StyledTextField(
                about_state,
                InputFieldSpec::single_line("Bio / About (optional)")
                    .with_focus(about_focus.clone())
                    .with_ime_action(ImeAction::Done)
                    .with_submit(submit.clone()),
                Modifier::empty().fill_max_width(),
                palette,
            );
            if let Some(err) = error_msg.get() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let s_btn = submit.clone();
            let c_btn = Rc::clone(&done);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let s_click = s_btn.clone();
                    PillButton(
                        "Save Profile".to_string(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0),
                        move || s_click.call(),
                    );
                    let c_click = Rc::clone(&c_btn);
                    PillButton(
                        "Cancel".to_string(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty().weight(1.0),
                        move || c_click(),
                    );
                },
            );
        },
    );
}

#[composable]
fn NotificationAccess(delivery: String, palette: CrangramPalette) {
    let notifier = cranpose_services::local_notifier().current();
    let requested = rememberMutableStateOf(|| false);
    if cranpose_services::rememberNotificationsAllowed().get() {
        StatRow("Notifications", delivery, palette);
    } else if notifier.supported() {
        PillButton(
            "Allow notifications".to_string(),
            palette.accent_soft,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("settings-allow-notifications"),
            move || {
                requested.set(true);
                notifier.request_permission();
            },
        );
        if requested.get() {
            Text(
                "You can also enable notifications in system settings.",
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
        }
    } else {
        StatRow("Notifications", "Unavailable".to_string(), palette);
    }
}

#[composable]
fn StatusRows(
    profile: AccountProfile,
    info: &SettingsViewData,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
    let reveal_api_id = rememberMutableStateOf(|| false);
    let confirm_clear_cache = rememberMutableStateOf(|| false);
    let conn = info.connection.clone();
    let conn_lbl = connection_label(&conn);
    let dc_layer = format!("DC{} · Layer {}", info.active_dc_id, info.active_layer);
    let saved_api_id = info.saved_api_id;

    Column(
        group_part(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let c = conn.clone();
            let dc_row = dc_layer.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Connection",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    let c_inner = c.clone();
                    let dc = dc_row.clone();
                    Row(
                        Modifier::empty(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            ConnectionDot(c_inner.clone(), palette);
                            Text(
                                format!("{conn_lbl} · {dc}"),
                                Modifier::empty(),
                                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                        },
                    );
                },
            );
            if let Some(api_id) = saved_api_id {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            "API ID",
                            Modifier::empty(),
                            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                        Row(
                            Modifier::empty(),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                Text(
                                    if reveal_api_id.get() {
                                        api_id.to_string()
                                    } else {
                                        "•••••••".to_string()
                                    },
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                );
                                VectorIconButton(
                                    if reveal_api_id.get() {
                                        IconKind::EyeOff
                                    } else {
                                        IconKind::Eye
                                    },
                                    IconButtonSpec::compact(
                                        palette.surface_elevated,
                                        palette.text_secondary,
                                        28.0,
                                    ),
                                    move || reveal_api_id.set(!reveal_api_id.get()),
                                );
                            },
                        );
                    },
                );
            }
            NotificationAccess(profile.push_status.clone(), palette);
            StatRow(
                "Active Secret Chats",
                profile.secret_chat_count.to_string(),
                palette,
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        format!("Cached files: {}", profile.cached_blobs),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    PillButton(
                        "Clear Cache".to_string(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty().test_tag("settings-clear-cache"),
                        move || confirm_clear_cache.set(true),
                    );
                },
            );
            crate::widgets::ConfirmActionDialog(
                confirm_clear_cache,
                "cache-clear",
                "Clear cached media? Unsent attachments will stay on this device.",
                "Confirm Clear",
                palette,
                move || vm.get().on_clear_cache(),
            );
        },
    );
}

#[composable]
fn StatRow(label: &'static str, value: String, palette: CrangramPalette) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpaceBetween),
        move || {
            Text(
                label,
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            Text(
                value.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
        },
    );
}

#[composable]
fn ThemeSelector(current: Option<bool>, palette: CrangramPalette, vm: Handle<SettingsViewModel>) {
    let options: [(&'static str, Option<bool>); 3] = [
        ("System", None),
        ("Dark", Some(true)),
        ("Light", Some(false)),
    ];
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Theme",
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            SegmentedChoice(
                options.iter().map(|(label, _)| (*label).into()).collect(),
                options.iter().position(|(_, value)| *value == current),
                palette,
                move |at| vm.get().on_set_theme(options[at].1),
            );
        },
    );
}

#[composable]
fn ActiveSessionsSection(
    sessions: Arc<[ActiveSessionSummary]>,
    loading: bool,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
    expanded: MutableState<bool>,
) {
    let confirm_others = rememberMutableStateOf(|| false);
    let is_open = expanded.get();
    let selected = rememberMutableStateOf(|| None::<i64>);
    let qr_scanner_open = rememberMutableStateOf(|| false);
    if is_open && qr_scanner_open.get() {
        crate::qr_login_scanner_dialog::QrLoginScannerDialog(
            palette,
            vm,
            Callback::new(move || qr_scanner_open.set(false)),
        );
    }
    if is_open
        && let Some(hash) = selected.get()
        && let Some(device) = sessions.iter().find(|s| !s.current && s.hash == hash)
    {
        crate::device_dialog::DeviceDialog(device.clone(), loading, vm, palette, move || {
            selected.set(None);
        });
    }
    let other_count = sessions.iter().filter(|s| !s.current).count();
    Column(
        group_part(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let list = Arc::clone(&sessions);
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .clickable(move |_: Point| {
                        let next = !expanded.get_non_reactive();
                        expanded.set(next);
                        if next {
                            vm.get().on_load_sessions();
                        }
                    })
                    .test_tag("settings-sessions-toggle"),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        if list.is_empty() {
                            "Active Sessions (Devices)".to_string()
                        } else {
                            format!("Active Sessions ({})", list.len())
                        },
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        if is_open { "Hide" } else { "Manage" },
                        Modifier::empty(),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
            if !is_open {
                return;
            }
            PillButton(
                "Link Desktop Device (Scan QR)".to_string(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-link-device-qr-btn"),
                move || qr_scanner_open.set(true),
            );
            if loading {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            "Loading active sessions…",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    },
                );
            } else if sessions.is_empty() {
                Text(
                    "No active sessions reported yet.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                for session in sessions.iter().cloned() {
                    let hash = session.hash;
                    let is_current = session.current;
                    let unconfirmed = session.unconfirmed;
                    let title = if session.device_model.is_empty() {
                        session.app_name.clone()
                    } else {
                        format!("{} · {}", session.device_model, session.app_name)
                    };
                    let detail = format!(
                        "{} {} · {} ({})",
                        session.platform, session.app_version, session.country, session.ip
                    );
                    Row(
                        crate::glass::panel(
                            Modifier::empty().fill_max_width(),
                            10.0,
                            palette.sidebar_bg,
                        )
                        .padding_symmetric(10.0, 8.0),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let t = title.clone();
                            let d = detail.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                move || {
                                    Text(
                                        t.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.5,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_primary,
                                        ),
                                    );
                                    Text(
                                        d.clone(),
                                        Modifier::empty(),
                                        text_style(11.0, FontWeight::NORMAL, palette.text_muted),
                                    );
                                },
                            );
                            if is_current {
                                Text(
                                    "Current",
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::BOLD, palette.secret_text),
                                );
                            } else {
                                PillButton(
                                    if unconfirmed { "Review" } else { "Manage" }.to_string(),
                                    if unconfirmed {
                                        palette.accent
                                    } else {
                                        palette.surface
                                    },
                                    if unconfirmed {
                                        palette.text_on_accent
                                    } else {
                                        palette.accent_text
                                    },
                                    Modifier::empty()
                                        .test_tag(format!("session-manage-{hash}"))
                                        .content_description(format!("Manage {title}")),
                                    move || selected.set(Some(hash)),
                                );
                            }
                        },
                    );
                }
                if other_count > 0 {
                    if confirm_others.get() {
                        ConfirmActionRow(
                            "Terminate all other devices?",
                            "Confirm Terminate All",
                            palette,
                            move || {
                                vm.get().on_terminate_other_sessions();
                                confirm_others.set(false);
                            },
                            move || confirm_others.set(false),
                        );
                    } else {
                        PillButton(
                            "Terminate All Other Sessions".to_string(),
                            palette.danger_soft,
                            palette.danger_red,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("settings-terminate-others"),
                            move || confirm_others.set(true),
                        );
                    }
                }
            }
        },
    );
}

#[composable]
fn ApiReconfigCard(
    saved_api_id: Option<i32>,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
    on_done: impl Fn() + 'static,
) {
    let id_state = remember(|| {
        TextFieldState::new(saved_api_id.map_or_else(String::new, |id| id.to_string()))
    })
    .with(|s| *s);
    let hash_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let reveal_hash = rememberMutableStateOf(|| false);
    let env_state = rememberMutableStateOf(|| Environment::Production);
    let error_msg = rememberMutableStateOf(|| None::<String>);
    let hash_focus = remember(FocusRef::new).with(Clone::clone);
    let done = Rc::new(on_done);

    let f_save = Rc::clone(&done);
    let submit = Callback::new(move || {
        let hash = hash_state.text().trim().to_string();
        let Ok(api_id) = id_state.text().trim().parse::<i32>() else {
            error_msg.set(Some("Enter a valid numeric API ID.".to_string()));
            return;
        };
        if api_id <= 0 || hash.len() < 16 {
            error_msg.set(Some(
                "Positive API ID and full API Hash required.".to_string(),
            ));
            return;
        }
        error_msg.set(None);
        vm.get()
            .on_save_api_credentials(api_id, hash, env_state.get());
        f_save();
    });

    let hf_next = hash_focus.clone();
    let focus_hash = Callback::new(move || {
        hf_next.request_focus();
    });

    Column(
        group_part(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            StyledTextField(
                id_state,
                InputFieldSpec::single_line("API ID")
                    .with_keyboard(KeyboardOptions {
                        keyboard_type: KeyboardType::Number,
                        ime_action: ImeAction::Next,
                        auto_correct: false,
                        ..KeyboardOptions::default()
                    })
                    .with_submit(focus_hash.clone()),
                Modifier::empty().fill_max_width(),
                palette,
            );
            let submit_hash = submit.clone();
            let hf = hash_focus.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledSecureField(
                        hash_state,
                        SecureFieldSpec::new(
                            "New API Hash",
                            if reveal_hash.get() {
                                TextObfuscationMode::Visible
                            } else {
                                TextObfuscationMode::Hidden
                            },
                        )
                        .with_focus(hf.clone())
                        .with_submit(submit_hash.clone()),
                        Modifier::empty().weight(1.0),
                        palette,
                    );
                    VectorIconButton(
                        if reveal_hash.get() {
                            IconKind::EyeOff
                        } else {
                            IconKind::Eye
                        },
                        IconButtonSpec::round(
                            palette.surface_elevated,
                            palette.text_secondary,
                            40.0,
                        ),
                        move || reveal_hash.set(!reveal_hash.get()),
                    );
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let prod = env_state.get() == Environment::Production;
                    PillButton(
                        "Prod".to_string(),
                        if prod {
                            palette.accent
                        } else {
                            palette.surface_elevated
                        },
                        if prod {
                            palette.text_on_accent
                        } else {
                            palette.text_secondary
                        },
                        Modifier::empty().weight(1.0),
                        move || env_state.set(Environment::Production),
                    );
                    PillButton(
                        "Test".to_string(),
                        if !prod {
                            palette.warning_amber
                        } else {
                            palette.surface_elevated
                        },
                        if !prod {
                            palette.text_on_accent
                        } else {
                            palette.text_secondary
                        },
                        Modifier::empty().weight(1.0),
                        move || env_state.set(Environment::Test),
                    );
                },
            );
            if let Some(err) = error_msg.get() {
                Text(
                    err,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let s_click = submit.clone();
            let fin2 = Rc::clone(&done);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let sc = s_click.clone();
                    PillButton(
                        "Save".to_string(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0),
                        move || sc.call(),
                    );
                    let f_cancel = Rc::clone(&fin2);
                    PillButton(
                        "Cancel".to_string(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty().weight(1.0),
                        move || f_cancel(),
                    );
                },
            );
        },
    );
}

#[composable]
fn AccountPage(
    title: &'static str,
    back_tag: &'static str,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
    content: impl Fn() + Clone + 'static,
) {
    cranpose_coroflow::ViewModelStoreOwner(move || {
        let content = content.clone();
        crate::glass::GlassDialog(
            DialogSpec::default().with_window_insets(false),
            move |_| vm.get().on_overview(),
            move || {
                let content = content.clone();
                let insets = window_insets().safe_area;
                crate::app::AppPage(palette, move || {
                    let content = content.clone();
                    Column(
                        Modifier::empty()
                            .width_in(0.0, 600.0)
                            .fill_max_size()
                            .padding_each(
                                insets.left + 12.0,
                                insets.top + 8.0,
                                insets.right + 12.0,
                                insets.bottom + 8.0,
                            ),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            Row(
                                crate::glass::panel(
                                    Modifier::empty().fill_max_width(),
                                    28.0,
                                    palette.surface,
                                )
                                .padding_each(16.0, 6.0, 6.0, 6.0),
                                RowSpec::new()
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        title,
                                        Modifier::empty().weight(1.0),
                                        text_style(18.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    PillButton(
                                        "Back".into(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag(back_tag),
                                        move || vm.get().on_overview(),
                                    );
                                },
                            );
                            content();
                        },
                    );
                });
            },
        );
    });
}
