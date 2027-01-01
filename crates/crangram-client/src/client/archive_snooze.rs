//! Client orchestration for archive behavior (`account.getGlobalPrivacySettings` /
//! `account.setGlobalPrivacySettings`), timed mute snooze durations (`account.updateNotifySettings`),
//! and archived unread mention surfacing (`D04`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, format_rpc_error, notify_settings, tracked_rpc};
use crate::{
    ArchiveBehaviorPatch, ArchiveSettingsState, ArchivedMentionSummary, ChatId, DirtySlices,
    SnoozeDuration,
};

pub(crate) fn handle_load_archive_settings(c: &mut TelegramClient) {
    if c.archive_settings.loading {
        return;
    }
    if !c.link.is_ready() {
        c.archive_settings.loading = false;
        c.archive_settings.error = Some("Reconnect to load archive settings".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }

    c.archive_settings.loading = true;
    c.archive_settings.error = None;
    c.archive_settings.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetGlobalPrivacySettings,
        PendingRpc::GetArchiveSettings,
    ) {
        c.archive_settings.loading = false;
        c.archive_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_archive_settings_result(c: &mut TelegramClient, body: &[u8]) {
    c.archive_settings.loading = false;
    let Ok(settings) = types::GlobalPrivacySettings::from_bytes(body) else {
        c.archive_settings.error = Some("Unexpected archive settings reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    apply_global_privacy_settings(c, settings, None);
}

pub(crate) fn on_archive_settings_load_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.archive_settings.loading = false;
    c.archive_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_update_archive_settings(c: &mut TelegramClient, patch: ArchiveBehaviorPatch) {
    if !c.archive_settings.loaded || c.raw_global_privacy.is_none() {
        c.archive_settings.error = Some("Wait for archive settings to finish loading".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    if c.archive_settings.busy {
        c.archive_settings.error =
            Some("Wait for the previous archive setting change to finish".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    if !c.link.is_ready() {
        c.archive_settings.error = Some("Reconnect to save archive settings".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let Some(mut next_settings) = c.raw_global_privacy.clone() else {
        return;
    };
    next_settings.archive_and_mute_new_noncontact_peers =
        patch.archive_and_mute_new_noncontact_peers;
    next_settings.keep_archived_unmuted = patch.keep_archived_unmuted;
    next_settings.keep_archived_folders = patch.keep_archived_folders;
    if let Some(hide_read_marks) = patch.hide_read_marks {
        next_settings.hide_read_marks = hide_read_marks;
    }

    c.archive_settings.busy = true;
    c.archive_settings.error = None;
    c.archive_settings.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::SetGlobalPrivacySettings {
            settings: next_settings,
        },
        PendingRpc::SetArchiveSettings,
    ) {
        c.archive_settings.busy = false;
        c.archive_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_archive_settings_result(c: &mut TelegramClient, body: &[u8]) {
    c.archive_settings.busy = false;
    let Ok(settings) = types::GlobalPrivacySettings::from_bytes(body) else {
        c.archive_settings.error =
            Some("Unexpected archive settings confirmation from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    apply_global_privacy_settings(c, settings, Some("Archive settings updated".into()));
}

pub(crate) fn on_update_archive_settings_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.archive_settings.busy = false;
    c.archive_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_snooze_dialog(
    c: &mut TelegramClient,
    chat: ChatId,
    duration: SnoozeDuration,
    notification: Option<crate::NotificationLink>,
) -> bool {
    if chat.is_secret()
        || c.notify_settings.resetting
        || c.notify_settings.exception_reset_busy == Some(chat)
        || notify_settings::has_pending_update(&c.pending_rpcs, crate::NotifyTarget::Peer(chat))
    {
        return false;
    }
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect to update mute schedule".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return false;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        c.status_banner = Some("Chat peer is unavailable".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return false;
    };
    let now_secs = unix_time_secs() as i32;
    let Some(until) = duration.checked_until(now_secs) else {
        c.status_banner = Some("Choose a shorter mute duration".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return false;
    };
    let target = enums::InputNotifyPeer::InputNotifyPeer(types::InputNotifyPeer { peer });
    let req = super::mutes::request(c, chat, target, until);
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SnoozeDialog {
            chat,
            duration,
            until,
            notification,
        },
    ) {
        c.status_banner = Some(reason);
        c.mark_dirty_slices(DirtySlices::BANNER);
        return false;
    }
    true
}

pub(crate) fn on_snooze_dialog_result(
    c: &mut TelegramClient,
    chat: ChatId,
    duration: SnoozeDuration,
    until: i32,
    notification: Option<crate::NotificationLink>,
    body: &[u8],
) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.status_banner = Some("Telegram declined updating mute duration".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    notify_settings::apply_snooze(c, chat, until);
    if let Some(link) = notification {
        c.posted_alerts.dismiss(link);
    }
    c.status_banner = Some(match duration {
        SnoozeDuration::Off => "Notifications unmuted".into(),
        SnoozeDuration::Custom(_) => {
            crate::format_snooze_label_now(until).unwrap_or_else(|| "Notifications unmuted".into())
        }
        _ => format!("Notifications set to {}", duration.label()),
    });
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

pub(crate) fn on_snooze_dialog_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.status_banner = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(crate) fn archived_mentions(c: &TelegramClient) -> Vec<ArchivedMentionSummary> {
    let mut rows: Vec<ArchivedMentionSummary> = c
        .dialogs
        .values()
        .filter(|d| d.folder_id == 1)
        .filter_map(|d| {
            let count = c
                .dialog_unread_mentions
                .get(&d.id.stable_key())
                .copied()
                .unwrap_or(0);
            (count > 0).then(|| ArchivedMentionSummary {
                chat: d.id,
                title: d.title.clone(),
                unread_mentions_count: count,
                last_date: d.last_date,
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        b.last_date
            .cmp(&a.last_date)
            .then_with(|| b.unread_mentions_count.cmp(&a.unread_mentions_count))
    });
    rows
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.archive_settings.loading || c.archive_settings.busy {
        c.archive_settings.loading = false;
        c.archive_settings.busy = false;
        c.archive_settings.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.archive_settings = ArchiveSettingsState::default();
    c.raw_global_privacy = None;
    c.dialog_unread_mentions.clear();
}

fn apply_global_privacy_settings(
    c: &mut TelegramClient,
    settings: types::GlobalPrivacySettings,
    status: Option<String>,
) {
    c.archive_settings.archive_and_mute_new_noncontact_peers =
        settings.archive_and_mute_new_noncontact_peers;
    c.archive_settings.keep_archived_unmuted = settings.keep_archived_unmuted;
    c.archive_settings.keep_archived_folders = settings.keep_archived_folders;
    c.archive_settings.hide_read_marks = settings.hide_read_marks;
    c.archive_settings.loaded = true;
    c.archive_settings.loading = false;
    c.archive_settings.busy = false;
    c.archive_settings.error = None;
    c.archive_settings.status_message = status;
    c.raw_global_privacy = Some(settings);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
