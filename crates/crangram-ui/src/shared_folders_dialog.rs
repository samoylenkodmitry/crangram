// Liquid Glass shared folder (chatlist) invitation, preview, update, and leave dialog (D02).

use std::{collections::HashSet, sync::Arc};

use crangram_client::{
    ChatId, DialogSummary, FolderInvitePreview, FolderTab, FolderUpdatePeers,
    LeaveFolderSuggestions, SharedFoldersState, extract_chatlist_slug, validate_invite_title,
};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, MutableState, Row, RowSpec, ScrollState,
        Text, TextFieldState, TextWithOptions, VerticalAlignment, composable, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    list_actions::ActionDialog,
    presentation::DialogListViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, GlassHairline, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SharedFolderTab {
    Join,
    Share,
    Manage,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SharedFoldersDialogModel {
    pub(crate) initial_filter_id: Option<i32>,
    pub(crate) folders: Arc<[FolderTab]>,
    pub(crate) dialogs: Arc<[DialogSummary]>,
    pub(crate) state: Arc<SharedFoldersState>,
}

#[composable]
pub(crate) fn SharedFoldersDialog(
    model: SharedFoldersDialogModel,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
    on_dismiss: Callback,
) {
    let default_tab = if model.state.invite_preview.is_some() {
        SharedFolderTab::Join
    } else if model.initial_filter_id.is_some() {
        SharedFolderTab::Share
    } else {
        SharedFolderTab::Join
    };
    let tab = rememberMutableStateOf(move || default_tab);
    let init_filter = model
        .initial_filter_id
        .or(model.state.active_filter_id)
        .or_else(|| model.folders.iter().find(|f| f.id > 1).map(|f| f.id));
    let selected_filter = rememberMutableStateOf(move || init_filter);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let link_input = remember(|| TextFieldState::new("")).with(|s| *s);
    let label_input = remember(|| TextFieldState::new("")).with(|s| *s);
    let share_selected = rememberMutableStateOf(HashSet::<i64>::new);
    let join_excluded = rememberMutableStateOf(HashSet::<i64>::new);
    let update_excluded = rememberMutableStateOf(HashSet::<i64>::new);
    let leave_selected = rememberMutableStateOf(HashSet::<i64>::new);
    let form_error = rememberMutableStateOf(|| None::<String>);

    let active_tab = if model.state.invite_preview.is_some() {
        SharedFolderTab::Join
    } else {
        tab.get()
    };
    let dismiss_outer = on_dismiss;
    let dismiss_action = Callback::new(move || {
        vm.get().on_dismiss_folder_invite_preview();
        dismiss_outer.call();
    });
    let close_btn = dismiss_action.clone();

    ActionDialog(dismiss_action, move |place| {
        let model = model.clone();
        let close_header = close_btn.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(14.0)
                    .width_in(0.0, 400.0)
                    .height_in(0.0, 560.0)
                    .test_tag("shared-folders-dialog"),
                22.0,
                palette,
            )
            .padding(14.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                let close_click = close_header.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            "Shared Folders",
                            Modifier::empty(),
                            text_style(16.5, FontWeight::BOLD, palette.text_primary),
                        );
                        let on_close = close_click.clone();
                        PillButton(
                            "Close".into(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty().test_tag("shared-folders-close"),
                            move || on_close.call(),
                        );
                    },
                );

                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        for (kind, label, tag) in [
                            (SharedFolderTab::Join, "Join Link", "shared-tab-join"),
                            (SharedFolderTab::Share, "Share Links", "shared-tab-share"),
                            (
                                SharedFolderTab::Manage,
                                "Updates & Leave",
                                "shared-tab-manage",
                            ),
                        ] {
                            let selected = active_tab == kind;
                            PillButton(
                                label.into(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_secondary
                                },
                                Modifier::empty().test_tag(tag),
                                move || {
                                    tab.set(kind);
                                    if kind == SharedFolderTab::Share
                                        && let Some(fid) = selected_filter.get()
                                    {
                                        vm.get().on_load_folder_invites(fid);
                                    }
                                },
                            );
                        }
                    },
                );

                if let Some(err) = form_error.get().or_else(|| model.state.error.clone()) {
                    Text(
                        err,
                        Modifier::empty().test_tag("shared-folders-error"),
                        text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                    );
                } else if let Some(msg) = model.state.status_message.clone() {
                    Text(
                        msg,
                        Modifier::empty().test_tag("shared-folders-status"),
                        text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                }

                let body_model = model.clone();
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .weight(1.0)
                        .vertical_scroll(scroll, false),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || match active_tab {
                        SharedFolderTab::Join => {
                            JoinInviteSection(
                                Arc::clone(&body_model.state),
                                link_input,
                                join_excluded,
                                form_error,
                                palette,
                                vm,
                            );
                        }
                        SharedFolderTab::Share => {
                            ShareInvitesSection(
                                body_model.clone(),
                                selected_filter,
                                label_input,
                                share_selected,
                                form_error,
                                palette,
                                vm,
                            );
                        }
                        SharedFolderTab::Manage => {
                            UpdatesAndLeaveSection(
                                body_model.clone(),
                                selected_filter,
                                update_excluded,
                                leave_selected,
                                palette,
                                vm,
                            );
                        }
                    },
                );
            },
        );
    });
}

