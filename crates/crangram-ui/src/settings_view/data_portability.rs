// Liquid Glass Export & Import settings dialog: JSON/HTML account data export
// with live progress and cancellation, plus Telegram message-history import flow (E10).

use std::sync::Arc;

use crangram_client::{
    AccountExportFormat, AccountExportOptions, ChatId, DataPortabilityState, ExportJobPhase,
    HistoryImportDraft, HistoryImportPhase,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextFieldState, VerticalAlignment, composable, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use super::offline_export_viewer::OfflineExportBrowserSection;
use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::DataPortabilityViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn DataPortabilityDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    ViewModelStoreOwner(move || {
        let vm = viewModel("data-portability-settings", move |scope| {
            DataPortabilityViewModel::new(scope, services.get().telegram.clone())
        });
        let state = vm.get().state().collectAsStateWithLifecycle().get();
        let dialogs = services
            .get()
            .telegram
            .dialogs()
            .collectAsStateWithLifecycle()
            .get();
        let target_chats: Vec<(ChatId, String)> = dialogs
            .dialogs
            .iter()
            .filter(|d| !d.id.is_secret())
            .take(8)
            .map(|d| (d.id, d.title.clone()))
            .collect();
        DataPortabilityBody(state, target_chats, vm, palette, on_close);
    });
}

