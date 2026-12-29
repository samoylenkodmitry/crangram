// Client runtime for cooperative account data export (JSON/HTML with progress,
// cancellation, and protected-content redaction) and Telegram message-history
// import orchestration (E10).

use std::fmt::Write as _;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, tracked_rpc};
use crate::{
    AccountExportFormat, AccountExportOptions, ChatId, DataPortabilityState, DirtySlices,
    ExportContent, ExportJobPhase, HistoryImportDraft, HistoryImportPhase, HistoryImportPreview,
    MediaExport, SharedBytes, extract_import_head, html_escape, json_escape,
    media::{NewUpload, UploadPayload},
};

#[derive(Clone, Debug)]
struct ActiveExportJob {
    options: AccountExportOptions,
    chat_keys: Vec<i64>,
    next_chat_idx: usize,
    total_steps: usize,
    completed_steps: usize,
    exported_messages: usize,
    protected_omitted: usize,
    profile_chunk: Option<String>,
    contacts_chunk: Option<String>,
    dialogs_chunk: Option<String>,
    message_chunks: Vec<String>,
}

#[derive(Clone, Debug)]
struct PendingImportPayload {
    target_chat: ChatId,
    file_name: String,
    transcript_bytes: Vec<u8>,
    media_count: i32,
    supports_pm: bool,
    supports_group: bool,
    detected_title: Option<String>,
    confirm_text: Option<String>,
    checked_head: bool,
    checked_peer: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DataPortabilityRuntime {
    pub(crate) state: DataPortabilityState,
    active_export: Option<ActiveExportJob>,
    pending_import: Option<PendingImportPayload>,
    import_seq: u64,
}

pub(crate) fn handle_start_export(c: &mut TelegramClient, options: AccountExportOptions) {
    if !options.include_profile
        && !options.include_contacts
        && !options.include_dialogs
        && !options.include_messages
    {
        set_error(c, "Select at least one data section to export.".into());
        return;
    }

    let mut chat_keys: Vec<i64> = if options.include_messages {
        c.messages.keys().copied().collect()
    } else {
        Vec::new()
    };
    chat_keys.sort_unstable();

    let section_steps = usize::from(options.include_profile)
        + usize::from(options.include_contacts)
        + usize::from(options.include_dialogs);
    let total_steps = (section_steps + chat_keys.len()).max(1);

    c.data_portability.active_export = Some(ActiveExportJob {
        options,
        chat_keys,
        next_chat_idx: 0,
        total_steps,
        completed_steps: 0,
        exported_messages: 0,
        protected_omitted: 0,
        profile_chunk: None,
        contacts_chunk: None,
        dialogs_chunk: None,
        message_chunks: Vec::new(),
    });
    c.data_portability.state.export_phase = ExportJobPhase::Running {
        completed: 0,
        total: total_steps,
        current_label: "Preparing export…".into(),
    };
    c.data_portability.state.error = None;
    c.data_portability.state.status_message = Some("Exporting account data…".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn tick_export(c: &mut TelegramClient) {
    let Some(mut job) = c.data_portability.active_export.take() else {
        return;
    };

    if job.options.include_profile && job.profile_chunk.is_none() {
        job.profile_chunk = Some(render_profile_section(c, job.options.format));
        job.completed_steps = job.completed_steps.saturating_add(1);
        update_export_progress(c, job, "Exported account profile");
        return;
    }

    if job.options.include_contacts && job.contacts_chunk.is_none() {
        job.contacts_chunk = Some(render_contacts_section(c, job.options.format));
        job.completed_steps = job.completed_steps.saturating_add(1);
        update_export_progress(c, job, "Exported contacts");
        return;
    }

    if job.options.include_dialogs && job.dialogs_chunk.is_none() {
        job.dialogs_chunk = Some(render_dialogs_section(c, job.options.format));
        job.completed_steps = job.completed_steps.saturating_add(1);
        update_export_progress(c, job, "Exported chats index");
        return;
    }

    if job.next_chat_idx < job.chat_keys.len() {
        let key = job.chat_keys[job.next_chat_idx];
        job.next_chat_idx += 1;
        let (chunk, exported, omitted, title) = render_chat_messages(c, key, job.options.format);
        job.message_chunks.push(chunk);
        job.exported_messages = job.exported_messages.saturating_add(exported);
        job.protected_omitted = job.protected_omitted.saturating_add(omitted);
        job.completed_steps = job.completed_steps.saturating_add(1);
        let label = format!("Exported {title}");
        update_export_progress(c, job, &label);
        return;
    }

    // All steps complete: assemble final bytes and hand off via MediaExport.
    let output = assemble_export_document(&job);
    let bytes = output.into_bytes();
    let bytes_len = bytes.len();
    let file_name = job.options.format.file_name().to_owned();
    c.pending_export = Some(MediaExport {
        file_name: file_name.clone(),
        content: ExportContent::Bytes(SharedBytes::from(bytes)),
    });
    c.data_portability.state.export_phase = ExportJobPhase::Completed {
        file_name: file_name.clone(),
        bytes_len,
        exported_messages: job.exported_messages,
        protected_omitted: job.protected_omitted,
    };
    c.data_portability.state.status_message = Some(format!(
        "Exported {file_name} ({bytes_len} bytes, {} protected omitted).",
        job.protected_omitted
    ));
    c.data_portability.state.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::EXPORT));
}

pub(crate) fn handle_cancel_export(c: &mut TelegramClient) {
    if c.data_portability.active_export.take().is_some() {
        c.data_portability.state.export_phase = ExportJobPhase::Cancelled;
        c.data_portability.state.status_message = Some("Account data export cancelled.".into());
        c.data_portability.state.error = None;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn handle_check_history_import(c: &mut TelegramClient, draft: HistoryImportDraft) {
    if draft.target_chat.is_secret() {
        set_error(
            c,
            "Message history cannot be imported into secret chats.".into(),
        );
        return;
    }
    let head = match extract_import_head(&draft.transcript_bytes) {
        Ok(h) => h,
        Err(msg) => {
            set_error(c, msg.to_owned());
            return;
        }
    };
    let Some(peer) = c.input_peer_for(draft.target_chat) else {
        set_error(c, "Selected destination chat is unavailable.".into());
        return;
    };
    if !c.link.is_ready() {
        set_error(
            c,
            "Connect to Telegram before checking history import.".into(),
        );
        return;
    }

    c.data_portability.import_seq = c.data_portability.import_seq.wrapping_add(1);
    let seq = c.data_portability.import_seq;
    let file_name = if draft.file_name.trim().is_empty() {
        "_chat.txt".to_owned()
    } else {
        draft.file_name.trim().to_owned()
    };
    c.data_portability.pending_import = Some(PendingImportPayload {
        target_chat: draft.target_chat,
        file_name,
        transcript_bytes: draft.transcript_bytes,
        media_count: draft.media_count.max(0),
        supports_pm: false,
        supports_group: false,
        detected_title: None,
        confirm_text: None,
        checked_head: false,
        checked_peer: false,
    });
    c.data_portability.state.import_phase = HistoryImportPhase::Checking;
    c.data_portability.state.error = None;
    c.data_portability.state.status_message =
        Some("Checking chat transcript compatibility…".into());

    let check_head_req = functions::messages::CheckHistoryImport { import_head: head };
    let check_peer_req = functions::messages::CheckHistoryImportPeer { peer };
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &check_head_req,
        PendingRpc::CheckHistoryImport { seq },
    );
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &check_peer_req,
        PendingRpc::CheckHistoryImportPeer { seq },
    );
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_history_import_checked(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.data_portability.import_seq {
        return;
    }
    let Ok(parsed) = types::messages::HistoryImportParsed::from_bytes(body) else {
        fail_import(c, "Unsupported or malformed chat history format.".into());
        return;
    };
    if let Some(pending) = &mut c.data_portability.pending_import {
        pending.supports_pm = parsed.pm;
        pending.supports_group = parsed.group;
        pending.detected_title = parsed.title;
        pending.checked_head = true;
    }
    maybe_advance_import_to_confirm(c);
}

pub(crate) fn on_history_import_peer_checked(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.data_portability.import_seq {
        return;
    }
    let Ok(checked) = types::messages::CheckedHistoryImportPeer::from_bytes(body) else {
        fail_import(
            c,
            "Unexpected peer eligibility response from Telegram.".into(),
        );
        return;
    };
    if let Some(pending) = &mut c.data_portability.pending_import {
        pending.confirm_text =
            (!checked.confirm_text.trim().is_empty()).then_some(checked.confirm_text);
        pending.checked_peer = true;
    }
    maybe_advance_import_to_confirm(c);
}

pub(crate) fn handle_confirm_history_import(c: &mut TelegramClient) {
    let Some(pending) = c.data_portability.pending_import.clone() else {
        return;
    };
    if !matches!(
        c.data_portability.state.import_phase,
        HistoryImportPhase::ReadyToConfirm(_)
    ) {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to upload history import.".into());
        return;
    }
    c.data_portability.import_seq = c.data_portability.import_seq.wrapping_add(1);
    let seq = c.data_portability.import_seq;
    let total_bytes = pending.transcript_bytes.len();
    let upload = NewUpload {
        file_name: pending.file_name,
        bytes: pending.transcript_bytes,
        payload: UploadPayload::HistoryImport {
            seq,
            target_chat: pending.target_chat,
            media_count: pending.media_count,
        },
    };
    if let Err(err) = c.media.enqueue_upload(upload) {
        fail_import(c, err.to_string());
        return;
    }
    c.data_portability.state.import_phase = HistoryImportPhase::Uploading { total_bytes };
    c.data_portability.state.error = None;
    c.data_portability.state.status_message = Some("Uploading chat transcript…".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_history_import_file_uploaded(
    c: &mut TelegramClient,
    seq: u64,
    target_chat: ChatId,
    media_count: i32,
    input_file: enums::InputFile,
) {
    if seq != c.data_portability.import_seq {
        return;
    }
    let Some(peer) = c.input_peer_for(target_chat) else {
        fail_import(c, "Destination chat became unavailable.".into());
        return;
    };
    let req = functions::messages::InitHistoryImport {
        peer,
        file: input_file,
        media_count,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::InitHistoryImport { seq, target_chat },
    ) {
        fail_import(c, err);
        return;
    }
    c.data_portability.state.status_message = Some("Initializing history import…".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_history_import_upload_failed(c: &mut TelegramClient, seq: u64) {
    if seq != c.data_portability.import_seq {
        return;
    }
    fail_import(c, "Failed to upload chat transcript.".into());
}

pub(crate) fn on_history_import_initialized(
    c: &mut TelegramClient,
    seq: u64,
    target_chat: ChatId,
    body: &[u8],
) {
    if seq != c.data_portability.import_seq {
        return;
    }
    let Ok(initialized) = types::messages::HistoryImport::from_bytes(body) else {
        fail_import(
            c,
            "Unexpected history import init reply from Telegram.".into(),
        );
        return;
    };
    let Some(peer) = c.input_peer_for(target_chat) else {
        fail_import(c, "Destination chat became unavailable.".into());
        return;
    };
    let import_id = initialized.id;
    c.data_portability.state.import_phase = HistoryImportPhase::Starting { import_id };
    let req = functions::messages::StartHistoryImport { peer, import_id };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::StartHistoryImport {
            seq,
            target_chat,
            import_id,
        },
    ) {
        fail_import(c, err);
        return;
    }
    c.data_portability.state.status_message = Some("Starting history import on Telegram…".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_history_import_started(
    c: &mut TelegramClient,
    seq: u64,
    target_chat: ChatId,
    import_id: i64,
) {
    if seq != c.data_portability.import_seq {
        return;
    }
    c.data_portability.pending_import = None;
    c.data_portability.state.import_phase = HistoryImportPhase::Completed {
        target_chat,
        import_id,
    };
    c.data_portability.state.error = None;
    c.data_portability.state.status_message = Some("Message history import started.".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_cancel_history_import(c: &mut TelegramClient) {
    c.data_portability.import_seq = c.data_portability.import_seq.wrapping_add(1);
    c.data_portability.pending_import = None;
    c.data_portability.state.import_phase = HistoryImportPhase::Cancelled;
    c.data_portability.state.error = None;
    c.data_portability.state.status_message = Some("History import cancelled.".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    fail_import(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let was_active = !matches!(
        c.data_portability.state.import_phase,
        HistoryImportPhase::Idle
            | HistoryImportPhase::Completed { .. }
            | HistoryImportPhase::Cancelled
    );
    c.data_portability.import_seq = c.data_portability.import_seq.wrapping_add(1);
    if was_active {
        c.data_portability.pending_import = None;
        c.data_portability.state.import_phase = HistoryImportPhase::Idle;
        set_error(c, "Disconnected during history import.".into());
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.data_portability = DataPortabilityRuntime::default();
}

fn maybe_advance_import_to_confirm(c: &mut TelegramClient) {
    let Some(pending) = c.data_portability.pending_import.as_ref() else {
        return;
    };
    if !pending.checked_head || !pending.checked_peer {
        return;
    }
    let preview = HistoryImportPreview {
        target_chat: pending.target_chat,
        file_name: pending.file_name.clone(),
        supports_pm: pending.supports_pm,
        supports_group: pending.supports_group,
        detected_title: pending.detected_title.clone(),
        confirm_text: pending.confirm_text.clone(),
    };
    c.data_portability.state.import_phase = HistoryImportPhase::ReadyToConfirm(preview);
    c.data_portability.state.error = None;
    c.data_portability.state.status_message =
        Some("Transcript verified. Confirm to import.".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn update_export_progress(c: &mut TelegramClient, job: ActiveExportJob, label: &str) {
    let completed = job.completed_steps;
    let total = job.total_steps;
    c.data_portability.active_export = Some(job);
    c.data_portability.state.export_phase = ExportJobPhase::Running {
        completed,
        total,
        current_label: label.to_owned(),
    };
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn render_profile_section(c: &TelegramClient, fmt: AccountExportFormat) -> String {
    let uid = c.session.user_id.unwrap_or(0);
    let user = c.users.get(&uid);
    let name = user.map_or_else(String::new, crate::updates::UserRecord::display_name);
    let username = user.and_then(|u| u.username.as_deref()).unwrap_or_default();
    let phone = user.and_then(|u| u.phone.as_deref()).unwrap_or_default();
    match fmt {
        AccountExportFormat::Json => format!(
            "\"profile\":{{\"user_id\":{uid},\"name\":{},\"username\":{},\"phone\":{}}}",
            json_escape(&name),
            json_escape(username),
            json_escape(phone),
        ),
        AccountExportFormat::Html => format!(
            "<section><h2>Profile</h2><p>ID: {uid} · {} (@{})</p></section>",
            html_escape(&name),
            html_escape(username),
        ),
    }
}

fn render_contacts_section(c: &TelegramClient, fmt: AccountExportFormat) -> String {
    let mut users: Vec<_> = c.users.values().filter(|u| !u.is_self).collect();
    users.sort_by_key(|u| u.id);
    match fmt {
        AccountExportFormat::Json => {
            let mut out = String::from("\"contacts\":[");
            for (idx, u) in users.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    "{{\"id\":{},\"name\":{},\"username\":{}}}",
                    u.id,
                    json_escape(&u.display_name()),
                    json_escape(u.username.as_deref().unwrap_or_default()),
                );
            }
            out.push(']');
            out
        }
        AccountExportFormat::Html => {
            let mut out = String::from("<section><h2>Contacts</h2><ul>");
            for u in users {
                let _ = write!(
                    out,
                    "<li>{} ({})</li>",
                    html_escape(&u.display_name()),
                    u.id
                );
            }
            out.push_str("</ul></section>");
            out
        }
    }
}

fn render_dialogs_section(c: &TelegramClient, fmt: AccountExportFormat) -> String {
    let mut dialogs: Vec<_> = c.dialogs.values().collect();
    dialogs.sort_by_key(|d| d.id.stable_key());
    match fmt {
        AccountExportFormat::Json => {
            let mut out = String::from("\"dialogs\":[");
            for (idx, d) in dialogs.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    "{{\"id\":{},\"title\":{}}}",
                    d.id.stable_key(),
                    json_escape(&d.title),
                );
            }
            out.push(']');
            out
        }
        AccountExportFormat::Html => {
            let mut out = String::from("<section><h2>Chats</h2><ul>");
            for d in dialogs {
                let _ = write!(out, "<li>{}</li>", html_escape(&d.title));
            }
            out.push_str("</ul></section>");
            out
        }
    }
}

fn render_chat_messages(
    c: &TelegramClient,
    chat_key: i64,
    fmt: AccountExportFormat,
) -> (String, usize, usize, String) {
    let title = c
        .dialogs
        .get(&chat_key)
        .map_or_else(|| format!("Chat {chat_key}"), |d| d.title.clone());
    let chat_protected = c
        .dialogs
        .get(&chat_key)
        .map(|d| d.id)
        .is_some_and(|cid| match cid {
            ChatId::Group(id) | ChatId::Channel(id) => {
                c.chats.get(&id).is_some_and(|rec| rec.protected)
            }
            ChatId::Secret(_) => true,
            ChatId::User(_) => false,
        });

    let messages = c.messages.get(&chat_key).map_or(&[][..], Vec::as_slice);
    if chat_protected {
        let omitted = messages.len().max(1);
        let chunk = match fmt {
            AccountExportFormat::Json => format!(
                "{{\"chat_id\":{chat_key},\"title\":{},\"protected\":true,\"messages\":[]}}",
                json_escape(&title),
            ),
            AccountExportFormat::Html => format!(
                "<article><h3>{}</h3><p>Protected content omitted.</p></article>",
                html_escape(&title),
            ),
        };
        return (chunk, 0, omitted, title);
    }

    let mut exported = 0usize;
    let mut omitted = 0usize;
    match fmt {
        AccountExportFormat::Json => {
            let mut out = format!(
                "{{\"chat_id\":{chat_key},\"title\":{},\"messages\":[",
                json_escape(&title),
            );
            for msg in messages {
                if msg.protected {
                    omitted += 1;
                    continue;
                }
                if exported > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    "{{\"id\":{},\"sender\":{},\"text\":{}}}",
                    msg.id,
                    json_escape(&msg.sender_name),
                    json_escape(&msg.text),
                );
                exported += 1;
            }
            out.push_str("]}");
            (out, exported, omitted, title)
        }
        AccountExportFormat::Html => {
            let mut out = format!("<article><h3>{}</h3><ul>", html_escape(&title));
            for msg in messages {
                if msg.protected {
                    omitted += 1;
                    continue;
                }
                let _ = write!(
                    out,
                    "<li><b>{}</b>: {}</li>",
                    html_escape(&msg.sender_name),
                    html_escape(&msg.text),
                );
                exported += 1;
            }
            out.push_str("</ul></article>");
            (out, exported, omitted, title)
        }
    }
}

fn assemble_export_document(job: &ActiveExportJob) -> String {
    match job.options.format {
        AccountExportFormat::Json => {
            let mut parts = Vec::new();
            if let Some(p) = &job.profile_chunk {
                parts.push(p.clone());
            }
            if let Some(ct) = &job.contacts_chunk {
                parts.push(ct.clone());
            }
            if let Some(dl) = &job.dialogs_chunk {
                parts.push(dl.clone());
            }
            if job.options.include_messages {
                parts.push(format!("\"chats\":[{}]", job.message_chunks.join(",")));
            }
            format!("{{{}}}", parts.join(","))
        }
        AccountExportFormat::Html => {
            let mut out = String::from(
                "<!doctype html><html><head><meta charset=\"utf-8\"><title>CranGram Export</title></head><body><h1>CranGram Account Export</h1>",
            );
            if let Some(p) = &job.profile_chunk {
                out.push_str(p);
            }
            if let Some(ct) = &job.contacts_chunk {
                out.push_str(ct);
            }
            if let Some(dl) = &job.dialogs_chunk {
                out.push_str(dl);
            }
            if job.options.include_messages {
                out.push_str("<section><h2>Messages</h2>");
                for chunk in &job.message_chunks {
                    out.push_str(chunk);
                }
                out.push_str("</section>");
            }
            out.push_str("</body></html>");
            out
        }
    }
}

fn fail_import(c: &mut TelegramClient, message: String) {
    c.data_portability.pending_import = None;
    c.data_portability.state.import_phase = HistoryImportPhase::Idle;
    set_error(c, message);
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.data_portability.state.error = Some(message);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
