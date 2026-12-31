// Liquid Glass Chat Folders manager dialog: create, edit, delete, reorder folders,
// and configure inclusion, exclusion, and pinned-chat rules.

use std::sync::Arc;

use crangram_client::{ChatId, DialogSummary, FolderRule, FolderTagColor, MAX_FOLDER_TITLE_CHARS};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable, key,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PeerBucket {
    Pinned,
    Include,
    Exclude,
}

#[composable]
pub(crate) fn FolderEditorDialog(vm: Handle<SettingsViewModel>, palette: CrangramPalette) {
    let dialogs_slice = vm.get().dialogs().collectAsStateWithLifecycle().get();
    let premium = vm
        .get()
        .ui_state()
        .collectAsStateWithLifecycle()
        .read(|state| {
            state
                .profile
                .as_ref()
                .is_some_and(|profile| profile.premium)
        });
    let rules = dialogs_slice.folder_rules;
    let editor = dialogs_slice.folder_editor;
    let all_dialogs = dialogs_slice.dialogs;
    let default_folder_id = dialogs_slice.default_folder_id;
    let editing = rememberMutableStateOf(|| None::<FolderRule>);
    let confirm_delete_id = rememberMutableStateOf(|| None::<i32>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(
        crate::widgets::Callback::new(move || vm.get().on_close_folders()),
        move |place| {
            let rules_box = Arc::clone(&rules);
            let editor_box = editor.clone();
            let dialogs_box = Arc::clone(&all_dialogs);
            Box(
                glass_modal_modifier(
                    place
                        .padding(6.0)
                        .test_tag("folder-manager-dialog")
                        .width_in(0.0, 440.0)
                        .height_in(0.0, 620.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let rules_col = Arc::clone(&rules_box);
                    let editor_col = editor_box.clone();
                    let dialogs_col = Arc::clone(&dialogs_box);
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    TextWithOptions(
                                        editing.read(|current| match current {
                                            None => "Chat folders",
                                            Some(rule) if rule.id == 0 => "New chat folder",
                                            Some(_) => "Edit chat folder",
                                        }),
                                        Modifier::empty().weight(1.0),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                        single_line_options(),
                                    );
                                    VectorIconButtonWithModifier(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            32.0,
                                        ),
                                        Modifier::empty().test_tag("folder-manager-back"),
                                        move || {
                                            if editing.get_non_reactive().is_some() {
                                                editing.set(None);
                                            } else {
                                                vm.get().on_close_folders();
                                            }
                                        },
                                    );
                                },
                            );

                            if let Some(err) = editor_col.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("folder-manager-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }

                            if editor_col.busy {
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(14.0, 14.0),
                                            palette.accent,
                                            2.0,
                                        );
                                        Text(
                                            "Syncing folders with Telegram…",
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                            }

                            if let Some(draft) = editing.get() {
                                FolderEditorForm(
                                    draft,
                                    Arc::clone(&dialogs_col),
                                    editor_col.busy,
                                    premium && editor_col.tags_enabled,
                                    palette,
                                    move || editing.set(None),
                                    move |saved| {
                                        vm.get().on_save_folder(saved);
                                        editing.set(None);
                                    },
                                );
                            } else {
                                if premium {
                                    let enabled = editor_col.tags_enabled;
                                    PillButtonEnabled(
                                        if enabled {
                                            "Hide folder tags"
                                        } else {
                                            "Show folder tags"
                                        }
                                        .into(),
                                        palette.surface,
                                        palette.accent_text,
                                        !editor_col.busy,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("folder-tags-toggle"),
                                        move || vm.get().on_folder_tags_enabled(!enabled),
                                    );
                                }
                                FolderListSection(
                                    Arc::clone(&rules_col),
                                    editor_col.busy,
                                    default_folder_id,
                                    confirm_delete_id,
                                    palette,
                                    vm,
                                    move |rule| {
                                        confirm_delete_id.set(None);
                                        editing.set(Some(rule));
                                    },
                                );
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
fn FolderListSection(
    rules: Arc<[FolderRule]>,
    busy: bool,
    default_folder_id: Option<i32>,
    confirm_delete_id: cranpose::prelude::MutableState<Option<i32>>,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
    on_edit: impl Fn(FolderRule) + 'static,
) {
    let edit_cb = std::rc::Rc::new(on_edit);
    let create_cb = std::rc::Rc::clone(&edit_cb);
    PillButtonEnabled(
        "Create new folder".to_owned(),
        palette.accent,
        palette.text_on_accent,
        !busy,
        Modifier::empty()
            .fill_max_width()
            .test_tag("folder-create-btn"),
        move || {
            create_cb(FolderRule {
                contacts: true,
                ..FolderRule::default()
            });
        },
    );

    let default_choices: Vec<(Option<i32>, String)> =
        std::iter::once((None, "All Chats".to_owned()))
            .chain(rules.iter().map(|r| (Some(r.id), r.tab_title())))
            .collect();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(10.0)
            .test_tag("default-launch-folder-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Default folder at launch",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                "Restores automatically on restart when the folder is available.",
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
            for (choice_id, choice_label) in default_choices.iter().cloned() {
                let selected = default_folder_id == choice_id;
                let tag = match choice_id {
                    None => "default-folder-none".to_owned(),
                    Some(id) => format!("default-folder-{id}"),
                };
                PillButton(
                    if selected {
                        format!("{choice_label} ✓")
                    } else {
                        choice_label
                    },
                    if selected {
                        palette.accent
                    } else {
                        palette.surface_elevated
                    },
                    if selected {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty().fill_max_width().test_tag(tag),
                    move || vm.get().on_set_default_launch_folder(choice_id),
                );
            }
        },
    );

    if rules.is_empty() {
        Text(
            "No custom chat folders yet. Create one to group chats by rule or selection.",
            Modifier::empty().test_tag("folder-empty-hint"),
            text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
        );
        return;
    }

    let order_ids: Vec<i32> = rules.iter().map(|r| r.id).collect();
    let count = rules.len();
    for (idx, rule) in rules.iter().enumerate() {
        let id = rule.id;
        let title = rule.tab_title();
        let summary = rule_summary(rule);
        let rule_edit = rule.clone();
        let edit_row = std::rc::Rc::clone(&edit_cb);
        let order_up = order_ids.clone();
        let order_down = order_ids.clone();
        key(id, || {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(14.0)
                    .padding(10.0)
                    .test_tag(format!("folder-row-{id}")),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    let t = title.clone();
                    let s = summary.clone();
                    Column(
                        Modifier::empty().fill_max_width(),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            TextWithOptions(
                                t.clone(),
                                Modifier::empty(),
                                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            TextWithOptions(
                                s.clone(),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                                single_line_options(),
                            );
                        },
                    );
                    let edit_btn = std::rc::Rc::clone(&edit_row);
                    let rule_btn = rule_edit.clone();
                    let up_ids = order_up.clone();
                    let down_ids = order_down.clone();
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            let edit_click = std::rc::Rc::clone(&edit_btn);
                            let rule_click = rule_btn.clone();
                            PillButtonEnabled(
                                "Edit".to_owned(),
                                palette.reaction_bg,
                                palette.accent_text,
                                !busy,
                                Modifier::empty().test_tag(format!("folder-edit-{id}")),
                                move || edit_click(rule_click.clone()),
                            );
                            if idx > 0 {
                                let mut swapped = up_ids.clone();
                                swapped.swap(idx, idx - 1);
                                PillButtonEnabled(
                                    "Move up".to_owned(),
                                    palette.reaction_bg,
                                    palette.text_primary,
                                    !busy,
                                    Modifier::empty().test_tag(format!("folder-up-{id}")),
                                    move || vm.get().on_reorder_folders(swapped.clone()),
                                );
                            }
                            if idx + 1 < count {
                                let mut swapped = down_ids.clone();
                                swapped.swap(idx, idx + 1);
                                PillButtonEnabled(
                                    "Move down".to_owned(),
                                    palette.reaction_bg,
                                    palette.text_primary,
                                    !busy,
                                    Modifier::empty().test_tag(format!("folder-down-{id}")),
                                    move || vm.get().on_reorder_folders(swapped.clone()),
                                );
                            }
                            if confirm_delete_id.get() == Some(id) {
                                PillButtonEnabled(
                                    "Confirm delete".to_owned(),
                                    palette.danger_red,
                                    palette.text_on_accent,
                                    !busy,
                                    Modifier::empty()
                                        .test_tag(format!("folder-delete-confirm-{id}")),
                                    move || {
                                        confirm_delete_id.set(None);
                                        vm.get().on_delete_folder(id);
                                    },
                                );
                                PillButton(
                                    "Cancel".to_owned(),
                                    palette.reaction_bg,
                                    palette.text_secondary,
                                    Modifier::empty()
                                        .test_tag(format!("folder-delete-cancel-{id}")),
                                    move || confirm_delete_id.set(None),
                                );
                            } else {
                                PillButtonEnabled(
                                    "Delete".to_owned(),
                                    palette.danger_soft,
                                    palette.danger_red,
                                    !busy,
                                    Modifier::empty().test_tag(format!("folder-delete-{id}")),
                                    move || confirm_delete_id.set(Some(id)),
                                );
                            }
                        },
                    );
                },
            );
        });
    }
}

#[composable]
fn FolderIcon(draft: cranpose::MutableState<FolderRule>, palette: CrangramPalette) {
    let expanded = rememberMutableStateOf(|| false);
    let focus = cranpose::prelude::local_focus_manager().current();
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            let icon = draft.read(|rule| rule.appearance.icon.clone());
            let has_icon = icon.is_some();
            PillButton(
                icon.unwrap_or_else(|| "Add icon".into()),
                palette.accent_soft,
                palette.accent_text,
                Modifier::empty()
                    .test_tag("folder-icon")
                    .content_description("Choose folder icon"),
                move || {
                    let _ = focus.clear_focus();
                    expanded.update(|open| *open = !*open);
                },
            );
            if has_icon {
                PillButton(
                    "Remove icon".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().test_tag("folder-icon-clear"),
                    move || {
                        draft.update(|rule| rule.appearance.icon = None);
                        expanded.set(false);
                    },
                );
            }
        },
    );
    if expanded.get() {
        crate::expression_picker::EmojiGrid(palette, move |glyph| {
            draft.update(|rule| rule.appearance.icon = Some(glyph.to_owned()));
            expanded.set(false);
        });
    }
}

