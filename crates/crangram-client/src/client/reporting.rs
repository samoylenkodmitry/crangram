//! Telegram Layer 237 spam, message (`messages.report` interactive `ReportResult` tree),
//! and peer (`account.reportPeer` / `messages.reportSpam`) reporting flows.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};

use super::{PendingRpc, TelegramClient, messaging};
use crate::{
    model::{ChatId, DirtySlices},
    reporting::{PeerReportReason, ReportFlow, ReportOption, ReportStep, ReportTarget},
};

const TL_BOOL_TRUE: u32 = 0x9972_75b5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PeerReportKind {
    Peer,
    Spam,
}

fn is_reportable_chat(c: &TelegramClient, chat: ChatId) -> bool {
    if chat.is_secret() {
        return false;
    }
    if let ChatId::User(uid) = chat
        && c.session.user_id == Some(uid)
    {
        return false;
    }
    true
}

fn chat_title(c: &TelegramClient, chat: ChatId) -> String {
    c.dialogs.get(&chat.stable_key()).map_or_else(
        || messaging::dialog_title_for(c, chat),
        |dialog| dialog.title.clone(),
    )
}

fn cancel_pending_reports(c: &mut TelegramClient) {
    c.pending_rpcs.retain(|_, rpc| {
        !matches!(
            rpc,
            PendingRpc::ReportMessages { .. }
                | PendingRpc::ReportPeer { .. }
                | PendingRpc::SponsoredReport(_)
        )
    });
}

pub(crate) fn start_message_report(c: &mut TelegramClient, chat: ChatId, message_ids: Vec<i32>) {
    if !is_reportable_chat(c, chat) {
        return;
    }
    let mut ids: Vec<i32> = message_ids.into_iter().filter(|&id| id > 0).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return;
    }
    cancel_pending_reports(c);
    c.report_history.clear();
    let title = chat_title(c, chat);
    c.report_flow = Some(ReportFlow {
        target: ReportTarget::Messages {
            chat,
            message_ids: ids.clone(),
        },
        title,
        step: ReportStep::Loading,
        can_go_back: false,
        submitting: true,
        error: None,
    });
    send_message_report_rpc(c, chat, ids, Vec::new(), String::new());
}

