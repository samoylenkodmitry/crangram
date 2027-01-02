// Liquid Glass Chat Folders manager dialog: create, edit, delete, reorder folders,
// and configure inclusion, exclusion, and pinned-chat rules.

use std::sync::Arc;

use crangram_client::{
    ChatId, DialogSummary, FolderLimits, FolderReceipt, FolderRule, FolderTagColor,
    MAX_FOLDER_TITLE_CHARS,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment,
        composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::SettingsViewModel,
    switch_row::{SwitchLabel, SwitchRow},
    theme::{CrangramPalette, text_style},
    widgets::{
        CrangramVerticalScrollbar, FocusRef, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, glass_modal_modifier, single_line_options,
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
    let limits = dialogs_slice.folder_editor.limits;
    let rules = dialogs_slice.folder_rules;
    let editor = dialogs_slice.folder_editor;
    let all_dialogs = dialogs_slice.dialogs;
    let default_folder_id = dialogs_slice.default_folder_id;
    let editing = rememberMutableStateOf(|| None::<FolderRule>);
    let confirm_delete_id = rememberMutableStateOf(|| None::<i32>);
    let list_scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let scroll = if editing.read(Option::is_some) {
        remember(|| ScrollState::new(0.0)).with(|s| *s)
    } else {
        list_scroll
    };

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

                            if let Some(err) = editor_col.error.clone()
                                && editing.read(Option::is_none)
                            {
                                Text(
                                    err,
                                    Modifier::empty()
                                        .test_tag("folder-manager-error")
                                        .live_region(cranpose::LiveRegionMode::Assertive),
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
                                    FolderFormSettings {
                                        busy: editor_col.busy,
                                        scroll,
                                        colors_enabled: premium && editor_col.tags_enabled,
                                        saved: editor_col.saved,
                                        error: editor_col.error.clone(),
                                        limits,
                                        rules: Arc::clone(&rules_col),
                                    },
                                    palette,
                                    editing,
                                    move |original, saved| vm.get().on_save_folder(original, saved),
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
                                    FolderListSettings {
                                        limits,
                                        busy: editor_col.busy,
                                        default_folder_id,
                                        all_chats_position: premium
                                            .then_some(editor_col.all_chats_position),
                                    },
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

#[derive(Clone, Copy, PartialEq)]
struct FolderListSettings {
    limits: FolderLimits,
    busy: bool,
    default_folder_id: Option<i32>,
    all_chats_position: Option<usize>,
}

#[composable]
fn FolderListSection(
    rules: Arc<[FolderRule]>,
    settings: FolderListSettings,
    confirm_delete_id: cranpose::prelude::MutableState<Option<i32>>,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
    on_edit: impl Fn(FolderRule) + 'static,
) {
    let FolderListSettings {
        limits,
        busy,
        default_folder_id,
        all_chats_position,
    } = settings;
    let edit_cb = std::rc::Rc::new(on_edit);
    let create_cb = std::rc::Rc::clone(&edit_cb);
    let can_create = limits.can_create(rules.len());
    if let Some(max) = limits.folders {
        let label = if can_create {
            format!("{} of {max} folders", rules.len())
        } else {
            format!("Folder limit reached · {} of {max}", rules.len())
        };
        Text(
            label,
            Modifier::empty().test_tag("folder-capacity"),
            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    PillButtonEnabled(
        "Create new folder".to_owned(),
        palette.accent,
        palette.text_on_accent,
        !busy && can_create,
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

    let mut default_choices = Vec::with_capacity(rules.len() + 2);
    if all_chats_position.is_some() || default_folder_id == Some(0) {
        default_choices.push((None, "Follow Telegram folder order".to_owned()));
        default_choices.push((Some(0), "All Chats".to_owned()));
    } else {
        default_choices.push((None, "All Chats".to_owned()));
    }
    default_choices.extend(rules.iter().map(|r| (Some(r.id), r.tab_title())));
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
                "This choice applies only to this device.",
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
                    choice_label.clone(),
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
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(tag)
                        .content_description(choice_label)
                        .semantics(move |config| {
                            config.role = Some(cranpose::SemanticsWidgetRole::RadioButton);
                            config.selected = Some(selected);
                        }),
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

    let mut ordered: Vec<_> = rules.iter().map(Some).collect();
    if let Some(position) = all_chats_position {
        ordered.insert(position.min(ordered.len()), None);
    }
    let order_ids: Arc<[i32]> = ordered
        .iter()
        .map(|rule| rule.map_or(0, |r| r.id))
        .collect();
    let count = ordered.len();
    for (idx, rule) in ordered.into_iter().enumerate() {
        let id = order_ids[idx];
        let (title, summary) = match rule {
            Some(rule) => (rule.tab_title(), rule_summary(rule)),
            None => (
                "All Chats".to_owned(),
                "Move this tab to change the order on all devices.".to_owned(),
            ),
        };
        let rule_edit = rule.cloned();
        let edit_row = std::rc::Rc::clone(&edit_cb);
        let ids = Arc::clone(&order_ids);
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
                    let order = Arc::clone(&ids);
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            if let Some(rule_click) = rule_btn.clone() {
                                let edit_click = std::rc::Rc::clone(&edit_btn);
                                PillButtonEnabled(
                                    "Edit".to_owned(),
                                    palette.reaction_bg,
                                    palette.accent_text,
                                    !busy,
                                    Modifier::empty().test_tag(format!("folder-edit-{id}")),
                                    move || edit_click(rule_click.clone()),
                                );
                            }
                            if idx > 0 {
                                let mut swapped = order.to_vec();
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
                                let mut swapped = order.to_vec();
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
                            if rule_btn.is_none() {
                                return;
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

#[derive(Clone, PartialEq)]
struct FolderSubmission {
    before: Option<FolderReceipt>,
    rule: FolderRule,
}

impl FolderSubmission {
    fn confirmation(&self, saved: Option<FolderReceipt>) -> Option<FolderReceipt> {
        saved.filter(|r| Some(*r) != self.before && (self.rule.id == 0 || self.rule.id == r.id))
    }
}

#[derive(Clone, PartialEq)]
struct FolderFormSettings {
    busy: bool,
    scroll: ScrollState,
    saved: Option<FolderReceipt>,
    error: Option<String>,
    colors_enabled: bool,
    limits: FolderLimits,
    rules: Arc<[FolderRule]>,
}

#[composable]
fn FolderEditorForm(
    initial: FolderRule,
    dialogs: Arc<[DialogSummary]>,
    settings: FolderFormSettings,
    palette: CrangramPalette,
    editing: cranpose::MutableState<Option<FolderRule>>,
    on_save: impl Fn(Option<Arc<FolderRule>>, FolderRule) + 'static,
) {
    let FolderFormSettings {
        busy,
        scroll,
        saved,
        error,
        colors_enabled,
        limits,
        rules,
    } = settings;
    let title_state = remember(|| TextFieldState::new(initial.title.clone())).with(|s| *s);
    let original = rememberMutableStateOf(|| (initial.id != 0).then(|| Arc::new(initial.clone())));
    let draft = rememberMutableStateOf(move || initial);
    let submitted = rememberMutableStateOf(|| None::<FolderSubmission>);
    let title_focus = remember(FocusRef::new).with(Clone::clone);
    let active_bucket = rememberMutableStateOf(|| PeerBucket::Include);
    let attempted = rememberMutableStateOf(|| false);
    let save_cb = std::rc::Rc::new(on_save);

    // Only a confirmed save may dismiss this form. A later keystroke belongs to the next edit.
    let latest = Arc::clone(&rules);
    let failed = error.is_some();
    LaunchedEffect((saved, busy, failed), async move |_| {
        if busy {
            return;
        }
        let Some(sent) = submitted.get_non_reactive() else {
            return;
        };
        if failed {
            submitted.set(None);
            return;
        }
        let Some(receipt) = sent.confirmation(saved) else {
            return;
        };
        let Some(confirmed) = latest.iter().find(|r| r.id == receipt.id) else {
            return;
        };
        submitted.set(None);
        let mut now = draft.get_non_reactive();
        now.title = title_state.text();
        now.normalize();
        if now == sent.rule {
            editing.set(None);
        } else {
            attempted.set(false);
            editing.set(Some(confirmed.clone()));
            original.set(Some(Arc::new(confirmed.clone())));
            draft.update(|rule| rule.id = receipt.id);
        }
    });

    let current = draft.get();
    let title_text = title_state.text();
    let trimmed_len = title_text.trim().chars().count();
    let title_valid = trimmed_len > 0 && trimmed_len <= MAX_FOLDER_TITLE_CHARS;
    let previous = rules.iter().find(|r| r.id == current.id);
    let confirming = submitted.read(|pending| {
        pending
            .as_ref()
            .and_then(|p| p.confirmation(saved))
            .is_some()
    });
    let stale = !confirming && original.read(|base| base.as_deref() != previous);
    let issue = if current.id == 0 && !limits.can_create(rules.len()) {
        Some("The account has reached its chat folder limit.".to_owned())
    } else {
        limits.violation(&current, previous)
    };
    let can_save =
        !busy && !confirming && !stale && title_valid && current.has_inclusion() && issue.is_none();

    if stale {
        // Keep the draft and the title field mounted while the user compares versions.
        let focus_after_reload = title_focus.clone();
        let focus_after_copy = title_focus.clone();
        FolderConflict(
            previous.cloned().map(Arc::new),
            !current.is_chatlist && limits.can_create(rules.len()),
            busy,
            scroll,
            palette,
            move |remote| {
                submitted.set(None);
                attempted.set(false);
                title_state.set_text(&remote.title);
                draft.set(remote.as_ref().clone());
                original.set(Some(remote));
                focus_after_reload.request_focus();
            },
            move || {
                submitted.set(None);
                original.set(None);
                attempted.set(false);
                draft.update(FolderRule::make_copy);
                editing.set(Some(draft.get_non_reactive()));
                focus_after_copy.request_focus();
            },
        );
    }

    Text(
        format!("Folder name ({trimmed_len}/{MAX_FOLDER_TITLE_CHARS})"),
        Modifier::empty(),
        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
    );
    StyledTextField(
        title_state,
        InputFieldSpec::single_line("e.g. Work").with_focus(title_focus),
        Modifier::empty()
            .fill_max_width()
            .content_description("Folder name")
            .hint_text(format!("Up to {MAX_FOLDER_TITLE_CHARS} characters"))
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
        SwitchRow(
            SwitchLabel::new("Contacts", "folder-flag-contacts"),
            current.contacts,
            palette,
            move |is_on| draft.update(|rule| rule.contacts = is_on),
        );
        SwitchRow(
            SwitchLabel::new("Non-contacts", "folder-flag-non-contacts"),
            current.non_contacts,
            palette,
            move |is_on| draft.update(|rule| rule.non_contacts = is_on),
        );
        SwitchRow(
            SwitchLabel::new("Groups", "folder-flag-groups"),
            current.groups,
            palette,
            move |is_on| draft.update(|rule| rule.groups = is_on),
        );
        SwitchRow(
            SwitchLabel::new("Channels", "folder-flag-broadcasts"),
            current.broadcasts,
            palette,
            move |is_on| draft.update(|rule| rule.broadcasts = is_on),
        );
        SwitchRow(
            SwitchLabel::new("Bots", "folder-flag-bots"),
            current.bots,
            palette,
            move |is_on| draft.update(|rule| rule.bots = is_on),
        );

        Text(
            "Exclude chat states",
            Modifier::empty(),
            text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
        );
        SwitchRow(
            SwitchLabel::new("Exclude muted", "folder-flag-exclude-muted"),
            current.exclude_muted,
            palette,
            move |is_on| draft.update(|rule| rule.exclude_muted = is_on),
        );
        SwitchRow(
            SwitchLabel::new("Exclude read", "folder-flag-exclude-read"),
            current.exclude_read,
            palette,
            move |is_on| draft.update(|rule| rule.exclude_read = is_on),
        );
        SwitchRow(
            SwitchLabel::new("Exclude archived", "folder-flag-exclude-archived"),
            current.exclude_archived,
            palette,
            move |is_on| draft.update(|rule| rule.exclude_archived = is_on),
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
    let mut usage = Vec::new();
    if let Some(max) = limits.pins {
        usage.push(format!("{pinned_count}/{max} pinned"));
    }
    if let Some(max) = limits.chats {
        usage.push(format!(
            "{}/{max} included with pins",
            pinned_count + include_count
        ));
        if !current.is_chatlist {
            usage.push(format!("{exclude_count}/{max} excluded"));
        }
    }
    if !usage.is_empty() {
        Text(
            usage.join(" · "),
            Modifier::empty().test_tag("folder-peer-capacity"),
            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    if let Some(message) = issue {
        Text(
            message,
            Modifier::empty()
                .test_tag("folder-limit-error")
                .live_region(cranpose::LiveRegionMode::Polite),
            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
        );
    }
    PeerTabs(&current, bucket, active_bucket, palette);

    let mut cloud_dialogs = dialogs.iter().filter(|d| !d.id.is_secret()).peekable();
    if cloud_dialogs.peek().is_none() {
        Text(
            "No cloud chats loaded yet.",
            Modifier::empty(),
            text_style(12.0, FontWeight::NORMAL, palette.text_muted),
        );
    } else {
        for dialog in cloud_dialogs {
            let chat_id = dialog.id;
            let label = dialog.title.clone();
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

    if let Some(message) = error.filter(|_| !stale && attempted.get()) {
        Text(
            message,
            Modifier::empty()
                .test_tag("folder-save-error")
                .live_region(cranpose::LiveRegionMode::Assertive),
            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
        );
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
            let save_btn = std::rc::Rc::clone(&save_cb);
            let title_save = title_state;
            PillButton(
                "Cancel".to_owned(),
                palette.surface,
                palette.text_secondary,
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("folder-editor-cancel"),
                move || editing.set(None),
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
                    attempted.set(true);
                    submitted.set(Some(FolderSubmission {
                        before: saved,
                        rule: final_rule.clone(),
                    }));
                    save_btn(original.get_non_reactive(), final_rule);
                },
            );
        },
    );
}

#[composable]
fn FolderConflict(
    latest: Option<Arc<FolderRule>>,
    can_copy: bool,
    busy: bool,
    scroll: ScrollState,
    palette: CrangramPalette,
    reload: impl Fn(Arc<FolderRule>) + 'static,
    copy: impl Fn() + 'static,
) {
    let focus = remember(FocusRef::new).with(Clone::clone);
    let heading = if latest.is_some() {
        "Folder changed on another device"
    } else {
        "Folder deleted on another device"
    };
    Text(
        heading,
        Modifier::empty()
            .fill_max_width()
            .test_tag("folder-conflict")
            .heading()
            .live_region(cranpose::LiveRegionMode::Assertive)
            .focus_requester(focus.as_requester())
            .focusable(),
        text_style(15.0, FontWeight::SEMI_BOLD, palette.text_primary),
    );
    // Announce the conflict once. Avoid moving focus to a destructive action.
    LaunchedEffect((), async move |_| {
        scroll.scroll_to(0.0);
        focus.request_focus();
    });
    if let Some(remote) = latest {
        Text(
            format!(
                "{} · {}. Loading this version replaces your draft.",
                remote.tab_title(),
                rule_summary(&remote)
            ),
            Modifier::empty().test_tag("folder-remote-summary"),
            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
        );
        PillButtonEnabled(
            "Load latest version".into(),
            palette.surface,
            palette.accent_text,
            !busy,
            Modifier::empty()
                .fill_max_width()
                .content_description("Load latest version and discard local edits")
                .test_tag("folder-reload"),
            move || reload(Arc::clone(&remote)),
        );
    }
    if can_copy {
        PillButtonEnabled(
            "Keep as new folder".into(),
            palette.surface,
            palette.accent_text,
            !busy,
            Modifier::empty()
                .fill_max_width()
                .content_description("Keep local edits in a new folder draft")
                .test_tag("folder-save-copy"),
            copy,
        );
    }
}

#[composable]
fn PeerTabs(
    current: &FolderRule,
    bucket: PeerBucket,
    active: cranpose::MutableState<PeerBucket>,
    palette: CrangramPalette,
) {
    let tabs = [
        (
            PeerBucket::Pinned,
            "Pinned",
            "folder-bucket-pinned",
            current.pinned_peers.len(),
        ),
        (
            PeerBucket::Include,
            "Include",
            "folder-bucket-include",
            current.include_peers.len(),
        ),
        (
            PeerBucket::Exclude,
            "Exclude",
            "folder-bucket-exclude",
            current.exclude_peers.len(),
        ),
    ];
    let shared = current.is_chatlist;
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for (kind, name, tag, count) in tabs {
                if shared && kind == PeerBucket::Exclude {
                    continue;
                }
                let selected = kind == bucket;
                let label = format!("{name} ({count})");
                PillButton(
                    label.clone(),
                    if selected {
                        palette.accent
                    } else {
                        palette.surface
                    },
                    if selected {
                        palette.text_on_accent
                    } else {
                        palette.text_primary
                    },
                    crate::widgets::tab_modifier(selected)
                        .content_description(label)
                        .test_tag(tag),
                    move || active.set(kind),
                );
            }
        },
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
    if rule.exclude_muted {
        parts.push("Exclude muted".into());
    }
    if rule.exclude_read {
        parts.push("Exclude read".into());
    }
    if rule.exclude_archived {
        parts.push("Exclude archived".into());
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
