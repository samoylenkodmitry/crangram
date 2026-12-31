//! Owner controls for chat links. Listing and copying must not resolve the link.
use crangram_client::{BusinessLink, BusinessLinkChange, BusinessLinkStatus as Status};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, Text, TextFieldState,
        composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, StyledTextField, glass_modal_modifier},
};

#[composable]
pub(super) fn BusinessLinksPage(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let details = vm.get().account_details().collectAsStateWithLifecycle();
    let links = details.read(|profile| profile.business_links.clone());
    super::AccountPage(
        "Business chat links",
        "business-links-back",
        vm,
        palette,
        move || {
            let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
            let title = remember(|| TextFieldState::new("")).with(|s| *s);
            let message = remember(|| TextFieldState::new("")).with(|s| *s);
            let state = links.clone();
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .vertical_scroll(scroll, false)
                    .test_tag("business-links-list"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let hint = match state.status {
                        Status::Unloaded | Status::Loading => "Loading links…",
                        Status::Ready if state.entries.is_empty() => {
                            "Create your first link. Visitors can edit the suggested message."
                        }
                        Status::Ready => "Visitors can edit the suggested message.",
                        Status::Creating => "Creating link…",
                        Status::Updating => "Updating link…",
                        Status::Created => "Link created. Copy it below.",
                        Status::SubscriptionRequired => {
                            "Telegram requires a business subscription for this account."
                        }
                        Status::RefreshRequired => {
                            "Refresh the list to check the result before trying again."
                        }
                    };
                    Text(
                        hint,
                        Modifier::empty(),
                        text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    if state.status == Status::Ready {
                        StyledTextField(
                            title,
                            InputFieldSpec::single_line("Private label"),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("business-link-title"),
                            palette,
                        );
                        StyledTextField(
                            message,
                            InputFieldSpec::multiline("Suggested message", 4),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("business-link-message"),
                            palette,
                        );
                        PillButton(
                            "Create link".into(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("business-link-create"),
                            move || {
                                vm.get()
                                    .on_create_business_link(title.text(), message.text());
                            },
                        );
                    }
                    if !matches!(
                        state.status,
                        Status::Loading | Status::Creating | Status::Updating
                    ) {
                        let created = state.status == Status::Created;
                        PillButton(
                            if created { "Create another" } else { "Refresh" }.to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("business-link-refresh"),
                            move || {
                                if created {
                                    title.set_text("");
                                    message.set_text("");
                                }
                                vm.get().on_open_business_links();
                            },
                        );
                    }
                    for entry in state.entries.iter() {
                        let editable = matches!(state.status, Status::Ready | Status::Created);
                        key(entry.url.clone(), || LinkRow(entry, editable, vm, palette));
                    }
                },
            );
        },
    );
}

#[composable]
fn LinkRow(
    entry: &BusinessLink,
    editable: bool,
    vm: Handle<SettingsViewModel>,
    palette: CrangramPalette,
) {
    let entry = entry.clone();
    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 16.0, palette).padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if let Some(title) = &entry.title {
                Text(
                    title.clone(),
                    Modifier::empty(),
                    text_style(15.0, FontWeight::BOLD, palette.text_primary),
                );
            }
            Text(
                entry.url.clone(),
                Modifier::empty(),
                text_style(14.0, FontWeight::MEDIUM, palette.accent_text),
            );
            if !entry.message.is_empty() {
                Text(
                    entry.message.clone(),
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            let count = if entry.views == 1 {
                "1 view".into()
            } else {
                format!("{} views", entry.views)
            };
            Text(
                count,
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
            );
            if editable {
                LinkActions(&entry, vm, palette);
            }
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
enum RowAction {
    View,
    Edit,
    Delete,
}

#[composable]
fn LinkActions(entry: &BusinessLink, vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let mode = rememberMutableStateOf(|| RowAction::View);
    let original = entry.clone();
    let action = mode.get();
    match action {
        RowAction::View => {
            PillButton(
                "Copy link".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().test_tag("business-link-copy"),
                move || clipboard_write_text(&original.url),
            );
            PillButton(
                "Edit".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().test_tag("business-link-edit"),
                move || mode.set(RowAction::Edit),
            );
            PillButton(
                "Delete".into(),
                palette.surface,
                palette.danger_red,
                Modifier::empty().test_tag("business-link-delete"),
                move || mode.set(RowAction::Delete),
            );
            return;
        }
        RowAction::Edit => {
            let label = entry.title.clone().unwrap_or_default();
            let draft = entry.message.clone();
            let title = remember(move || TextFieldState::new(&label)).with(|s| *s);
            let message = remember(move || TextFieldState::new(&draft)).with(|s| *s);
            StyledTextField(
                title,
                InputFieldSpec::single_line("Private label"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("business-edit-title"),
                palette,
            );
            StyledTextField(
                message,
                InputFieldSpec::multiline("Suggested message", 4),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("business-edit-message"),
                palette,
            );
            PillButton(
                "Save changes".into(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().test_tag("business-edit-save"),
                move || {
                    vm.get().on_change_business_link(
                        original.clone(),
                        BusinessLinkChange::Edit {
                            title: title.text(),
                            message: message.text(),
                        },
                    );
                },
            );
        }
        RowAction::Delete => {
            Text(
                "Delete this link? Anyone with a copy will lose access through this link.",
                Modifier::empty(),
                text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
            );
            PillButton(
                "Delete link".into(),
                palette.surface,
                palette.danger_red,
                Modifier::empty().test_tag("business-delete-confirm"),
                move || {
                    vm.get()
                        .on_change_business_link(original.clone(), BusinessLinkChange::Delete);
                },
            );
        }
    }
    PillButton(
        "Cancel".into(),
        palette.surface,
        palette.text_secondary,
        Modifier::empty().test_tag("business-link-cancel"),
        move || mode.set(RowAction::View),
    );
}