#[composable]
fn DataPortabilityBody(
    state: Arc<DataPortabilityState>,
    target_chats: Vec<(ChatId, String)>,
    vm: Handle<DataPortabilityViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let format = rememberMutableStateOf(|| AccountExportFormat::Json);
    let inc_profile = rememberMutableStateOf(|| true);
    let inc_contacts = rememberMutableStateOf(|| true);
    let inc_dialogs = rememberMutableStateOf(|| true);
    let inc_messages = rememberMutableStateOf(|| true);
    let selected_chat = rememberMutableStateOf(|| target_chats.first().map(|(id, _)| *id));
    let transcript_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let chats = target_chats.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let chats = chats.clone();
            let close_btn = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(310.0, 480.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(380.0, 680.0)
                .padding(16.0)
                .test_tag("data-portability-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_row = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_row.clone();
                            Text(
                                "Export & History Import",
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("portability-close"),
                                move || c.call(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("portability-error"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    } else if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("portability-status"),
                            text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    let st_scroll = Arc::clone(&state);
                    let chats_scroll = chats.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let st = Arc::clone(&st_scroll);
                            let chats_inner = chats_scroll.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 0.0, 10.0, 0.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                                move || {
                                    AccountExportSection(
                                        st.export_phase.clone(),
                                        ExportControls {
                                            format,
                                            inc_profile,
                                            inc_contacts,
                                            inc_dialogs,
                                            inc_messages,
                                        },
                                        vm,
                                        palette,
                                    );
                                    GlassHairline(palette, 2.0, 2.0);
                                    OfflineExportBrowserSection(
                                        st.last_export_json.clone(),
                                        palette,
                                    );
                                    GlassHairline(palette, 2.0, 2.0);
                                    HistoryImportSection(
                                        st.import_phase.clone(),
                                        chats_inner.clone(),
                                        selected_chat,
                                        transcript_field,
                                        vm,
                                        palette,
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
        });
    });
}

#[derive(Clone, Copy, PartialEq)]
struct ExportControls {
    format: cranpose::prelude::MutableState<AccountExportFormat>,
    inc_profile: cranpose::prelude::MutableState<bool>,
    inc_contacts: cranpose::prelude::MutableState<bool>,
    inc_dialogs: cranpose::prelude::MutableState<bool>,
    inc_messages: cranpose::prelude::MutableState<bool>,
}

#[composable]
fn AccountExportSection(
    phase: ExportJobPhase,
    controls: ExportControls,
    vm: Handle<DataPortabilityViewModel>,
    palette: CrangramPalette,
) {
    let running = matches!(phase, ExportJobPhase::Running { .. });
    let cur_fmt = controls.format.get();

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Account Data Export",
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for (fmt, tag) in [
                        (AccountExportFormat::Json, "export-fmt-json"),
                        (AccountExportFormat::Html, "export-fmt-html"),
                    ] {
                        let sel = cur_fmt == fmt;
                        PillButton(
                            fmt.label().to_owned(),
                            if sel { palette.accent } else { palette.surface },
                            if sel {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().weight(1.0).test_tag(tag),
                            move || controls.format.set(fmt),
                        );
                    }
                },
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    let p = controls.inc_profile.get();
                    let ct = controls.inc_contacts.get();
                    PillButton(
                        if p { "Profile: ON" } else { "Profile: OFF" }.to_owned(),
                        if p {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        palette.text_primary,
                        Modifier::empty().weight(1.0).test_tag("export-inc-profile"),
                        move || controls.inc_profile.set(!p),
                    );
                    PillButton(
                        if ct { "Contacts: ON" } else { "Contacts: OFF" }.to_owned(),
                        if ct {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        palette.text_primary,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("export-inc-contacts"),
                        move || controls.inc_contacts.set(!ct),
                    );
                },
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    let dl = controls.inc_dialogs.get();
                    let ms = controls.inc_messages.get();
                    PillButton(
                        if dl { "Chats: ON" } else { "Chats: OFF" }.to_owned(),
                        if dl {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        palette.text_primary,
                        Modifier::empty().weight(1.0).test_tag("export-inc-dialogs"),
                        move || controls.inc_dialogs.set(!dl),
                    );
                    PillButton(
                        if ms { "Messages: ON" } else { "Messages: OFF" }.to_owned(),
                        if ms {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        palette.text_primary,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("export-inc-messages"),
                        move || controls.inc_messages.set(!ms),
                    );
                },
            );

            match &phase {
                ExportJobPhase::Running {
                    completed,
                    total,
                    current_label,
                } => {
                    Text(
                        format!("{current_label} ({completed}/{total})"),
                        Modifier::empty().test_tag("export-progress"),
                        text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                }
                ExportJobPhase::Completed {
                    file_name,
                    bytes_len,
                    exported_messages,
                    protected_omitted,
                } => {
                    Text(
                        format!(
                            "Ready: {file_name} ({bytes_len} B · {exported_messages} msgs · {protected_omitted} protected omitted)"
                        ),
                        Modifier::empty().test_tag("export-completed"),
                        text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                    );
                }
                ExportJobPhase::Cancelled => {
                    Text(
                        "Export cancelled.",
                        Modifier::empty().test_tag("export-cancelled"),
                        text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                    );
                }
                ExportJobPhase::Idle => {}
            }

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    PillButtonEnabled(
                        if running {
                            "Exporting…"
                        } else {
                            "Start Export"
                        }
                        .to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !running,
                        Modifier::empty().weight(1.0).test_tag("export-start-btn"),
                        move || {
                            vm.get().on_start_export(AccountExportOptions {
                                format: controls.format.get(),
                                include_profile: controls.inc_profile.get(),
                                include_contacts: controls.inc_contacts.get(),
                                include_dialogs: controls.inc_dialogs.get(),
                                include_messages: controls.inc_messages.get(),
                            });
                        },
                    );
                    if running {
                        PillButton(
                            "Cancel Export".to_owned(),
                            palette.surface,
                            palette.danger_red,
                            Modifier::empty().test_tag("export-cancel-btn"),
                            move || vm.get().on_cancel_export(),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn HistoryImportSection(
    phase: HistoryImportPhase,
    chats: Vec<(ChatId, String)>,
    selected_chat: cranpose::prelude::MutableState<Option<ChatId>>,
    transcript_field: TextFieldState,
    vm: Handle<DataPortabilityViewModel>,
    palette: CrangramPalette,
) {
    let busy = matches!(
        phase,
        HistoryImportPhase::Checking
            | HistoryImportPhase::Uploading { .. }
            | HistoryImportPhase::Starting { .. }
    );
    let ready_preview = match &phase {
        HistoryImportPhase::ReadyToConfirm(p) => Some(p.clone()),
        _ => None,
    };

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Import Chat History",
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            if !chats.is_empty() {
                let current_chat = selected_chat.get();
                for (cid, title) in chats.iter().take(4) {
                    let chat_id = *cid;
                    let sel = current_chat == Some(chat_id);
                    let tag = format!("import-target-{}", chat_id.stable_key());
                    PillButton(
                        if sel {
                            format!("✓ {title}")
                        } else {
                            title.clone()
                        },
                        if sel {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        palette.text_primary,
                        Modifier::empty().fill_max_width().test_tag(tag),
                        move || selected_chat.set(Some(chat_id)),
                    );
                }
            }

            StyledTextField(
                transcript_field,
                InputFieldSpec::single_line("Paste chat export transcript text…"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("import-transcript-input"),
                palette,
            );

            if let Some(preview) = ready_preview.clone() {
                let info = preview.confirm_text.clone().unwrap_or_else(|| {
                    format!("Ready to import {} into selected chat.", preview.file_name)
                });
                Text(
                    info,
                    Modifier::empty().test_tag("import-confirm-prompt"),
                    text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                );
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        PillButton(
                            "Confirm Import".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty().weight(1.0).test_tag("import-confirm-btn"),
                            move || vm.get().on_confirm_import(),
                        );
                        PillButton(
                            "Cancel".to_owned(),
                            palette.surface,
                            palette.danger_red,
                            Modifier::empty().test_tag("import-cancel-btn"),
                            move || vm.get().on_cancel_import(),
                        );
                    },
                );
            } else {
                let target = selected_chat.get();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        PillButtonEnabled(
                            if busy {
                                "Importing…"
                            } else {
                                "Check Transcript"
                            }
                            .to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            !busy && target.is_some(),
                            Modifier::empty().weight(1.0).test_tag("import-check-btn"),
                            move || {
                                if let Some(chat) = target {
                                    vm.get().on_check_import(HistoryImportDraft {
                                        target_chat: chat,
                                        file_name: "_chat.txt".to_owned(),
                                        transcript_bytes: transcript_field.text().into_bytes(),
                                        media_count: 0,
                                    });
                                }
                            },
                        );
                        if busy {
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.danger_red,
                                Modifier::empty().test_tag("import-cancel-btn"),
                                move || vm.get().on_cancel_import(),
                            );
                        }
                    },
                );
            }
        },
    );
}
