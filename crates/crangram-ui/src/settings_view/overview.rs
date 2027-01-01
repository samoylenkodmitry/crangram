//! The first page of Settings: groups of flat rows over the background.

use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::StateFlowCollect;

use super::{
    ActiveSessionsSection, ApiReconfigCard, ProfileEditorCard, ProfileHeading, SettingsContext,
    StatusRows, SubPage, ThemeSelector, account_limits, archive, notifications, stars_balance,
};
use crate::{
    header_blur::{HeaderVeil, HeaderWords},
    icons::{BrandMark, IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    line_icons::LineIcon,
    look_picker::LookPicker,
    presentation::SettingsViewData,
    row_group::{ActionRow, GroupPart, GroupRow, RowGroup, RowKind},
    theme::text_style,
    widgets::{Callback, ConfirmActionRow, CrangramVerticalScrollbar},
};

const EDGE: f32 = 12.0;
const BUTTON: f32 = 42.0;
const WIDEST: f32 = 600.0;

/// Shows every group of settings on a page of its own. `on_close` leaves Settings.
#[composable]
pub(super) fn SettingsOverview(
    ctx: SettingsContext,
    scroll: ScrollState,
    on_close: Callback,
    on_tune_glass: Callback,
) {
    let insets = window_insets().safe_area;
    let is_covered = derivedStateOf(move || scroll.value() > 4.0);
    let top = insets.top + BUTTON + 14.0;
    let groups_close = on_close.clone();
    Column(
        Modifier::empty()
            .width_in(0.0, WIDEST)
            .fill_max_width()
            .fill_max_height()
            .align(Alignment::TOP_CENTER)
            .test_tag("settings-sheet")
            .vertical_scroll(scroll, false)
            .padding_each(
                insets.left + EDGE,
                top,
                insets.right + EDGE,
                insets.bottom + 24.0,
            ),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let data = ctx.vm.get().ui_state().collectAsStateWithLifecycle().get();
            Groups(ctx, data, groups_close.clone(), on_tune_glass.clone());
        },
    );
    HeaderVeil(is_covered.get(), HeaderWords::title(insets.top));
    TitleBar(ctx, insets, on_close);
    CrangramVerticalScrollbar(
        scroll,
        ctx.palette,
        Modifier::empty()
            .align(Alignment::CENTER_END)
            .padding_each(0.0, top, 0.0, insets.bottom),
    );
}

#[composable]
fn TitleBar(ctx: SettingsContext, insets: EdgeInsets, on_close: Callback) {
    let palette = ctx.palette;
    Box(
        Modifier::empty()
            .width_in(0.0, WIDEST)
            .fill_max_width()
            .align(Alignment::TOP_CENTER)
            .padding_each(insets.left + EDGE, insets.top, insets.right + EDGE, 0.0)
            .height(BUTTON + 4.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let close = on_close.clone();
            Text(
                "Settings",
                Modifier::empty(),
                text_style(21.0, FontWeight::BOLD, palette.text_primary),
            );
            VectorIconButtonWithModifier(
                IconKind::Back,
                IconButtonSpec::round(palette.surface, palette.text_primary, BUTTON),
                Modifier::empty()
                    .align(Alignment::CENTER_START)
                    .test_tag("settings-close"),
                move || close.call(),
            );
        },
    );
}

// A row that opens `page`.
#[composable]
fn PageRow(
    ctx: SettingsContext,
    icon: IconKind,
    name: &'static str,
    tag: &'static str,
    page: SubPage,
) {
    ActionRow(GroupRow::new(icon, name, tag), ctx.palette, move || {
        ctx.open(page);
    });
}

