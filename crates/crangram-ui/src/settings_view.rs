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
        Alignment, Box, BoxSpec, Column, ColumnSpec, ImeAction, KeyboardOptions, KeyboardType,
        LinearArrangement, Modifier, Point, Row, RowSpec, ScrollState, Text, TextFieldState,
        TextObfuscationMode, VerticalAlignment, composable, remember, rememberMutableStateOf,
        window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{BrandMark, IconButtonSpec, IconKind, VectorIconButton},
    look_picker::LookPicker,
    presentation::{AppMessages, GlassViewModel, SettingsViewData, SettingsViewModel},
    tab_lens::SegmentedChoice,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, ConfirmActionRow, ConnectionDot, CrangramVerticalScrollbar,
        FocusRef, InputFieldSpec, PillButton, SecureFieldSpec, StyledSecureField, StyledTextField,
        connection_label, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn SettingsDialog(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    glass_vm: Handle<GlassViewModel>,
    palette: CrangramPalette,
    on_dismiss: Callback,
    on_tune_glass: Callback,
) {
    let vm = viewModel((), move |scope| {
        SettingsViewModel::new(scope, services.get().as_ref())
    });
    let data = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let contacts_sync = vm.get().contacts_sync().collectAsStateWithLifecycle().get();
    let top_peers = vm.get().top_peers().collectAsStateWithLifecycle().get();
    let show_api_editor = rememberMutableStateOf(|| false);
    let show_profile_editor = rememberMutableStateOf(|| false);
    let show_extended_profile = rememberMutableStateOf(|| false);
    let show_two_step = rememberMutableStateOf(|| false);
    let show_passkeys = rememberMutableStateOf(|| false);
    let show_accounts = rememberMutableStateOf(|| false);
    let show_change_phone = rememberMutableStateOf(|| false);
    let show_delete_account = rememberMutableStateOf(|| false);
    let show_profile_media = rememberMutableStateOf(|| false);
    let reveal_api_id = rememberMutableStateOf(|| false);
    let show_sessions = rememberMutableStateOf(|| false);
    let show_translation = rememberMutableStateOf(|| false);
    let show_data_usage = rememberMutableStateOf(|| false);
    let show_proxy_diag = rememberMutableStateOf(|| false);
    let show_portability = rememberMutableStateOf(|| false);
    let show_appearance_prefs = rememberMutableStateOf(|| false);
    let show_localization = rememberMutableStateOf(|| false);
    let show_mini_apps = rememberMutableStateOf(|| false);
    let show_call_history = rememberMutableStateOf(|| false);
    let show_watch_companion = rememberMutableStateOf(|| false);
    let confirm_terminate_others = rememberMutableStateOf(|| false);
    let confirm_clear_cache = rememberMutableStateOf(|| false);
    let confirm_logout = rememberMutableStateOf(|| false);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    match vm.get().page().collectAsStateWithLifecycle().get() {
        crate::presentation::SettingsPage::Blocked => return blocked::BlockedDialog(vm, palette),
        crate::presentation::SettingsPage::Websites => {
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
    if show_extended_profile.get() {
        extended_profile::ExtendedProfileDialog(
            services,
            palette,
            Callback::new(move || show_extended_profile.set(false)),
        );
        return;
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
    if show_translation.get() {
        translation::TranslationSettingsSlot(
            services,
            palette,
            Callback::new(move || show_translation.set(false)),
        );
        return;
    }
    if show_data_usage.get() {
        data_usage::DataUsageDialog(
            services,
            palette,
            Callback::new(move || show_data_usage.set(false)),
        );
        return;
    }
    if show_proxy_diag.get() {
        proxy_diagnostics::ProxyDiagnosticsDialog(
            services,
            palette,
            Callback::new(move || show_proxy_diag.set(false)),
        );
        return;
    }
    if show_portability.get() {
        data_portability::DataPortabilityDialog(
            services,
            palette,
            Callback::new(move || show_portability.set(false)),
        );
        return;
    }
    if show_appearance_prefs.get() {
        appearance_prefs::AppearancePrefsDialog(
            services,
            palette,
            Callback::new(move || show_appearance_prefs.set(false)),
        );
        return;
    }
    if show_localization.get() {
        localization::LocalizationDialog(
            services,
            palette,
            Callback::new(move || show_localization.set(false)),
        );
        return;
    }
    if show_mini_apps.get() {
        let active_chat = services.get().telegram.active_chat().value();
        crate::mini_apps_ui::AttachMenuBotsDialog(
            services,
            active_chat,
            palette,
            Callback::new(move || show_mini_apps.set(false)),
        );
        return;
    }
    if show_call_history.get() {
        crate::call_history_dialog::CallHistoryDialog(
            services,
            palette,
            Callback::new(move || show_call_history.set(false)),
        );
        return;
    }
    if show_watch_companion.get() {
        crate::watch_companion_ui::WatchCompanionDialog(
            services,
            palette,
            Callback::new(move || show_watch_companion.set(false)),
        );
        return;
    }
    if show_two_step.get() {
        two_step::TwoStepDialog(
            services,
            palette,
            Callback::new(move || show_two_step.set(false)),
        );
        return;
    }
    if show_passkeys.get() {
        passkeys::PasskeysDialog(
            services,
            palette,
            Callback::new(move || show_passkeys.set(false)),
        );
        return;
    }
    if show_accounts.get() {
        accounts::AccountsDialog(
            services,
            palette,
            Callback::new(move || show_accounts.set(false)),
            Callback::new(move || {
                show_accounts.set(false);
                on_dismiss.call();
            }),
        );
        return;
    }
    if show_change_phone.get() {
        let current_phone = data.profile.as_ref().and_then(|p| p.phone.clone());
        account_lifecycle::ChangePhoneDialog(
            services,
            current_phone,
            palette,
            Callback::new(move || show_change_phone.set(false)),
        );
        return;
    }
    if show_delete_account.get() {
        account_lifecycle::DeleteAccountDialog(
            services,
            palette,
            Callback::new(move || show_delete_account.set(false)),
        );
        return;
    }
    if show_profile_media.get() {
        let initial_username = data.profile.as_ref().and_then(|p| p.username.clone());
        profile_media::ProfileMediaDialog(
            services,
            messages,
            initial_username,
            palette,
            Callback::new(move || show_profile_media.set(false)),
        );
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
        return;
    }
    let dismiss_bg = on_dismiss.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let info = data.clone();
            let contacts_sync_dialog = contacts_sync.clone();
            let top_peers_dialog = top_peers.clone();
            let close = on_dismiss.clone();
            let tune_glass = on_tune_glass.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("settings-sheet")
                        .width_in(0.0, 440.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let info_col = info.clone();
                    let contacts_sync_col = contacts_sync_dialog.clone();
                    let top_peers_col = top_peers_dialog.clone();
                    let close_col = close.clone();
                    let tune_glass = tune_glass.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            let info = info_col.clone();
                            let close = close_col.clone();
                            let close_hdr = close.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Settings",
                                        Modifier::empty(),
                                        text_style(18.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let c = close_hdr.clone();
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || c.call(),
                                    );
                                },
                            );
                            if let Some(profile) = info.profile.clone() {
                                let saved_uid = profile.user_id;
                                let close_saved = close.clone();
                                ProfileCard(profile.clone(), palette, move || {
                                    show_profile_editor.set(!show_profile_editor.get());
                                });
                                stars_balance::StarsBalanceRow(saved_uid, vm, palette);
                                account_limits::LimitsRow(saved_uid, profile.premium, vm, palette);
                                PillButton(
                                    "Quick replies".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-quick-replies"),
                                    move || vm.get().on_open_quick_replies(),
                                );
                                PillButton(
                                    "Business chat links".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-business-links"),
                                    move || vm.get().on_open_business_links(),
                                );
                                PillButton(
                                    "Connected business bots".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-business-bots"),
                                    move || vm.get().on_open_business_bots(),
                                );
                                PillButton(
                                    "Automatic replies".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-automatic-replies"),
                                    move || vm.get().on_open_business_replies(),
                                );
                                PillButton(
                                    "Business address".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-business-address"),
                                    move || vm.get().on_open_business_address(),
                                );
                                PillButton(
                                    "Business hours".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-business-hours"),
                                    move || vm.get().on_open_business_hours(),
                                );
                                PillButton(
                                    "Accounts".to_string(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-accounts"),
                                    move || show_accounts.set(true),
                                );
                                PillButton(
                                    "Saved Messages".to_string(),
                                    palette.accent_soft,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-saved-messages"),
                                    move || {
                                        vm.get().on_open_saved_messages(saved_uid);
                                        close_saved.call();
                                    },
                                );
                                if show_profile_editor.get() {
                                    ProfileEditorCard(profile.clone(), palette, vm, move || {
                                        show_profile_editor.set(false);
                                    });
                                }
                                PillButton(
                                    "Usernames & Profile Photos".to_string(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-profile-media"),
                                    move || show_profile_media.set(true),
                                );
                                StatusRowsCard(
                                    profile,
                                    &info,
                                    reveal_api_id,
                                    confirm_clear_cache,
                                    palette,
                                    vm,
                                );
                            }
                            crate::device_lock::LockSettings(palette);
                            if info.profile.is_some() {
                                PillButton(
                                    "Change phone number".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-change-phone"),
                                    move || show_change_phone.set(true),
                                );
                                PillButton(
                                    "Account inactivity".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-inactivity"),
                                    move || vm.get().on_open_inactivity(),
                                );
                            }
                            ThemeSelector(info.dark_theme_override, palette, vm);
                            LookPicker(vm, glass_vm, palette);
                            let tune = tune_glass.clone();
                            PillButton(
                                "Tune Glass".to_string(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-tune-glass"),
                                move || tune.call(),
                            );
                            PillButton(
                                "Appearance & Accessibility".to_string(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-appearance-prefs"),
                                move || show_appearance_prefs.set(true),
                            );
                            ActiveSessionsSection(
                                Arc::clone(&info.sessions),
                                info.sessions_loading,
                                show_sessions,
                                confirm_terminate_others,
                                palette,
                                vm,
                            );
                            PillButton(
                                "Two-Step Verification".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-two-step"),
                                move || show_two_step.set(true),
                            );
                            PillButton(
                                "Passkeys".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-passkeys"),
                                move || show_passkeys.set(true),
                            );
                            PillButton(
                                "Telegram Passport".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-passport"),
                                move || {
                                    services
                                        .get()
                                        .telegram
                                        .dispatch(crangram_client::ClientCommand::OpenPassport);
                                },
                            );
                            PillButton(
                                "Downloads".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-downloads"),
                                move || vm.get().on_open_downloads(),
                            );
                            PillButton(
                                "Storage usage".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-storage"),
                                move || vm.get().on_open_storage(),
                            );
                            PillButton(
                                "Blocked users".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-blocked"),
                                move || vm.get().on_open_blocked(),
                            );
                            PillButton(
                                "Connected websites".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-websites"),
                                move || vm.get().on_open_websites(),
                            );
                            PillButton(
                                "Extended Profile".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-extended-profile"),
                                move || show_extended_profile.set(true),
                            );
                            crate::history_cleanup_dialog::AutoDeleteDefaultsCard(
                                services, palette,
                            );
                            PillButton(
                                "Chat folders".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-folders"),
                                move || vm.get().on_open_folders(),
                            );
                            crate::contacts_manage_ui::ContactsSyncSettingsCard(
                                contacts_sync_col.clone(),
                                palette,
                                vm,
                            );
                            PillButton(
                                "Privacy & Security".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-privacy"),
                                move || vm.get().on_open_privacy(),
                            );
                            crate::top_peers_settings_card::TopPeersSettingsCard(
                                top_peers_col.clone(),
                                palette,
                                vm,
                            );
                            PillButton(
                                "Language & Translation".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-translation"),
                                move || show_translation.set(true),
                            );
                            PillButton(
                                "Data & Auto-Download".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-data-usage"),
                                move || show_data_usage.set(true),
                            );
                            PillButton(
                                "Proxy & Diagnostics".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-proxy-diagnostics"),
                                move || show_proxy_diag.set(true),
                            );
                            PillButton(
                                "Export & History Import".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-data-portability"),
                                move || show_portability.set(true),
                            );
                            PillButton(
                                "App Language & Region".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-localization"),
                                move || show_localization.set(true),
                            );
                            PillButton(
                                "Mini Apps & Attachment Menu".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-mini-apps"),
                                move || show_mini_apps.set(true),
                            );
                            PillButton(
                                "Recent Calls".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-call-history"),
                                move || show_call_history.set(true),
                            );
                            PillButton(
                                "Watch Companion".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-watch-companion"),
                                move || show_watch_companion.set(true),
                            );
                            let dismiss_bots = close.clone();
                            PillButton(
                                "Delegated Bots & Permissions".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-bot-management"),
                                move || {
                                    dismiss_bots.call();
                                    services.get().telegram.dispatch(
                                        crangram_client::ClientCommand::OpenBotManagement,
                                    );
                                },
                            );
                            let dismiss_keys = close.clone();
                            PillButton(
                                "Keyboard Shortcuts".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("settings-keyboard-shortcuts"),
                                move || {
                                    dismiss_keys.call();
                                    messages
                                        .get()
                                        .send(crate::presentation::AppEvent::ToggleShortcutHints);
                                },
                            );
                            notifications::NotificationDefaultsSection(services, messages, palette);
                            archive::ArchiveBehaviorSection(services, palette);
                            crate::reaction_picker::DefaultQuickReactionCard(vm, palette);
                            if show_api_editor.get() {
                                ApiReconfigCard(info.saved_api_id, palette, vm, move || {
                                    show_api_editor.set(false);
                                });
                            } else {
                                PillButton(
                                    "Reconfigure API Credentials".to_string(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().fill_max_width(),
                                    move || show_api_editor.set(true),
                                );
                            }
                            if confirm_logout.get() {
                                let close_out = close;
                                ConfirmActionRow(
                                    "Log out and clear session?",
                                    "Confirm Log Out",
                                    palette,
                                    move || {
                                        vm.get().on_log_out();
                                        confirm_logout.set(false);
                                        close_out.call();
                                    },
                                    move || confirm_logout.set(false),
                                );
                            } else {
                                PillButton(
                                    "Log Out".to_string(),
                                    palette.danger_red,
                                    palette.text_on_accent,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-logout"),
                                    move || confirm_logout.set(true),
                                );
                            }
                            if info.profile.is_some() {
                                PillButton(
                                    "Delete Account…".to_string(),
                                    palette.surface,
                                    palette.danger_red,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("settings-delete-account"),
                                    move || show_delete_account.set(true),
                                );
                            }
                            Row(
                                Modifier::empty()
                                    .fill_max_width()
                                    .padding_each(0.0, 4.0, 0.0, 0.0),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    BrandMark(22.0);
                                    Text(
                                        format!(
                                            "CranGram v{} · Pure Rust + Cranpose",
                                            env!("CARGO_PKG_VERSION")
                                        ),
                                        Modifier::empty(),
                                        text_style(11.5, FontWeight::MEDIUM, palette.text_muted),
                                    );
                                },
                            );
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
fn ProfileCard(
    profile: AccountProfile,
    palette: CrangramPalette,
    on_edit_toggle: impl Fn() + 'static,
) {
    let edit_cb = Rc::new(on_edit_toggle);
    let full_name = format!("{} {}", profile.first_name, profile.last_name)
        .trim()
        .to_string();
    let display_name = if full_name.is_empty() {
        "Telegram User".to_string()
    } else {
        full_name
    };
    let color_idx = (profile.user_id.unsigned_abs() % 8) as u8;
    let subtitle = profile
        .username
        .as_deref()
        .map(|u| format!("@{u}"))
        .or_else(|| profile.phone.clone())
        .unwrap_or_else(|| format!("ID {}", profile.user_id));
    Row(
        settings_card(palette),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(12.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Avatar(
                display_name.clone(),
                AvatarSpec {
                    color_index: color_idx,
                    size: 50.0,
                    online: true,
                    is_secret: false,
                    ring_color: palette.surface,
                    cache_key: Some(format!("avatar-self-{}", profile.user_id)),
                    image_bytes: profile.avatar_bytes.clone(),
                },
                palette,
            );
            let name_col = display_name.clone();
            let sub_col = subtitle.clone();
            let dc_label = format!("DC{} · {}", profile.dc_id, profile.environment);
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    Text(
                        name_col.clone(),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                    );
                    Text(
                        sub_col.clone(),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                    Text(
                        dc_label.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                },
            );
            let ec = Rc::clone(&edit_cb);
            VectorIconButton(
                IconKind::Edit,
                IconButtonSpec::round(palette.surface_elevated, palette.accent_text, 36.0),
                move || ec(),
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
        settings_card(palette),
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

fn settings_card(palette: CrangramPalette) -> Modifier {
    crate::glass::card(Modifier::empty().fill_max_width(), 16.0, palette).padding(12.0)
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
fn StatusRowsCard(
    profile: AccountProfile,
    info: &SettingsViewData,
    reveal_api_id: cranpose::MutableState<bool>,
    confirm_clear_cache: cranpose::MutableState<bool>,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
    let conn = info.connection.clone();
    let conn_lbl = connection_label(&conn);
    let dc_layer = format!("DC{} · Layer {}", info.active_dc_id, info.active_layer);
    let saved_api_id = info.saved_api_id;

    Column(
        settings_card(palette),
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
                options.iter().map(|(label, _)| *label).collect(),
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
    expanded: cranpose::MutableState<bool>,
    confirm_others: cranpose::MutableState<bool>,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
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
        settings_card(palette),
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
        settings_card(palette),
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