#[composable]
fn TagColors(draft: cranpose::MutableState<FolderRule>, palette: CrangramPalette) {
    use FolderTagColor::{Blue, Cyan, Green, Hidden, Orange, Pink, Red, Violet};
    let selection = draft.read(|rule| rule.appearance.tag().unwrap_or(Hidden));
    Text(
        "Folder tag color",
        Modifier::empty(),
        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
    );
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for tag in FolderTagColor::ALL {
                let name = match tag {
                    Hidden => "No tag",
                    Red => "Red",
                    Orange => "Orange",
                    Violet => "Violet",
                    Green => "Green",
                    Cyan => "Cyan",
                    Blue => "Blue",
                    Pink => "Pink",
                };
                let active = selection == tag;
                let tint = tag
                    .accent_index()
                    .map_or(palette.surface, crate::theme::avatar_color);
                let background = if tag == Hidden {
                    palette.surface
                } else {
                    tint.with_alpha(if active { 0.54 } else { 0.25 })
                };
                crate::widgets::CheckPill(
                    name.to_owned(),
                    active,
                    background,
                    palette.text_primary,
                    Modifier::empty().test_tag(format!("folder-color-{tag:?}")),
                    move || draft.update(|rule| rule.appearance.select_tag(tag)),
                );
            }
        },
    );
}