#[composable]
pub(super) fn LinkedSection(ctx: SettingsContext, section: crangram_client::SettingsSection) {
    use crangram_client::SettingsSection as Section;
    let SettingsContext { vm, palette, .. } = ctx;
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    Column(
        Modifier::empty()
            .fill_max_width()
            .vertical_scroll(scroll, false),
        ColumnSpec::new(),
        move || {
            crate::row_group::RowGroupBody(palette, move || match section {
                Section::Notifications(category) => notifications::NotificationDefaultsSection(
                    ctx.services,
                    ctx.messages,
                    palette,
                    category,
                ),
                Section::Lock => crate::device_lock::LockSettings(palette),
                Section::AutoDelete => {
                    crate::history_cleanup_dialog::AutoDeleteDefaultsCard(ctx.services, palette)
                }
                Section::Business => BusinessRows(ctx),
                Section::Data => DataRows(ctx),
                Section::Devices => {
                    let data = vm.get().ui_state().collectAsStateWithLifecycle().get();
                    ActiveSessionsSection(
                        data.sessions,
                        data.sessions_loading,
                        palette,
                        vm,
                        rememberMutableStateOf(|| true),
                    );
                }
                Section::EditProfile => {
                    if let Some(profile) = vm
                        .get()
                        .ui_state()
                        .collectAsStateWithLifecycle()
                        .get()
                        .profile
                    {
                        ProfileEditorCard(profile, palette, vm, move || vm.get().on_overview());
                    }
                }
            });
        },
    );
}

#[composable]
fn Groups(
    ctx: SettingsContext,
    data: SettingsViewData,
    on_close: Callback,
    on_tune_glass: Callback,
) {
    let palette = ctx.palette;
    if let Some(profile) = data.profile.clone() {
        let editing = rememberMutableStateOf(|| false);
        ProfileHeading(profile.clone(), palette, move || {
            editing.set(!editing.get_non_reactive());
        });
        let vm = ctx.vm;
        let close = on_close.clone();
        RowGroup("Account", palette, move || {
            if editing.get() {
                ProfileEditorCard(profile.clone(), palette, vm, move || editing.set(false));
            }
            AccountRows(ctx, profile.user_id, profile.premium, close.clone());
        });
    }
    let (has_account, sessions, loading) = (
        data.profile.is_some(),
        std::sync::Arc::clone(&data.sessions),
        data.sessions_loading,
    );
    RowGroup("Chats", palette, move || ChatRows(ctx));
    let theme = data.dark_theme_override;
    RowGroup("Look", palette, move || {
        let tune = on_tune_glass.clone();
        GroupPart(move || {
            ThemeSelector(theme, palette, ctx.vm);
            LookPicker(ctx.vm, ctx.glass_vm, palette);
        });
        ActionRow(
            GroupRow::new(
                IconKind::Line(LineIcon::Sliders),
                "Tune Glass",
                "settings-tune-glass",
            ),
            palette,
            move || tune.call(),
        );
        PageRow(
            ctx,
            IconKind::Line(LineIcon::Palette),
            "Appearance & Accessibility",
            "settings-appearance-prefs",
            SubPage::Appearance,
        );
    });
    RowGroup("Notifications", palette, move || {
        notifications::NotificationDefaultsSection(
            ctx.services,
            ctx.messages,
            palette,
            crangram_client::NotifyCategory::Users,
        );
    });
    RowGroup("Privacy", palette, move || {
        PrivacyRows(ctx, has_account);
        ActiveSessionsSection(
            std::sync::Arc::clone(&sessions),
            loading,
            palette,
            ctx.vm,
            rememberMutableStateOf(|| false),
        );
        crate::history_cleanup_dialog::AutoDeleteDefaultsCard(ctx.services, palette);
        crate::device_lock::LockSettings(palette);
    });
    RowGroup("Data and language", palette, move || DataRows(ctx));
    if has_account {
        RowGroup("Business", palette, move || BusinessRows(ctx));
    }
    let close = on_close.clone();
    RowGroup("Apps and devices", palette, move || {
        AppRows(ctx, close.clone());
    });
    let status = data.clone();
    RowGroup("Connection", palette, move || {
        ConnectionRows(ctx, status.clone());
    });
    SessionEnd(ctx, has_account, on_close);
    About(ctx);
}

#[composable]
fn AccountRows(ctx: SettingsContext, user_id: i64, premium: bool, on_close: Callback) {
    let SettingsContext { vm, palette, .. } = ctx;
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Bookmark),
            "Saved Messages",
            "settings-saved-messages",
        ),
        palette,
        move || {
            vm.get().on_open_saved_messages(user_id);
            on_close.call();
        },
    );
    PageRow(
        ctx,
        IconKind::Line(LineIcon::People),
        "Accounts",
        "settings-accounts",
        SubPage::Accounts,
    );
    PageRow(
        ctx,
        IconKind::At,
        "Usernames & Profile Photos",
        "settings-profile-media",
        SubPage::ProfileMedia,
    );
    PageRow(
        ctx,
        IconKind::Line(LineIcon::Person),
        "Extended Profile",
        "settings-extended-profile",
        SubPage::ExtendedProfile,
    );
    PageRow(
        ctx,
        IconKind::Phone,
        "Change phone number",
        "settings-change-phone",
        SubPage::ChangePhone,
    );
    stars_balance::StarsBalanceRow(user_id, vm, palette);
    account_limits::LimitsRow(user_id, premium, vm, palette);
}