pub(crate) fn start_peer_report(c: &mut TelegramClient, chat: ChatId) {
    if !is_reportable_chat(c, chat) {
        return;
    }
    cancel_pending_reports(c);
    c.report_history.clear();
    let title = chat_title(c, chat);
    c.report_flow = Some(ReportFlow {
        target: ReportTarget::Peer { chat },
        title,
        step: ReportStep::ChoosePeerReason,
        can_go_back: false,
        submitting: false,
        error: None,
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn choose_option(c: &mut TelegramClient, option: Vec<u8>) {
    if let Some(ReportFlow {
        target: ReportTarget::Sponsored(key),
        ..
    }) = &c.report_flow
    {
        super::sponsored::choose(c, key.clone(), option);
        return;
    }
    let Some((chat, message_ids)) = c.report_flow.as_ref().and_then(|flow| {
        if flow.submitting {
            return None;
        }
        match &flow.target {
            ReportTarget::Messages { chat, message_ids } => Some((*chat, message_ids.clone())),
            ReportTarget::Peer { .. } | ReportTarget::Sponsored(_) => None,
        }
    }) else {
        return;
    };
    send_message_report_rpc(c, chat, message_ids, option, String::new());
}

pub(crate) fn submit_message_comment(c: &mut TelegramClient, option: Vec<u8>, message: String) {
    let trimmed = message.trim().to_owned();
    let Some((chat, message_ids, optional)) = c.report_flow.as_ref().and_then(|flow| {
        if flow.submitting {
            return None;
        }
        let ReportTarget::Messages { chat, message_ids } = &flow.target else {
            return None;
        };
        let ReportStep::AddComment { optional, .. } = &flow.step else {
            return None;
        };
        Some((*chat, message_ids.clone(), *optional))
    }) else {
        return;
    };
    if !optional && trimmed.is_empty() {
        if let Some(flow) = &mut c.report_flow {
            flow.error = Some("Please add details before submitting this report".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    send_message_report_rpc(c, chat, message_ids, option, trimmed);
}

fn send_message_report_rpc(
    c: &mut TelegramClient,
    chat: ChatId,
    message_ids: Vec<i32>,
    option: Vec<u8>,
    message: String,
) {
    if !c.link.is_ready() {
        if let Some(flow) = &mut c.report_flow {
            flow.submitting = false;
            flow.error = Some("Reconnect to send your report".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        if let Some(flow) = &mut c.report_flow {
            flow.submitting = false;
            flow.error = Some("Could not access this chat to submit a report".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    cancel_pending_reports(c);
    let req = functions::messages::Report {
        peer,
        id: message_ids.clone(),
        option,
        message,
    };
    let pending = PendingRpc::ReportMessages { chat, message_ids };
    match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending) {
        Ok(_) => {
            if let Some(flow) = &mut c.report_flow {
                flow.submitting = true;
                flow.error = None;
            }
        }
        Err(reason) => {
            if let Some(flow) = &mut c.report_flow {
                flow.submitting = false;
                flow.error = Some(reason);
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_message_report_result(
    c: &mut TelegramClient,
    chat: ChatId,
    message_ids: &[i32],
    body: &[u8],
) {
    let matches_active = c.report_flow.as_ref().is_some_and(|flow| {
        matches!(
            &flow.target,
            ReportTarget::Messages {
                chat: active_chat,
                message_ids: active_ids,
            } if *active_chat == chat && active_ids.as_slice() == message_ids
        )
    });
    if !matches_active {
        return;
    }
    let Ok(result) = enums::ReportResult::from_bytes(body) else {
        on_message_report_error(
            c,
            chat,
            message_ids,
            &RpcErrorInfo {
                code: 0,
                message: "INVALID_RESPONSE".to_owned(),
            },
        );
        return;
    };
    let Some(flow) = &mut c.report_flow else {
        return;
    };
    flow.submitting = false;
    flow.error = None;
    match result {
        enums::ReportResult::ChooseOption(r) => {
            if matches!(flow.step, ReportStep::ChooseOption { .. }) {
                c.report_history.push(flow.step.clone());
            }
            let options = r
                .options
                .into_iter()
                .map(|opt| ReportOption {
                    text: opt.text,
                    token: opt.option,
                })
                .collect();
            flow.step = ReportStep::ChooseOption {
                title: r.title,
                options,
            };
            flow.can_go_back = !c.report_history.is_empty();
        }
        enums::ReportResult::AddComment(r) => {
            if matches!(flow.step, ReportStep::ChooseOption { .. }) {
                c.report_history.push(flow.step.clone());
            }
            flow.step = ReportStep::AddComment {
                optional: r.optional,
                option: r.option,
            };
            flow.can_go_back = !c.report_history.is_empty();
        }
        enums::ReportResult::Reported(_) => {
            c.report_history.clear();
            flow.can_go_back = false;
            flow.step = ReportStep::Submitted {
                summary: "Report submitted to Telegram.".to_owned(),
            };
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_message_report_error(
    c: &mut TelegramClient,
    chat: ChatId,
    message_ids: &[i32],
    error: &RpcErrorInfo,
) {
    let Some(flow) = &mut c.report_flow else {
        return;
    };
    let matches_active = matches!(
        &flow.target,
        ReportTarget::Messages {
            chat: active_chat,
            message_ids: active_ids,
        } if *active_chat == chat && active_ids.as_slice() == message_ids
    );
    if !matches_active {
        return;
    }
    flow.submitting = false;
    flow.error = Some(friendly_report_error(error));
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn submit_peer_report(
    c: &mut TelegramClient,
    chat: ChatId,
    reason: PeerReportReason,
    message: String,
) {
    if !is_reportable_chat(c, chat) {
        return;
    }
    if c.report_flow.as_ref().is_some_and(|flow| flow.submitting) {
        return;
    }
    ensure_peer_flow(c, chat);
    if !c.link.is_ready() {
        if let Some(flow) = &mut c.report_flow {
            flow.submitting = false;
            flow.error = Some("Reconnect to send your report".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        if let Some(flow) = &mut c.report_flow {
            flow.submitting = false;
            flow.error = Some("Could not access this chat to submit a report".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    cancel_pending_reports(c);
    let req = functions::account::ReportPeer {
        peer,
        reason: reason.to_tl(),
        message: message.trim().to_owned(),
    };
    let pending = PendingRpc::ReportPeer {
        chat,
        kind: PeerReportKind::Peer,
    };
    match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending) {
        Ok(_) => {
            if let Some(flow) = &mut c.report_flow {
                flow.submitting = true;
                flow.error = None;
            }
        }
        Err(reason) => {
            if let Some(flow) = &mut c.report_flow {
                flow.submitting = false;
                flow.error = Some(reason);
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn report_peer_spam(c: &mut TelegramClient, chat: ChatId) {
    if !is_reportable_chat(c, chat) {
        return;
    }
    if c.report_flow.as_ref().is_some_and(|flow| flow.submitting) {
        return;
    }
    ensure_peer_flow(c, chat);
    if !c.link.is_ready() {
        if let Some(flow) = &mut c.report_flow {
            flow.submitting = false;
            flow.error = Some("Reconnect to report spam".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        if let Some(flow) = &mut c.report_flow {
            flow.submitting = false;
            flow.error = Some("Could not access this chat to report spam".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    cancel_pending_reports(c);
    let req = functions::messages::ReportSpam { peer };
    let pending = PendingRpc::ReportPeer {
        chat,
        kind: PeerReportKind::Spam,
    };
    match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending) {
        Ok(_) => {
            if let Some(flow) = &mut c.report_flow {
                flow.submitting = true;
                flow.error = None;
            }
        }
        Err(reason) => {
            if let Some(flow) = &mut c.report_flow {
                flow.submitting = false;
                flow.error = Some(reason);
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn ensure_peer_flow(c: &mut TelegramClient, chat: ChatId) {
    let matches_peer = c
        .report_flow
        .as_ref()
        .is_some_and(|flow| flow.target == ReportTarget::Peer { chat });
    if !matches_peer {
        c.report_history.clear();
        let title = chat_title(c, chat);
        c.report_flow = Some(ReportFlow {
            target: ReportTarget::Peer { chat },
            title,
            step: ReportStep::ChoosePeerReason,
            can_go_back: false,
            submitting: false,
            error: None,
        });
    }
}

pub(crate) fn on_peer_report_result(
    c: &mut TelegramClient,
    chat: ChatId,
    kind: PeerReportKind,
    body: &[u8],
) {
    let Some(flow) = &mut c.report_flow else {
        return;
    };
    if flow.target != (ReportTarget::Peer { chat }) {
        return;
    }
    flow.submitting = false;
    let accepted = body
        .first_chunk::<4>()
        .is_some_and(|chunk| u32::from_le_bytes(*chunk) == TL_BOOL_TRUE);
    if accepted {
        c.report_history.clear();
        flow.can_go_back = false;
        flow.error = None;
        flow.step = ReportStep::Submitted {
            summary: match kind {
                PeerReportKind::Peer => "Peer reported to Telegram.".to_owned(),
                PeerReportKind::Spam => "Reported as spam to Telegram.".to_owned(),
            },
        };
    } else {
        flow.error = Some("Telegram did not accept this report".to_owned());
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_peer_report_error(c: &mut TelegramClient, chat: ChatId, error: &RpcErrorInfo) {
    let Some(flow) = &mut c.report_flow else {
        return;
    };
    if flow.target != (ReportTarget::Peer { chat }) {
        return;
    }
    flow.submitting = false;
    flow.error = Some(friendly_report_error(error));
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn go_back(c: &mut TelegramClient) {
    let Some(prev) = c.report_history.pop() else {
        return;
    };
    cancel_pending_reports(c);
    if let Some(flow) = &mut c.report_flow {
        flow.step = prev;
        flow.submitting = false;
        flow.error = None;
        flow.can_go_back = !c.report_history.is_empty();
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn close(c: &mut TelegramClient) {
    cancel_pending_reports(c);
    c.report_history.clear();
    if c.report_flow.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn disconnect(c: &mut TelegramClient) {
    if let Some(flow) = &mut c.report_flow
        && flow.submitting
    {
        flow.submitting = false;
        flow.error = Some("Connection lost while sending report".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

fn friendly_report_error(error: &RpcErrorInfo) -> String {
    match error.message.as_str() {
        "MESSAGE_ID_INVALID" => "Those messages can no longer be reported".to_owned(),
        "OPTION_INVALID" => "That report option expired. Please choose again".to_owned(),
        "PEER_ID_INVALID" | "CHANNEL_PRIVATE" => {
            "This chat cannot be reported right now".to_owned()
        }
        other if other.starts_with("FLOOD_WAIT_") => {
            "Telegram asked to slow down before sending another report".to_owned()
        }
        _ => format!("Report failed: {}", error.message),
    }
}