#[composable]
fn FolderEditorForm(
    initial: FolderRule,
    dialogs: Arc<[DialogSummary]>,
    busy: bool,
    colors_enabled: bool,
    palette: CrangramPalette,
    on_cancel: impl Fn() + 'static,
    on_save: impl Fn(FolderRule) + 'static,
) {
    let title_state = remember(|| TextFieldState::new(initial.title.clone())).with(|s| *s);
    let draft = rememberMutableStateOf(move || initial);
    let active_bucket = rememberMutableStateOf(|| PeerBucket::Include);
    let cancel_cb = std::rc::Rc::new(on_cancel);
    let save_cb = std::rc::Rc::new(on_save);

    let current = draft.get();
    let title_text = title_state.text();
    let trimmed_len = title_text.trim().chars().count();
    let title_valid = trimmed_len > 0 && trimmed_len <= MAX_FOLDER_TITLE_CHARS;
    let can_save = !busy && title_valid && current.has_inclusion();

    Text(
        format!("Folder name ({trimmed_len}/{MAX_FOLDER_TITLE_CHARS})"),
        Modifier::empty(),
        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
    );
    StyledTextField(
        title_state,
        InputFieldSpec::single_line("e.g. Work"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("folder-title-input"),
        palette,
    );

    FolderIcon(draft, palette);
    if colors_enabled {
        TagColors(draft, palette);
    }
    if !current.is_chatlist {
        Text(
            "Include chat types",
            Modifier::empty(),
            text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
        );
        FlowRow(
            Modifier::empty().fill_max_width(),
            FlowSpec::new()
                .main_axis_spacing(6.0)
                .cross_axis_spacing(6.0),
            move || {
                RuleToggleChip(
                    "Contacts",
                    "folder-flag-contacts",
                    current.contacts,
                    palette,
                    move || {
                        draft.update(|d| d.contacts = !d.contacts);
                    },
                );
                RuleToggleChip(
                    "Non-contacts",
                    "folder-flag-non-contacts",
                    current.non_contacts,
                    palette,
                    move || {
                        draft.update(|d| d.non_contacts = !d.non_contacts);
                    },
                );
                RuleToggleChip(
                    "Groups",
                    "folder-flag-groups",
                    current.groups,
                    palette,
                    move || {
                        draft.update(|d| d.groups = !d.groups);
                    },
                );
                RuleToggleChip(
                    "Channels",
                    "folder-flag-broadcasts",
                    current.broadcasts,
                    palette,
                    move || {
                        draft.update(|d| d.broadcasts = !d.broadcasts);
                    },
                );
                RuleToggleChip(
                    "Bots",
                    "folder-flag-bots",
                    current.bots,
                    palette,
                    move || {
                        draft.update(|d| d.bots = !d.bots);
                    },
                );
            },
        );

        Text(
            "Exclude chat states",
            Modifier::empty(),
            text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
        );
        FlowRow(
            Modifier::empty().fill_max_width(),
            FlowSpec::new()
                .main_axis_spacing(6.0)
                .cross_axis_spacing(6.0),
            move || {
                RuleToggleChip(
                    "Exclude muted",
                    "folder-flag-exclude-muted",
                    current.exclude_muted,
                    palette,
                    move || {
                        draft.update(|d| d.exclude_muted = !d.exclude_muted);
                    },
                );
                RuleToggleChip(
                    "Exclude read",
                    "folder-flag-exclude-read",
                    current.exclude_read,
                    palette,
                    move || {
                        draft.update(|d| d.exclude_read = !d.exclude_read);
                    },
                );
                RuleToggleChip(
                    "Exclude archived",
                    "folder-flag-exclude-archived",
                    current.exclude_archived,
                    palette,
                    move || {
                        draft.update(|d| d.exclude_archived = !d.exclude_archived);
                    },
                );
            },
        );
    }

    Text(
        "Specific chats",
        Modifier::empty(),
        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
    );
    let bucket = if current.is_chatlist && active_bucket.get() == PeerBucket::Exclude {
        PeerBucket::Include
    } else {
        active_bucket.get()
    };
    let pinned_count = current.pinned_peers.len();
    let include_count = current.include_peers.len();
    let exclude_count = current.exclude_peers.len();
    let is_chatlist = current.is_chatlist;
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            PillButton(
                format!("Pinned ({pinned_count})"),
                if bucket == PeerBucket::Pinned {
                    palette.accent
                } else {
                    palette.surface
                },
                if bucket == PeerBucket::Pinned {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("folder-bucket-pinned"),
                move || active_bucket.set(PeerBucket::Pinned),
            );
            PillButton(
                format!("Include ({include_count})"),
                if bucket == PeerBucket::Include {
                    palette.accent
                } else {
                    palette.surface
                },
                if bucket == PeerBucket::Include {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("folder-bucket-include"),
                move || active_bucket.set(PeerBucket::Include),
            );
            if !is_chatlist {
                PillButton(
                    format!("Exclude ({exclude_count})"),
                    if bucket == PeerBucket::Exclude {
                        palette.accent
                    } else {
                        palette.surface
                    },
                    if bucket == PeerBucket::Exclude {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty()
                        .weight(1.0)
                        .test_tag("folder-bucket-exclude"),
                    move || active_bucket.set(PeerBucket::Exclude),
                );
            }
        },
    );

    let cloud_dialogs: Vec<DialogSummary> = dialogs
        .iter()
        .filter(|d| !d.id.is_secret())
        .cloned()
        .collect();
    if cloud_dialogs.is_empty() {
        Text(
            "No cloud chats loaded yet.",
            Modifier::empty(),
            text_style(12.0, FontWeight::NORMAL, palette.text_muted),
        );
    } else {
        for dialog in cloud_dialogs {
            let chat_id = dialog.id;
            let label = dialog.title;
            let selected = match bucket {
                PeerBucket::Pinned => current.pinned_peers.contains(&chat_id),
                PeerBucket::Include => current.include_peers.contains(&chat_id),
                PeerBucket::Exclude => current.exclude_peers.contains(&chat_id),
            };
            key((chat_id.stable_key(), bucket as u8), || {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .background(if selected {
                            palette.accent_soft
                        } else {
                            palette.surface
                        })
                        .rounded_corners(10.0)
                        .height_in(44.0, f32::INFINITY)
                        .test_tag(format!("folder-peer-{}", chat_id.stable_key()))
                        .toggleable(
                            selected,
                            Some(label.clone()),
                            Some(cranpose::SemanticsWidgetRole::Checkbox),
                            move |_| {
                                draft.update(|d| toggle_peer_in_bucket(d, chat_id, bucket));
                            },
                        )
                        .padding_symmetric(10.0, 6.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        crate::widgets::CheckMark(
                            selected,
                            if selected {
                                palette.accent_text
                            } else {
                                palette.text_muted
                            },
                        );
                        TextWithOptions(
                            label.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                    },
                );
            });
        }
    }

    if !title_valid || !current.has_inclusion() {
        let hint = if !title_valid {
            format!("Enter a folder name (1–{MAX_FOLDER_TITLE_CHARS} characters).")
        } else {
            "Select at least one chat type or specific chat to include.".to_owned()
        };
        Text(
            hint,
            Modifier::empty().test_tag("folder-validation-hint"),
            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
        );
    }

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let cancel_btn = std::rc::Rc::clone(&cancel_cb);
            let save_btn = std::rc::Rc::clone(&save_cb);
            let title_save = title_state;
            PillButton(
                "Cancel".to_owned(),
                palette.surface,
                palette.text_secondary,
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("folder-editor-cancel"),
                move || cancel_btn(),
            );
            PillButtonEnabled(
                "Save folder".to_owned(),
                palette.accent,
                palette.text_on_accent,
                can_save,
                Modifier::empty().weight(1.0).test_tag("folder-editor-save"),
                move || {
                    let mut final_rule = draft.get_non_reactive();
                    final_rule.title = title_save.text();
                    final_rule.normalize();
                    save_btn(final_rule);
                },
            );
        },
    );
}