#[composable]
fn ChatRows(ctx: SettingsContext) {
    let SettingsContext {
        services,
        vm,
        palette,
        ..
    } = ctx;
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Folder),
            "Chat folders",
            "settings-folders",
        ),
        palette,
        move || vm.get().on_open_folders(),
    );
    PageRow(
        ctx,
        IconKind::Phone,
        "Recent Calls",
        "settings-call-history",
        SubPage::Calls,
    );
    crate::reaction_picker::DefaultQuickReactionCard(vm, palette);
    archive::ArchiveBehaviorSection(services, palette);
    let top_peers = vm.get().top_peers().collectAsStateWithLifecycle().get();
    crate::top_peers_settings_card::TopPeersSettingsCard(top_peers, palette, vm);
    let contacts = vm.get().contacts_sync().collectAsStateWithLifecycle().get();
    crate::contacts_manage_ui::ContactsSyncSettingsCard(contacts, palette, vm);
}

#[composable]
fn PrivacyRows(ctx: SettingsContext, has_account: bool) {
    let SettingsContext {
        services,
        vm,
        palette,
        ..
    } = ctx;
    ActionRow(
        GroupRow::new(IconKind::Shield, "Privacy & Security", "settings-privacy"),
        palette,
        move || vm.get().on_open_privacy(),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Person),
            "Blocked users",
            "settings-blocked",
        ),
        palette,
        move || vm.get().on_open_blocked(),
    );
    PageRow(
        ctx,
        IconKind::Line(LineIcon::Key),
        "Two-Step Verification",
        "settings-two-step",
        SubPage::TwoStep,
    );
    PageRow(
        ctx,
        IconKind::Passkey,
        "Passkeys",
        "settings-passkeys",
        SubPage::Passkeys,
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Clipboard),
            "Telegram Passport",
            "settings-passport",
        ),
        palette,
        move || {
            services
                .get()
                .telegram
                .dispatch(crangram_client::ClientCommand::OpenPassport);
        },
    );
    if has_account {
        ActionRow(
            GroupRow::new(
                IconKind::Line(LineIcon::Key),
                "Age verification",
                "settings-age-check",
            ),
            palette,
            move || {
                services
                    .get()
                    .telegram
                    .dispatch(crangram_client::ClientCommand::CheckAgePolicy);
            },
        );
    }
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Globe),
            "Connected websites",
            "settings-websites",
        ),
        palette,
        move || vm.get().on_open_websites(),
    );
    if has_account {
        ActionRow(
            GroupRow::new(IconKind::Clock, "Account inactivity", "settings-inactivity"),
            palette,
            move || vm.get().on_open_inactivity(),
        );
    }
}

#[composable]
fn DataRows(ctx: SettingsContext) {
    let SettingsContext { vm, palette, .. } = ctx;
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Disk),
            "Storage usage",
            "settings-storage",
        ),
        palette,
        move || vm.get().on_open_storage(),
    );
    ActionRow(
        GroupRow::new(IconKind::Download, "Downloads", "settings-downloads"),
        palette,
        move || vm.get().on_open_downloads(),
    );
    PageRow(
        ctx,
        IconKind::Stats,
        "Data & Auto-Download",
        "settings-data-usage",
        SubPage::DataUsage,
    );
    PageRow(
        ctx,
        IconKind::Line(LineIcon::Network),
        "Proxy & Diagnostics",
        "settings-proxy-diagnostics",
        SubPage::Proxy,
    );
    PageRow(
        ctx,
        IconKind::Share,
        "Export & History Import",
        "settings-data-portability",
        SubPage::Portability,
    );
    PageRow(
        ctx,
        IconKind::Line(LineIcon::Globe),
        "App Language & Region",
        "settings-localization",
        SubPage::AppLanguage,
    );
    PageRow(
        ctx,
        IconKind::Line(LineIcon::TwoBubbles),
        "Language & Translation",
        "settings-translation",
        SubPage::Translation,
    );
}

