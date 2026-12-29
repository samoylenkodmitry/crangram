//! Telegram Login permissions for external websites.
use std::sync::Arc;

use crangram_client::{Website, WebsiteAccess, WebsiteRevocation, WebsiteStatus};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Point, ScrollState, Text, TextWithOptions, composable,
        remember, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    list_actions::ActionDialog,
    presentation::SettingsViewModel,
    schedule_picker::delivery_label,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, GlassHairline, PillButton, PillButtonEnabled, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(super) fn WebsitesDialog(
    access: Arc<WebsiteAccess>,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let scroll = rememberLazyListState();
    let review = rememberMutableStateOf(|| None::<WebsiteRevocation>);
    let busy = access.status.busy();
    super::AccountPage(
        "Connected websites",
        "websites-back",
        vm,
        palette,
        move || {
            let rows = Arc::clone(&access);
            let status = access.status;
            let message = match status {
                WebsiteStatus::Idle | WebsiteStatus::Loading => Some("Loading websites…"),
                WebsiteStatus::Revoking(_) => Some("Disconnecting…"),
                WebsiteStatus::RevokeFailed => {
                    Some("Telegram did not confirm disconnection. Try again.")
                }
                WebsiteStatus::LoadFailed => Some("Could not refresh website logins."),
                WebsiteStatus::Ready if rows.sites.is_empty() => Some("No connected websites"),
                WebsiteStatus::Ready => None,
            };
            if let Some(label) = message {
                Text(
                    label,
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            if !rows.sites.is_empty() {
                LazyColumn(
                    glass_modal_modifier(
                        Modifier::empty().weight(1.0).fill_max_width(),
                        20.0,
                        palette,
                    )
                    .padding(10.0),
                    scroll,
                    LazyColumnSpec::new(),
                    move |scope| {
                        let keys = Arc::clone(&rows);
                        let items = Arc::clone(&rows);
                        scope.items(
                            LazyItems::new(items.sites.len())
                                .key(move |i| keys.sites[i].id.0.cast_unsigned()),
                            move |i| {
                                let site = &items.sites[i];
                                let target = WebsiteRevocation::One(site.id);
                                let modifier = Modifier::empty()
                                    .fill_max_width()
                                    .test_tag(format!("website-row-{i}"))
                                    .content_description(format!(
                                        "Review access for {}",
                                        site.domain
                                    ));
                                let modifier = if busy {
                                    modifier
                                } else {
                                    modifier.clickable(move |_: Point| review.set(Some(target)))
                                };
                                WebsiteRow(site.clone(), modifier, palette);
                                if i + 1 < items.sites.len() {
                                    GlassHairline(palette, 6.0, 6.0);
                                }
                            },
                        );
                    },
                );
                PillButtonEnabled(
                    "Disconnect all websites".into(),
                    palette.danger_soft,
                    palette.danger_red,
                    !busy,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("websites-disconnect-all"),
                    move || review.set(Some(WebsiteRevocation::All)),
                );
            }
            PillButtonEnabled(
                "Refresh".into(),
                palette.surface,
                palette.accent_text,
                !busy,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("websites-refresh"),
                move || vm.get().on_refresh_websites(),
            );
            if let Some(target) = review.get()
                && !busy
            {
                let detail = confirmation(&access, target);
                if let Some(text) = detail {
                    ConfirmWebsite(
                        text,
                        palette,
                        move || review.set(None),
                        move || {
                            review.set(None);
                            vm.get().on_revoke_website(target);
                        },
                    );
                }
            }
        },
    );
}

fn confirmation(access: &WebsiteAccess, target: WebsiteRevocation) -> Option<String> {
    match target {
        WebsiteRevocation::One(id) => access.sites.iter().find(|s| s.id == id).map(details),
        WebsiteRevocation::All if !access.sites.is_empty() => Some(
            "Disconnect all websites signed in through Telegram? Your devices will stay signed in."
                .to_owned(),
        ),
        WebsiteRevocation::All => None,
    }
}

fn identity(site: &Website) -> String {
    [
        site.bot.as_deref().unwrap_or_default(),
        &site.browser,
        &site.platform,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

fn details(site: &Website) -> String {
    let place = [site.region.as_str(), site.ip.as_str()]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    format!(
        "Disconnect {}?\n{}\n{}\nSigned in {}\nLast active {}",
        site.domain,
        identity(site),
        place,
        delivery_label(site.created),
        delivery_label(site.active)
    )
}

#[composable]
fn WebsiteRow(site: Website, modifier: Modifier, palette: CrangramPalette) {
    Column(
        modifier.padding_symmetric(6.0, 12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            TextWithOptions(
                site.domain.clone(),
                Modifier::empty().fill_max_width(),
                text_style(16.0, FontWeight::SEMI_BOLD, palette.accent_text),
                single_line_options(),
            );
            TextWithOptions(
                identity(&site),
                Modifier::empty().fill_max_width(),
                text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                single_line_options(),
            );
            Text(
                format!("Last active {}", delivery_label(site.active)),
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}

#[composable]
fn ConfirmWebsite(
    text: String,
    palette: CrangramPalette,
    dismiss: impl Fn() + Copy + 'static,
    confirm: impl Fn() + Copy + 'static,
) {
    ActionDialog(Callback::new(dismiss), move |place| {
        let content = text.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
            let label = content.clone();
            Column(
                glass_modal_modifier(
                    place.padding(12.0).width_in(0.0, 420.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .vertical_scroll(scroll, false)
                .padding(16.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    Text(
                        label.clone(),
                        Modifier::empty(),
                        text_style(15.0, FontWeight::NORMAL, palette.text_primary),
                    );
                    PillButton(
                        "Disconnect".into(),
                        palette.danger_soft,
                        palette.danger_red,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("website-confirm"),
                        confirm,
                    );
                    PillButton(
                        "Cancel".into(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("website-cancel"),
                        dismiss,
                    );
                },
            );
        });
    });
}