#[composable]
fn RuleToggleChip(
    label: &'static str,
    tag: &'static str,
    active: bool,
    palette: CrangramPalette,
    on_toggle: impl Fn() + 'static,
) {
    crate::widgets::CheckPill(
        label.to_owned(),
        active,
        if active {
            palette.accent
        } else {
            palette.surface
        },
        if active {
            palette.text_on_accent
        } else {
            palette.text_primary
        },
        Modifier::empty().test_tag(tag),
        on_toggle,
    );
}

fn toggle_peer_in_bucket(rule: &mut FolderRule, chat: ChatId, bucket: PeerBucket) {
    let target = match bucket {
        PeerBucket::Pinned => &mut rule.pinned_peers,
        PeerBucket::Include => &mut rule.include_peers,
        PeerBucket::Exclude => &mut rule.exclude_peers,
    };
    if let Some(pos) = target.iter().position(|&id| id == chat) {
        target.remove(pos);
        return;
    }
    // Keep peer lists cleanly disjoint across pinned, included, and excluded buckets.
    rule.pinned_peers.retain(|&id| id != chat);
    rule.include_peers.retain(|&id| id != chat);
    rule.exclude_peers.retain(|&id| id != chat);
    match bucket {
        PeerBucket::Pinned => rule.pinned_peers.push(chat),
        PeerBucket::Include => rule.include_peers.push(chat),
        PeerBucket::Exclude => rule.exclude_peers.push(chat),
    }
}

fn rule_summary(rule: &FolderRule) -> String {
    let mut parts = Vec::new();
    if rule.is_chatlist {
        parts.push("Shared folder".to_owned());
    }
    if rule.contacts {
        parts.push("Contacts".to_owned());
    }
    if rule.non_contacts {
        parts.push("Non-contacts".to_owned());
    }
    if rule.groups {
        parts.push("Groups".to_owned());
    }
    if rule.broadcasts {
        parts.push("Channels".to_owned());
    }
    if rule.bots {
        parts.push("Bots".to_owned());
    }
    if !rule.pinned_peers.is_empty() {
        parts.push(format!("{} pinned", rule.pinned_peers.len()));
    }
    if !rule.include_peers.is_empty() {
        parts.push(format!("+{} chats", rule.include_peers.len()));
    }
    if !rule.exclude_peers.is_empty() {
        parts.push(format!("-{} excluded", rule.exclude_peers.len()));
    }
    if parts.is_empty() {
        "Custom filter".to_owned()
    } else {
        parts.join(" · ")
    }
}