#[composable]
fn BusinessRows(ctx: SettingsContext) {
    let SettingsContext { vm, palette, .. } = ctx;
    ActionRow(
        GroupRow::new(IconKind::Reply, "Quick replies", "settings-quick-replies"),
        palette,
        move || vm.get().on_open_quick_replies(),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::BubbleDots),
            "Automatic replies",
            "settings-automatic-replies",
        ),
        palette,
        move || vm.get().on_open_business_replies(),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Link),
            "Business chat links",
            "settings-business-links",
        ),
        palette,
        move || vm.get().on_open_business_links(),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Robot),
            "Connected business bots",
            "settings-business-bots",
        ),
        palette,
        move || vm.get().on_open_business_bots(),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Location,
            "Business address",
            "settings-business-address",
        ),
        palette,
        move || vm.get().on_open_business_address(),
    );
    ActionRow(
        GroupRow::new(IconKind::Clock, "Business hours", "settings-business-hours"),
        palette,
        move || vm.get().on_open_business_hours(),
    );
}

#[composable]
fn AppRows(ctx: SettingsContext, on_close: Callback) {
    let SettingsContext {
        services,
        messages,
        palette,
        ..
    } = ctx;
    PageRow(
        ctx,
        IconKind::Attach,
        "Mini Apps & Attachment Menu",
        "settings-mini-apps",
        SubPage::MiniApps,
    );
    PageRow(
        ctx,
        IconKind::Line(LineIcon::Watch),
        "Watch Companion",
        "settings-watch-companion",
        SubPage::Watch,
    );
    let close = on_close.clone();
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Robot),
            "Delegated Bots & Permissions",
            "settings-bot-management",
        ),
        palette,
        move || {
            close.call();
            services
                .get()
                .telegram
                .dispatch(crangram_client::ClientCommand::OpenBotManagement);
        },
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Keyboard),
            "Keyboard Shortcuts",
            "settings-keyboard-shortcuts",
        ),
        palette,
        move || {
            on_close.call();
            messages
                .get()
                .send(crate::presentation::AppEvent::ToggleShortcutHints);
        },
    );
}

#[composable]
fn ConnectionRows(ctx: SettingsContext, data: SettingsViewData) {
    let SettingsContext { vm, palette, .. } = ctx;
    let editing = rememberMutableStateOf(|| false);
    if let Some(profile) = data.profile.clone() {
        StatusRows(profile, &data, palette, vm);
    }
    if editing.get() {
        ApiReconfigCard(data.saved_api_id, palette, vm, move || editing.set(false));
    } else {
        ActionRow(
            GroupRow::new(
                IconKind::Gear,
                "Reconfigure API Credentials",
                "settings-api-credentials",
            ),
            palette,
            move || editing.set(true),
        );
    }
}

#[composable]
fn SessionEnd(ctx: SettingsContext, has_account: bool, on_close: Callback) {
    let SettingsContext { vm, palette, .. } = ctx;
    let confirming = rememberMutableStateOf(|| false);
    RowGroup("Session", palette, move || {
        if confirming.get() {
            let close = on_close.clone();
            GroupPart(move || {
                let close = close.clone();
                ConfirmActionRow(
                    "Log out and clear session?",
                    "Confirm Log Out",
                    palette,
                    move || {
                        vm.get().on_log_out();
                        confirming.set(false);
                        close.call();
                    },
                    move || confirming.set(false),
                );
            });
        } else {
            ActionRow(
                GroupRow::new(IconKind::Line(LineIcon::Door), "Log Out", "settings-logout")
                    .kind(RowKind::Destroys),
                palette,
                move || confirming.set(true),
            );
        }
        if has_account {
            ActionRow(
                GroupRow::new(
                    IconKind::Trash,
                    "Delete Account…",
                    "settings-delete-account",
                )
                .kind(RowKind::Destroys),
                palette,
                move || ctx.open(SubPage::DeleteAccount),
            );
        }
    });
}

#[composable]
fn About(ctx: SettingsContext) {
    let palette = ctx.palette;
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(18.0, 14.0, 18.0, 0.0),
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
                text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
            );
        },
    );
}