#[composable]
fn JoinInviteSection(
    state: Arc<SharedFoldersState>,
    link_input: TextFieldState,
    join_excluded: MutableState<HashSet<i64>>,
    form_error: MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let loading_preview = state.loading_preview;
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledTextField(
                link_input,
                InputFieldSpec::single_line("Paste t.me/addlist/... link or slug").with_submit(
                    Callback::new(move || {
                        submit_preview(link_input, form_error, vm);
                    }),
                ),
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("shared-folder-link-input"),
                palette,
            );
            PillButtonEnabled(
                "Preview".into(),
                palette.accent,
                palette.text_on_accent,
                !loading_preview,
                Modifier::empty().test_tag("shared-folder-preview-btn"),
                move || submit_preview(link_input, form_error, vm),
            );
        },
    );

    if state.loading_preview {
        Text(
            "Loading folder preview…",
            Modifier::empty().padding_vertical(8.0),
            text_style(12.5, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }

    if let Some(preview) = state.invite_preview.clone() {
        InvitePreviewCard(preview, state.busy, join_excluded, palette, vm);
    }
}

fn submit_preview(
    link_input: TextFieldState,
    form_error: MutableState<Option<String>>,
    vm: Handle<DialogListViewModel>,
) {
    let raw = link_input.text();
    if extract_chatlist_slug(&raw).is_none() {
        form_error.set(Some(
            "Enter a valid Telegram folder link (t.me/addlist/...) or slug.".into(),
        ));
        return;
    }
    form_error.set(None);
    vm.get().on_preview_folder_invite(raw);
}

#[composable]
fn InvitePreviewCard(
    preview: FolderInvitePreview,
    busy: bool,
    join_excluded: MutableState<HashSet<i64>>,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let excluded = join_excluded.get();
    let heading = match &preview.emoticon {
        Some(icon) => format!("{icon} {}", preview.title),
        None => preview.title.clone(),
    };
    let subtitle = if preview.existing_filter_id.is_some() {
        format!(
            "Already added · {} new chat{} available",
            preview.missing_peers.len(),
            if preview.missing_peers.len() == 1 {
                ""
            } else {
                "s"
            }
        )
    } else {
        format!(
            "{} chat{} in this shared folder",
            preview.missing_peers.len(),
            if preview.missing_peers.len() == 1 {
                ""
            } else {
                "s"
            }
        )
    };
    Column(
        crate::glass::card(
            Modifier::empty()
                .fill_max_width()
                .test_tag("shared-folder-preview-card"),
            16.0,
            palette,
        )
        .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                heading.clone(),
                Modifier::empty(),
                text_style(15.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                subtitle.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_muted),
            );
            for peer in preview.missing_peers.iter().cloned() {
                let key = peer.chat.stable_key();
                let checked = !excluded.contains(&key);
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        TextWithOptions(
                            peer.title.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(13.5, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                        PillButton(
                            if checked { "Selected" } else { "Skip" }.into(),
                            if checked {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if checked {
                                palette.accent_text
                            } else {
                                palette.text_muted
                            },
                            Modifier::empty().test_tag(format!("shared-folder-peer-toggle-{key}")),
                            move || {
                                join_excluded.update(|set| {
                                    if !set.insert(key) {
                                        set.remove(&key);
                                    }
                                });
                            },
                        );
                    },
                );
            }
            if !preview.already_peers.is_empty() {
                Text(
                    format!("Already joined: {} chat(s)", preview.already_peers.len()),
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                );
            }
            let slug = preview.slug.clone();
            let chosen: Vec<ChatId> = preview
                .missing_peers
                .iter()
                .filter(|p| !excluded.contains(&p.chat.stable_key()))
                .map(|p| p.chat)
                .collect();
            let can_join = !busy && !chosen.is_empty();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButton(
                        "Dismiss".into(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("shared-folder-preview-dismiss"),
                        move || vm.get().on_dismiss_folder_invite_preview(),
                    );
                    let peers_for_join = chosen.clone();
                    let slug_for_join = slug.clone();
                    PillButtonEnabled(
                        "Add Folder".into(),
                        palette.accent,
                        palette.text_on_accent,
                        can_join,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("shared-folder-join-btn"),
                        move || {
                            vm.get().on_join_folder_invite(
                                slug_for_join.clone(),
                                peers_for_join.clone(),
                            );
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn ShareInvitesSection(
    model: SharedFoldersDialogModel,
    selected_filter: MutableState<Option<i32>>,
    label_input: TextFieldState,
    share_selected: MutableState<HashSet<i64>>,
    form_error: MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let custom_folders: Vec<FolderTab> =
        model.folders.iter().filter(|f| f.id > 1).cloned().collect();
    if custom_folders.is_empty() {
        Text(
            "Create a custom chat folder first to export a shareable invite link.",
            Modifier::empty().padding_vertical(8.0),
            text_style(12.5, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }

    let current_filter = selected_filter
        .get()
        .filter(|id| custom_folders.iter().any(|f| f.id == *id))
        .unwrap_or(custom_folders[0].id);

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for folder in custom_folders.iter().cloned() {
                let fid = folder.id;
                let active = fid == current_filter;
                PillButton(
                    folder.title,
                    if active {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if active {
                        palette.accent_text
                    } else {
                        palette.text_secondary
                    },
                    Modifier::empty().test_tag(format!("shared-folder-pick-{fid}")),
                    move || {
                        selected_filter.set(Some(fid));
                        vm.get().on_load_folder_invites(fid);
                    },
                );
            }
        },
    );

    if !model.state.exported_invites.is_empty() {
        Text(
            "Active Invite Links",
            Modifier::empty(),
            text_style(12.5, FontWeight::SEMI_BOLD, palette.text_muted),
        );
        let busy = model.state.busy;
        for inv in model.state.exported_invites.iter().cloned() {
            let slug = inv.slug.clone();
            let slug_del = inv.slug.clone();
            let url = inv.url.clone();
            let label = if inv.title.is_empty() {
                inv.url.clone()
            } else {
                format!("{} · {}", inv.title, inv.url)
            };
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .test_tag(format!("shared-folder-invite-{slug}")),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let text_label = label.clone();
                    let count_text = format!("{} chat(s)", inv.peer_ids.len());
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new(),
                        move || {
                            TextWithOptions(
                                text_label.clone(),
                                Modifier::empty(),
                                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            Text(
                                count_text.clone(),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                            );
                        },
                    );
                    let copy_url = url.clone();
                    PillButton(
                        "Copy".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty(),
                        move || {
                            cranpose::clipboard_session::clipboard_write_text(&copy_url);
                        },
                    );
                    let revoke_slug = slug_del.clone();
                    PillButtonEnabled(
                        "Revoke".into(),
                        palette.danger_soft,
                        palette.danger_red,
                        !busy,
                        Modifier::empty().test_tag(format!("shared-folder-revoke-{revoke_slug}")),
                        move || {
                            vm.get()
                                .on_delete_folder_invite(current_filter, revoke_slug.clone());
                        },
                    );
                },
            );
            GlassHairline(palette, 4.0, 4.0);
        }
    }

    Text(
        "Create New Invite Link",
        Modifier::empty(),
        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_muted),
    );
    StyledTextField(
        label_input,
        InputFieldSpec::single_line("Optional link label (e.g. Work Team)"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("shared-folder-label-input"),
        palette,
    );

    let chosen_keys = share_selected.get();
    let shareable: Vec<DialogSummary> = model
        .dialogs
        .iter()
        .filter(|d| matches!(d.id, ChatId::Group(_) | ChatId::Channel(_)))
        .take(12)
        .cloned()
        .collect();
    for chat in shareable.iter().cloned() {
        let key = chat.id.stable_key();
        let active = chosen_keys.contains(&key);
        Row(
            Modifier::empty().fill_max_width(),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                TextWithOptions(
                    chat.title.clone(),
                    Modifier::empty().weight(1.0),
                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                    single_line_options(),
                );
                PillButton(
                    if active { "Included" } else { "Add" }.into(),
                    if active {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if active {
                        palette.accent_text
                    } else {
                        palette.text_secondary
                    },
                    Modifier::empty().test_tag(format!("shared-folder-share-peer-{key}")),
                    move || {
                        share_selected.update(|set| {
                            if !set.insert(key) {
                                set.remove(&key);
                            }
                        });
                    },
                );
            },
        );
    }

    let selected_peers: Vec<ChatId> = shareable
        .iter()
        .filter(|d| chosen_keys.contains(&d.id.stable_key()))
        .map(|d| d.id)
        .collect();
    let busy = model.state.busy;
    PillButtonEnabled(
        "Create Share Link".into(),
        palette.accent,
        palette.text_on_accent,
        !busy,
        Modifier::empty()
            .fill_max_width()
            .test_tag("shared-folder-create-btn"),
        move || {
            let label = match validate_invite_title(&label_input.text()) {
                Ok(t) => t,
                Err(msg) => {
                    form_error.set(Some(msg.into()));
                    return;
                }
            };
            if selected_peers.is_empty() {
                form_error.set(Some(
                    "Select at least one group or channel to include in the invite link.".into(),
                ));
                return;
            }
            form_error.set(None);
            vm.get()
                .on_export_folder_invite(current_filter, label, selected_peers.clone());
        },
    );
}

#[composable]
fn UpdatesAndLeaveSection(
    model: SharedFoldersDialogModel,
    selected_filter: MutableState<Option<i32>>,
    update_excluded: MutableState<HashSet<i64>>,
    leave_selected: MutableState<HashSet<i64>>,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let custom_folders: Vec<FolderTab> =
        model.folders.iter().filter(|f| f.id > 1).cloned().collect();
    let Some(current_filter) = selected_filter
        .get()
        .filter(|id| custom_folders.iter().any(|f| f.id == *id))
        .or_else(|| custom_folders.first().map(|f| f.id))
    else {
        Text(
            "No custom or joined shared folders found.",
            Modifier::empty().padding_vertical(8.0),
            text_style(12.5, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    };

    let busy = model.state.busy;
    let loading_updates = model.state.loading_updates;
    let loading_leave = model.state.loading_leave;
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            PillButtonEnabled(
                "Check Updates".into(),
                palette.surface,
                palette.accent_text,
                !loading_updates && !busy,
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("shared-folder-check-updates-btn"),
                move || vm.get().on_check_folder_updates(current_filter),
            );
            PillButtonEnabled(
                "Leave Folder".into(),
                palette.danger_soft,
                palette.danger_red,
                !loading_leave && !busy,
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("shared-folder-leave-suggestions-btn"),
                move || vm.get().on_load_leave_folder_suggestions(current_filter),
            );
        },
    );

    if let Some(updates) = model.state.updates.clone() {
        FolderUpdatesCard(updates, busy, update_excluded, palette, vm);
    }

    if let Some(leave) = model.state.leave_suggestions.clone() {
        LeaveSuggestionsCard(leave, busy, leave_selected, palette, vm);
    }
}

#[composable]
fn FolderUpdatesCard(
    updates: FolderUpdatePeers,
    busy: bool,
    update_excluded: MutableState<HashSet<i64>>,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let excluded = update_excluded.get();
    let filter_id = updates.filter_id;
    let chosen: Vec<ChatId> = updates
        .missing_peers
        .iter()
        .filter(|p| !excluded.contains(&p.chat.stable_key()))
        .map(|p| p.chat)
        .collect();
    Column(
        crate::glass::card(
            Modifier::empty()
                .fill_max_width()
                .test_tag("shared-folder-updates-card"),
            16.0,
            palette,
        )
        .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                format!("{} new chat(s) in folder", updates.missing_peers.len()),
                Modifier::empty(),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
            );
            for peer in updates.missing_peers.iter().cloned() {
                let key = peer.chat.stable_key();
                let checked = !excluded.contains(&key);
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        TextWithOptions(
                            peer.title.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                        PillButton(
                            if checked { "Join" } else { "Skip" }.into(),
                            if checked {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if checked {
                                palette.accent_text
                            } else {
                                palette.text_muted
                            },
                            Modifier::empty()
                                .test_tag(format!("shared-folder-update-toggle-{key}")),
                            move || {
                                update_excluded.update(|set| {
                                    if !set.insert(key) {
                                        set.remove(&key);
                                    }
                                });
                            },
                        );
                    },
                );
            }
            let peers_to_join = chosen.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    PillButtonEnabled(
                        "Dismiss".into(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        !busy,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("shared-folder-hide-updates-btn"),
                        move || vm.get().on_hide_folder_updates(filter_id),
                    );
                    let join_list = peers_to_join.clone();
                    PillButtonEnabled(
                        "Add New Chats".into(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy && !join_list.is_empty(),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("shared-folder-join-updates-btn"),
                        move || {
                            vm.get()
                                .on_join_folder_updates(filter_id, join_list.clone());
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn LeaveSuggestionsCard(
    leave: LeaveFolderSuggestions,
    busy: bool,
    leave_selected: MutableState<HashSet<i64>>,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let selected = leave_selected.get();
    let filter_id = leave.filter_id;
    let peers_to_leave: Vec<ChatId> = leave
        .suggested_peers
        .iter()
        .filter(|p| selected.contains(&p.chat.stable_key()))
        .map(|p| p.chat)
        .collect();
    Column(
        crate::glass::card(
            Modifier::empty()
                .fill_max_width()
                .test_tag("shared-folder-leave-card"),
            16.0,
            palette,
        )
        .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Leave Shared Folder",
                Modifier::empty(),
                text_style(14.0, FontWeight::BOLD, palette.danger_red),
            );
            Text(
                "Choose any chats you also want to leave:",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_muted),
            );
            for peer in leave.suggested_peers.iter().cloned() {
                let key = peer.chat.stable_key();
                let will_leave = selected.contains(&key);
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        TextWithOptions(
                            peer.title.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                        PillButton(
                            if will_leave {
                                "Leave chat"
                            } else {
                                "Keep chat"
                            }
                            .into(),
                            if will_leave {
                                palette.danger_soft
                            } else {
                                palette.surface
                            },
                            if will_leave {
                                palette.danger_red
                            } else {
                                palette.text_secondary
                            },
                            Modifier::empty().test_tag(format!("shared-folder-leave-toggle-{key}")),
                            move || {
                                leave_selected.update(|set| {
                                    if !set.insert(key) {
                                        set.remove(&key);
                                    }
                                });
                            },
                        );
                    },
                );
            }
            let confirm_peers = peers_to_leave.clone();
            PillButtonEnabled(
                "Confirm Leave Folder".into(),
                palette.danger_red,
                palette.text_on_accent,
                !busy,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("shared-folder-leave-confirm-btn"),
                move || {
                    vm.get()
                        .on_leave_shared_folder(filter_id, confirm_peers.clone());
                },
            );
        },
    );
}
