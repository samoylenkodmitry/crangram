//! Client orchestration for notification category defaults, per-chat notification overrides,
//! notification exceptions, and reset-all confirmation (`C09`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    ChatId, DirtySlices, NotifyCategory, NotifyExceptionEntry, NotifySettingsPatch,
    NotifySettingsSlot, NotifySettingsState, NotifySound, NotifyTarget, PeerNotifyConfig,
    ReactionAlertAudience, ReactionsNotifyConfig, updates::peer_to_chat_id,
};

#[derive(Clone, Debug)]
pub(crate) struct NotifyLoadPending {
    pub(crate) target: NotifyTarget,
    pub(crate) peer_seq: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct NotifyUpdatePending {
    pub(crate) target: NotifyTarget,
    pub(crate) peer_seq: u64,
    pub(crate) next_raw: types::PeerNotifySettings,
}

pub(super) fn resume(c: &mut TelegramClient) {
    for category in NotifyCategory::ALL {
        let slot = c.notify_settings.category(category);
        if !slot.busy && !slot.loading {
            handle_load_category(c, category);
        }
    }
    handle_load_reactions(c);
}

pub(super) fn load_missing(c: &mut TelegramClient) {
    if !c.notify_settings.ringtones_loaded {
        super::ringtones::handle_load_ringtones(c);
    }
    for category in NotifyCategory::ALL {
        if !c.notify_settings.category(category).loaded {
            handle_load_category(c, category);
        }
    }
    if !c.notify_settings.reactions_loaded {
        handle_load_reactions(c);
    }
}

pub(crate) fn handle_load_all_categories(c: &mut TelegramClient) {
    super::ringtones::limits(c);
    for category in NotifyCategory::ALL {
        handle_load_category(c, category);
    }
    handle_load_reactions(c);
}

pub(crate) fn handle_load_reactions(c: &mut TelegramClient) {
    if c.notify_settings.reactions_loading || c.notify_settings.reactions_busy {
        return;
    }
    if !c.link.is_ready() {
        c.notify_settings.error = Some("Reconnect to load reaction alert settings".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.notify_settings.reactions_loading = true;
    c.notify_settings.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetReactionsNotifySettings,
        PendingRpc::GetReactionsNotifySettings,
    ) {
        c.notify_settings.reactions_loading = false;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_update_reactions(c: &mut TelegramClient, config: ReactionsNotifyConfig) {
    if c.notify_settings.reactions_busy {
        return;
    }
    if !c.link.is_ready() {
        c.notify_settings.error = Some("Reconnect to update reaction alert settings".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    discard_pending_reactions(c);
    // A read that started before this edit cannot restore obsolete preferences.
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::GetReactionsNotifySettings));
    c.notify_settings.reactions_loading = false;
    c.notify_settings.reactions_busy = true;
    c.notify_settings.error = None;
    c.notify_settings.status_message = None;
    let settings = encode_reactions_settings(&config);
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::SetReactionsNotifySettings { settings },
        PendingRpc::SetReactionsNotifySettings,
    ) {
        c.notify_settings.reactions_busy = false;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn apply_reactions(c: &mut TelegramClient, next: ReactionsNotifyConfig) {
    if c.notify_settings.reactions != next {
        c.posted_alerts.reactions.forget_posted(|_, _, _| true);
        c.stories.clear_reaction_alerts();
    }
    super::ringtone_files::selected(c, &next.sound);
    c.notify_settings.reactions = next;
    c.notify_settings.reactions_loaded = true;
    super::reaction_alerts::settings_ready(c);
    super::stories::reactions::settings_ready(c);
}

fn discard_pending_reactions(c: &mut TelegramClient) {
    c.posted_alerts.reactions.discard_waiting();
    c.stories.pending_reactions.clear();
}

pub(crate) fn on_reactions_load_result(c: &mut TelegramClient, body: &[u8]) {
    c.notify_settings.reactions_loading = false;
    let Ok(raw) = types::ReactionsNotifySettings::from_bytes(body) else {
        discard_pending_reactions(c);
        c.notify_settings.error =
            Some("Unexpected reaction alert settings reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    apply_reactions(c, decode_reactions_settings(&raw));
    c.notify_settings.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_reactions_load_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    discard_pending_reactions(c);
    c.notify_settings.reactions_loading = false;
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_reactions_update_result(c: &mut TelegramClient, body: &[u8]) {
    c.notify_settings.reactions_busy = false;
    let Ok(raw) = types::ReactionsNotifySettings::from_bytes(body) else {
        c.notify_settings.error =
            Some("Telegram did not confirm the reaction alert settings".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    apply_reactions(c, decode_reactions_settings(&raw));
    c.notify_settings.error = None;
    c.notify_settings.status_message = Some("Reaction & poll vote alerts updated".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_reactions_update_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.notify_settings.reactions_busy = false;
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn encode_reaction_audience(
    audience: ReactionAlertAudience,
) -> Option<enums::ReactionNotificationsFrom> {
    match audience {
        ReactionAlertAudience::Off => None,
        ReactionAlertAudience::Contacts => Some(enums::ReactionNotificationsFrom::Contacts(
            types::ReactionNotificationsFromContacts,
        )),
        ReactionAlertAudience::Everyone => Some(enums::ReactionNotificationsFrom::All(
            types::ReactionNotificationsFromAll,
        )),
    }
}

fn decode_reaction_audience(
    raw: Option<&enums::ReactionNotificationsFrom>,
) -> ReactionAlertAudience {
    match raw {
        None => ReactionAlertAudience::Off,
        Some(enums::ReactionNotificationsFrom::Contacts(_)) => ReactionAlertAudience::Contacts,
        Some(enums::ReactionNotificationsFrom::All(_)) => ReactionAlertAudience::Everyone,
    }
}

fn encode_reactions_settings(config: &ReactionsNotifyConfig) -> types::ReactionsNotifySettings {
    types::ReactionsNotifySettings {
        messages_notify_from: encode_reaction_audience(config.messages),
        stories_notify_from: encode_reaction_audience(config.stories),
        poll_votes_notify_from: encode_reaction_audience(config.poll_votes),
        sound: encode_sound(&config.sound),
        show_previews: config.show_previews,
    }
}

fn decode_reactions_settings(raw: &types::ReactionsNotifySettings) -> ReactionsNotifyConfig {
    ReactionsNotifyConfig {
        messages: decode_reaction_audience(raw.messages_notify_from.as_ref()),
        stories: decode_reaction_audience(raw.stories_notify_from.as_ref()),
        poll_votes: decode_reaction_audience(raw.poll_votes_notify_from.as_ref()),
        sound: decode_sound(&raw.sound),
        show_previews: raw.show_previews,
    }
}

pub(crate) fn handle_load_category(c: &mut TelegramClient, category: NotifyCategory) {
    let slot = c.notify_settings.category(category);
    if slot.loading || slot.busy {
        return;
    }
    if !c.link.is_ready() {
        c.notify_settings.error = Some("Reconnect to load notification settings".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.notify_settings.category_mut(category).loading = true;
    c.notify_settings.error = None;
    let target = NotifyTarget::Category(category);
    let peer = input_notify_category(category);
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetNotifySettings { peer },
        PendingRpc::GetNotifySettings(Box::new(NotifyLoadPending {
            target,
            peer_seq: 0,
        })),
    ) {
        c.notify_settings.category_mut(category).loading = false;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_load_peer(c: &mut TelegramClient, chat: ChatId) {
    if chat.is_secret() {
        return;
    }
    c.notify_peer_seq = c.notify_peer_seq.wrapping_add(1);
    let peer_seq = c.notify_peer_seq;
    c.notify_settings.peer_target = Some(chat);
    c.notify_settings.peer = NotifySettingsSlot {
        loaded: false,
        loading: true,
        busy: false,
        config: PeerNotifyConfig::default(),
    };
    c.notify_settings.error = None;
    c.notify_settings.status_message = None;

    if !c.link.is_ready() {
        c.notify_settings.peer.loading = false;
        c.notify_settings.error = Some("Reconnect to load chat notification settings".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        c.notify_settings.peer.loading = false;
        c.notify_settings.error = Some("Chat peer is unavailable".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetNotifySettings {
            peer: enums::InputNotifyPeer::InputNotifyPeer(types::InputNotifyPeer { peer }),
        },
        PendingRpc::GetNotifySettings(Box::new(NotifyLoadPending {
            target: NotifyTarget::Peer(chat),
            peer_seq,
        })),
    ) {
        c.notify_settings.peer.loading = false;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_close_peer(c: &mut TelegramClient) {
    if c.notify_settings.peer_target.is_some() {
        c.notify_peer_seq = c.notify_peer_seq.wrapping_add(1);
        c.notify_settings.peer_target = None;
        c.notify_settings.peer = NotifySettingsSlot::default();
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn on_load_result(c: &mut TelegramClient, pending: NotifyLoadPending, body: &[u8]) {
    if matches!(pending.target, NotifyTarget::Peer(chat) if pending.peer_seq != c.notify_peer_seq || c.notify_settings.peer_target != Some(chat))
    {
        return;
    }
    let Ok(raw) = types::PeerNotifySettings::from_bytes(body) else {
        if let Some(slot) = slot_mut(&mut c.notify_settings, pending.target) {
            slot.loading = false;
        }
        super::notifications::settings_ready(c);
        c.notify_settings.error =
            Some("Unexpected notification settings reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    apply_loaded_settings(c, pending.target, raw);
}

pub(crate) fn on_load_error(
    c: &mut TelegramClient,
    pending: NotifyLoadPending,
    err: &RpcErrorInfo,
) {
    if matches!(pending.target, NotifyTarget::Peer(chat) if pending.peer_seq != c.notify_peer_seq || c.notify_settings.peer_target != Some(chat))
    {
        return;
    }
    if let Some(slot) = slot_mut(&mut c.notify_settings, pending.target) {
        slot.loading = false;
    }
    super::notifications::settings_ready(c);
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_update(
    c: &mut TelegramClient,
    target: NotifyTarget,
    patch: NotifySettingsPatch,
) {
    if matches!(target, NotifyTarget::Peer(chat) if chat.is_secret()) {
        return;
    }
    if c.notify_settings.resetting {
        set_error(c, "Wait for notification reset to finish");
        return;
    }
    let Some(slot) = slot_ref(&c.notify_settings, target) else {
        set_error(c, "Open chat notification settings before editing");
        return;
    };
    if slot.loading || !slot.loaded || !c.raw_notify_settings.contains_key(&target) {
        set_error(c, "Wait for notification settings to finish loading");
        return;
    }
    if matches!(target, NotifyTarget::Peer(chat) if c.notify_settings.exception_reset_busy == Some(chat))
    {
        set_error(c, "Wait for the chat notification reset to finish");
        return;
    }
    if slot.busy || has_pending_update(&c.pending_rpcs, target) {
        set_error(c, "Wait for the previous notification change to finish");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update notification settings");
        return;
    }
    let Some(raw) = c.raw_notify_settings.get(&target).cloned() else {
        return;
    };
    let Some(tl_peer) = input_notify_target(c, target) else {
        set_error(c, "Chat peer is unavailable");
        return;
    };

    let now_secs = unix_time_secs() as i32;
    let mute_until = match patch.mute_preset {
        Some(preset) => {
            let Some(until) = preset.checked_until(now_secs) else {
                set_error(c, "Choose a shorter mute duration");
                return;
            };
            Some(until)
        }
        None => raw.mute_until,
    };
    let (input_settings, next_raw) = apply_patch(&raw, &patch, mute_until);
    let peer_seq = match target {
        NotifyTarget::Category(_) => 0,
        NotifyTarget::Peer(_) => c.notify_peer_seq,
    };

    if let Some(slot) = slot_mut(&mut c.notify_settings, target) {
        slot.busy = true;
    }
    c.notify_settings.error = None;
    c.notify_settings.status_message = None;

    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::UpdateNotifySettings {
            peer: tl_peer,
            settings: input_settings,
        },
        PendingRpc::UpdateNotifyConfig(Box::new(NotifyUpdatePending {
            target,
            peer_seq,
            next_raw,
        })),
    ) {
        if let Some(slot) = slot_mut(&mut c.notify_settings, target) {
            slot.busy = false;
        }
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_result(c: &mut TelegramClient, pending: NotifyUpdatePending, body: &[u8]) {
    let stale_peer = matches!(pending.target, NotifyTarget::Peer(chat) if pending.peer_seq != c.notify_peer_seq || c.notify_settings.peer_target != Some(chat));
    if !matches!(bool::from_bytes(body), Ok(true)) {
        if !stale_peer {
            if let Some(slot) = slot_mut(&mut c.notify_settings, pending.target) {
                slot.busy = false;
            }
            c.notify_settings.error =
                Some("Telegram declined updating notification settings".into());
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        }
        return;
    }

    super::ringtone_files::observe_settings(c, &pending.next_raw);
    let config = resolved_config(c, pending.target, &pending.next_raw);
    c.raw_notify_settings
        .insert(pending.target, pending.next_raw.clone());

    if let NotifyTarget::Peer(chat) = pending.target {
        c.mutes.set(chat, None, pending.next_raw.mute_until);
        if c.notify_settings.exceptions_category == Some(category_for_chat(c, chat)) {
            let entry = NotifyExceptionEntry {
                chat,
                title: peer_title(c, chat),
                config: config.clone(),
            };
            if let Some(existing) = c
                .notify_settings
                .exceptions
                .iter_mut()
                .find(|item| item.chat == chat)
            {
                *existing = entry;
            } else {
                c.notify_settings.exceptions.insert(0, entry);
            }
        }
    }
    if !stale_peer {
        if let Some(slot) = slot_mut(&mut c.notify_settings, pending.target) {
            slot.busy = false;
            slot.loaded = true;
            slot.config = config;
        }
        c.notify_settings.error = None;
        c.notify_settings.status_message = Some("Notification settings saved".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
    sync_dialog_muted_states(c, unix_time_secs() as i32);
}

pub(crate) fn on_update_error(
    c: &mut TelegramClient,
    pending: NotifyUpdatePending,
    err: &RpcErrorInfo,
) {
    if matches!(pending.target, NotifyTarget::Peer(chat) if pending.peer_seq != c.notify_peer_seq || c.notify_settings.peer_target != Some(chat))
    {
        return;
    }
    if let Some(slot) = slot_mut(&mut c.notify_settings, pending.target) {
        slot.busy = false;
    }
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_load_exceptions(c: &mut TelegramClient, category: NotifyCategory) {
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load notification exceptions");
        return;
    }
    c.notify_exceptions_seq = c.notify_exceptions_seq.wrapping_add(1);
    let seq = c.notify_exceptions_seq;
    c.notify_settings.exceptions_category = Some(category);
    c.notify_settings.exceptions_loading = true;
    c.notify_settings.exceptions.clear();
    c.notify_settings.error = None;

    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetNotifyExceptions {
            compare_sound: true,
            compare_stories: true,
            peer: Some(input_notify_category(category)),
        },
        PendingRpc::GetNotifyExceptions { category, seq },
    ) {
        c.notify_settings.exceptions_loading = false;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_exceptions_result(
    c: &mut TelegramClient,
    category: NotifyCategory,
    seq: u64,
    body: &[u8],
) {
    if seq != c.notify_exceptions_seq || c.notify_settings.exceptions_category != Some(category) {
        return;
    }
    c.notify_settings.exceptions_loading = false;
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        c.notify_settings.error =
            Some("Unexpected notification exceptions reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    let (list, users, chats) = match updates {
        enums::Updates::Updates(u) => (u.updates, u.users, u.chats),
        enums::Updates::Combined(u) => (u.updates, u.users, u.chats),
        enums::Updates::UpdateShort(s) => (vec![s.update], Vec::new(), Vec::new()),
        _ => (Vec::new(), Vec::new(), Vec::new()),
    };
    sync::ingest_users_chats(c, &users, &chats);

    let mut entries = Vec::new();
    for upd in list {
        if let enums::Update::NotifySettings(u) = upd
            && let enums::NotifyPeer::NotifyPeer(np) = u.peer
        {
            let chat = peer_to_chat_id(&np.peer);
            super::ringtone_files::observe_settings(c, &u.notify_settings);
            c.raw_notify_settings
                .insert(NotifyTarget::Peer(chat), u.notify_settings.clone());
            c.mutes.set(chat, None, u.notify_settings.mute_until);
            let title = peer_title(c, chat);
            entries.push(NotifyExceptionEntry {
                chat,
                title,
                config: resolved_config(c, NotifyTarget::Peer(chat), &u.notify_settings),
            });
        }
    }
    sync_dialog_muted_states(c, unix_time_secs() as i32);
    c.notify_settings.exceptions = entries;
    c.notify_settings.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_exceptions_error(
    c: &mut TelegramClient,
    category: NotifyCategory,
    seq: u64,
    err: &RpcErrorInfo,
) {
    if seq != c.notify_exceptions_seq || c.notify_settings.exceptions_category != Some(category) {
        return;
    }
    c.notify_settings.exceptions_loading = false;
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_reset_peer_exception(c: &mut TelegramClient, chat: ChatId) {
    if chat.is_secret() {
        return;
    }
    if c.notify_settings.resetting || c.notify_settings.exception_reset_busy.is_some() {
        set_error(c, "Wait for the previous notification reset to finish");
        return;
    }
    if has_pending_update(&c.pending_rpcs, NotifyTarget::Peer(chat)) {
        set_error(c, "Wait for the previous notification change to finish");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to reset chat notification exception");
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Chat peer is unavailable");
        return;
    };
    c.notify_settings.exception_reset_busy = Some(chat);
    c.notify_settings.error = None;
    c.notify_settings.status_message = None;
    let clear_settings = types::InputPeerNotifySettings {
        show_previews: None,
        silent: None,
        mute_until: None,
        sound: None,
        stories_muted: None,
        stories_hide_sender: None,
        stories_sound: None,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::UpdateNotifySettings {
            peer: enums::InputNotifyPeer::InputNotifyPeer(types::InputNotifyPeer { peer }),
            settings: clear_settings,
        },
        PendingRpc::ResetPeerNotifyException(chat),
    ) {
        c.notify_settings.exception_reset_busy = None;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_reset_peer_exception_result(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    if c.notify_settings.exception_reset_busy == Some(chat) {
        c.notify_settings.exception_reset_busy = None;
    }
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.notify_settings.error =
            Some("Telegram declined clearing this chat's notification exception".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.pending_rpcs.retain(|_, rpc| {
        !matches!(rpc,
            PendingRpc::GetNotifySettings(pending) if pending.target == NotifyTarget::Peer(chat)
        )
    });
    cancel_snooze(c, chat);
    c.raw_notify_settings.remove(&NotifyTarget::Peer(chat));
    c.mutes.set(chat, None, None);
    c.notify_settings
        .exceptions
        .retain(|entry| entry.chat != chat);
    if c.notify_settings.peer_target == Some(chat) {
        restore_inheritance(c, chat);
    }
    sync_dialog_muted_states(c, unix_time_secs() as i32);
    c.notify_settings.error = None;
    c.notify_settings.status_message = Some("Chat notification exception cleared".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS.union(DirtySlices::DIALOGS));
}

// The next edit must send only changed fields. Copying defaults to the wire
// would freeze inherited settings at their current values.
fn restore_inheritance(c: &mut TelegramClient, chat: ChatId) {
    let raw = types::PeerNotifySettings {
        show_previews: None,
        silent: None,
        mute_until: None,
        ios_sound: None,
        android_sound: None,
        other_sound: None,
        stories_muted: None,
        stories_hide_sender: None,
        stories_ios_sound: None,
        stories_android_sound: None,
        stories_other_sound: None,
    };
    c.raw_notify_settings.insert(NotifyTarget::Peer(chat), raw);
    let category = category_for_chat(c, chat);
    c.notify_settings.peer = NotifySettingsSlot {
        loaded: true,
        config: c.notify_settings.category(category).config.clone(),
        ..NotifySettingsSlot::default()
    };
}

pub(crate) fn on_reset_peer_exception_error(
    c: &mut TelegramClient,
    chat: ChatId,
    err: &RpcErrorInfo,
) {
    if c.notify_settings.exception_reset_busy == Some(chat) {
        c.notify_settings.exception_reset_busy = None;
    }
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn apply_snooze(c: &mut TelegramClient, chat: ChatId, until: i32) {
    let target = NotifyTarget::Peer(chat);
    record_quick_mute(c, chat, until);
    if let Some(raw) = c.raw_notify_settings.get(&target) {
        let config = resolved_config(c, target, raw);
        if let Some(slot) = slot_mut(&mut c.notify_settings, target) {
            slot.config = config.clone();
        }
        if let Some(entry) = c
            .notify_settings
            .exceptions
            .iter_mut()
            .find(|item| item.chat == chat)
        {
            entry.config = config;
        }
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
    sync_dialog_muted_states(c, unix_time_secs() as i32);
}

pub(super) fn build_quick_mute_settings(
    c: &TelegramClient,
    chat: ChatId,
    until: i32,
) -> types::InputPeerNotifySettings {
    if let Some(raw) = c.raw_notify_settings.get(&NotifyTarget::Peer(chat)) {
        let sound = raw
            .other_sound
            .clone()
            .or_else(|| raw.ios_sound.clone())
            .or_else(|| raw.android_sound.clone());
        let stories_sound = raw
            .stories_other_sound
            .clone()
            .or_else(|| raw.stories_ios_sound.clone())
            .or_else(|| raw.stories_android_sound.clone());
        return types::InputPeerNotifySettings {
            show_previews: raw.show_previews,
            silent: if until == 0 && raw.silent == Some(true) {
                Some(false)
            } else {
                raw.silent
            },
            mute_until: Some(until),
            sound,
            stories_muted: raw.stories_muted,
            stories_hide_sender: raw.stories_hide_sender,
            stories_sound,
        };
    }
    types::InputPeerNotifySettings {
        show_previews: None,
        silent: None,
        mute_until: Some(until),
        sound: None,
        stories_muted: None,
        stories_hide_sender: None,
        stories_sound: None,
    }
}

pub(crate) fn handle_reset_all(c: &mut TelegramClient) {
    if c.notify_settings.resetting {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to reset notification settings");
        return;
    }
    c.notify_settings.resetting = true;
    c.notify_settings.error = None;
    c.notify_settings.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::ResetNotifySettings,
        PendingRpc::ResetNotifySettings,
    ) {
        c.notify_settings.resetting = false;
        c.notify_settings.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_reset_all_result(c: &mut TelegramClient, body: &[u8]) {
    c.notify_settings.resetting = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.notify_settings.error = Some("Telegram declined resetting notification settings".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.raw_notify_settings.clear();
    c.notify_settings.exceptions.clear();
    let default_raw = default_peer_notify_settings();
    for category in NotifyCategory::ALL {
        let target = NotifyTarget::Category(category);
        c.raw_notify_settings.insert(target, default_raw.clone());
        let slot = c.notify_settings.category_mut(category);
        slot.loaded = true;
        slot.loading = false;
        slot.busy = false;
        slot.config = PeerNotifyConfig::default();
    }
    if let Some(chat) = c.notify_settings.peer_target {
        restore_inheritance(c, chat);
    }
    c.notify_settings.exceptions_loading = false;
    c.notify_settings.exception_reset_busy = None;
    c.mutes = super::mutes::Mutes::default();
    c.notify_settings.topic_alerts = Default::default();
    for dialog in c.dialogs.values_mut() {
        dialog.muted = false;
    }
    sync::recompute_folder_unreads(c);
    c.notify_settings.error = None;
    c.pending_rpcs.retain(|_, request| match request {
        PendingRpc::GetNotifySettings(_)
        | PendingRpc::GetNotifyExceptions { .. }
        | PendingRpc::UpdateNotifyConfig(_)
        | PendingRpc::ResetPeerNotifyException(_)
        | PendingRpc::SnoozeDialog { .. }
        | PendingRpc::AlertTopic(..) => false,
        PendingRpc::TopicAction(action) => !action.changes_alerts(None),
        _ => true,
    });
    super::notifications::settings_ready(c);
    c.notify_settings.status_message = Some("All notification settings reset to defaults".into());
    c.mark_dirty_slices(
        DirtySlices::ACCOUNT_SETTINGS
            .union(DirtySlices::DIALOGS)
            .union(DirtySlices::MESSAGES),
    );
}

pub(crate) fn on_reset_all_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.notify_settings.resetting = false;
    c.notify_settings.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_live_notify_update(
    c: &mut TelegramClient,
    update: &types::UpdateNotifySettings,
    now_secs: i32,
) {
    let target = match &update.peer {
        enums::NotifyPeer::NotifyUsers(_) => NotifyTarget::Category(NotifyCategory::Users),
        enums::NotifyPeer::NotifyChats(_) => NotifyTarget::Category(NotifyCategory::Chats),
        enums::NotifyPeer::NotifyBroadcasts(_) => {
            NotifyTarget::Category(NotifyCategory::Broadcasts)
        }
        enums::NotifyPeer::NotifyPeer(p) => NotifyTarget::Peer(peer_to_chat_id(&p.peer)),
        _ => return,
    };
    // A late read or a boolean acknowledgment must not replace a live server preference.
    let mut confirmed = None;
    c.pending_rpcs.retain(|_, rpc| match rpc {
        PendingRpc::GetNotifySettings(pending) => pending.target != target,
        PendingRpc::UpdateNotifyConfig(pending) => pending.target != target,
        PendingRpc::SnoozeDialog {
            chat,
            until,
            notification,
            ..
        } if NotifyTarget::Peer(*chat) == target => {
            if update.notify_settings.mute_until == Some(*until) {
                confirmed = *notification;
            }
            false
        }
        _ => true,
    });
    if let Some(link) = confirmed {
        c.posted_alerts.dismiss(link);
    }
    let raw = update.notify_settings.clone();
    super::ringtone_files::observe_settings(c, &raw);
    let config = resolved_config(c, target, &raw);
    c.raw_notify_settings.insert(target, raw);
    if let NotifyTarget::Peer(chat) = target
        && let Some(entry) = c
            .notify_settings
            .exceptions
            .iter_mut()
            .find(|item| item.chat == chat)
    {
        entry.config = config.clone();
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
    if let Some(slot) = slot_mut(&mut c.notify_settings, target) {
        slot.loaded = true;
        slot.loading = false;
        slot.busy = false;
        slot.config = config;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
    sync_dialog_muted_states(c, now_secs);
    super::notifications::settings_ready(c);
}

pub(crate) fn observe_dialog_settings(
    c: &mut TelegramClient,
    chat: ChatId,
    raw: types::PeerNotifySettings,
) {
    c.mutes.set(chat, None, raw.mute_until);
    super::ringtone_files::observe_settings(c, &raw);
    c.raw_notify_settings.insert(NotifyTarget::Peer(chat), raw);
}

fn cancel_snooze(c: &mut TelegramClient, chat: ChatId) {
    c.pending_rpcs.retain(
        |_, rpc| !matches!(rpc, PendingRpc::SnoozeDialog {chat: pending, ..} if *pending == chat),
    );
}

pub(crate) fn record_quick_mute(c: &mut TelegramClient, chat: ChatId, until: i32) {
    cancel_snooze(c, chat);
    c.mutes.set(chat, None, Some(until));
    c.raw_notify_settings
        .entry(NotifyTarget::Peer(chat))
        .and_modify(|raw| {
            raw.mute_until = Some(until);
            if until == 0 && raw.silent == Some(true) {
                raw.silent = Some(false);
            }
        });
}

pub(crate) fn category_for_chat(c: &TelegramClient, chat: ChatId) -> NotifyCategory {
    match chat {
        ChatId::User(_) | ChatId::Secret(_) => NotifyCategory::Users,
        ChatId::Group(_) => NotifyCategory::Chats,
        ChatId::Channel(cid) => {
            if c.chats.get(&cid).is_some_and(|ch| ch.is_broadcast) {
                NotifyCategory::Broadcasts
            } else {
                NotifyCategory::Chats
            }
        }
    }
}

pub(crate) fn effective_muted(
    c: &TelegramClient,
    chat: ChatId,
    topic: Option<i32>,
    now_secs: i32,
) -> bool {
    if let Some(tid) = topic
        && let Some(until) = c.mutes.topic_deadline(chat, tid)
    {
        return until > now_secs;
    }
    let peer_raw = c.raw_notify_settings.get(&NotifyTarget::Peer(chat));
    if peer_raw.and_then(|r| r.silent) == Some(true) {
        return true;
    }
    if let Some(until) = c
        .mutes
        .dialog_deadline(chat)
        .or_else(|| peer_raw.and_then(|r| r.mute_until))
    {
        return until > now_secs;
    }
    if peer_raw.and_then(|r| r.silent) == Some(false) {
        return false;
    }
    let category = category_for_chat(c, chat);
    let Some(cat_raw) = c.raw_notify_settings.get(&NotifyTarget::Category(category)) else {
        return false;
    };
    cat_raw.silent == Some(true) || cat_raw.mute_until.is_some_and(|until| until > now_secs)
}

/// The optional result distinguishes a muted story from an anonymous alert.
pub(super) fn story_sender(c: &TelegramClient, peer: ChatId) -> Option<String> {
    let settings = c.raw_notify_settings.get(&NotifyTarget::Peer(peer));
    let category = c
        .raw_notify_settings
        .get(&NotifyTarget::Category(category_for_chat(c, peer)));
    let muted = settings
        .and_then(|s| s.stories_muted)
        .or_else(|| category.and_then(|s| s.stories_muted));
    if muted != Some(false) {
        return None;
    }
    let private = settings
        .and_then(|s| s.stories_hide_sender)
        .or_else(|| category.and_then(|s| s.stories_hide_sender))
        .unwrap_or(true);
    Some(if private {
        "CranGram".into()
    } else {
        super::sync::display_name_for_peer(c, peer)
    })
}

pub(crate) fn effective_show_previews(
    c: &TelegramClient,
    chat: ChatId,
    topic: Option<i32>,
) -> bool {
    if let Some(show) = topic
        .and_then(|id| c.notify_settings.topic_alerts.get(&(chat, id)))
        .and_then(|alerts| alerts.show_previews)
    {
        return show;
    }
    if let Some(show) = c
        .raw_notify_settings
        .get(&NotifyTarget::Peer(chat))
        .and_then(|r| r.show_previews)
    {
        return show;
    }
    let category = category_for_chat(c, chat);
    // A missing response cannot grant permission to expose private text.
    c.raw_notify_settings
        .get(&NotifyTarget::Category(category))
        .is_some_and(|raw| raw.show_previews.unwrap_or(true))
}

pub(crate) fn sync_dialog_muted_states(c: &mut TelegramClient, now_secs: i32) {
    if c.notify_settings.peer.loaded
        && let Some(chat) = c.notify_settings.peer_target
        && let Some(raw) = c.raw_notify_settings.get(&NotifyTarget::Peer(chat))
    {
        let config = resolved_config(c, NotifyTarget::Peer(chat), raw);
        if c.notify_settings.peer.config != config {
            c.notify_settings.peer.config = config;
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        }
    }
    // Re-arm the next inherited deadline even if every visible chat has an override.
    let raw = &c.raw_notify_settings;
    c.mutes.schedule_categories(
        NotifyCategory::ALL
            .into_iter()
            .filter_map(|category| raw.get(&NotifyTarget::Category(category))?.mute_until),
        now_secs,
    );
    let updates: Vec<(i64, bool)> = c
        .dialogs
        .iter()
        .filter_map(|(&key, dialog)| {
            let muted = effective_muted(c, dialog.id, None, now_secs);
            (dialog.muted != muted).then_some((key, muted))
        })
        .collect();
    if updates.is_empty() {
        return;
    }
    for (key, muted) in updates {
        if let Some(dialog) = c.dialogs.get_mut(&key) {
            dialog.muted = muted;
        }
    }
    sync::recompute_folder_unreads(c);
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::MESSAGES));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    // The next event must recheck topics changed while this client was offline.
    c.mutes.invalidate_topics();
    c.posted_alerts.waiting.clear();
    discard_pending_reactions(c);
    let mut changed = false;
    for category in NotifyCategory::ALL {
        let slot = c.notify_settings.category_mut(category);
        if slot.loading || slot.busy {
            slot.loading = false;
            slot.busy = false;
            changed = true;
        }
    }
    if c.notify_settings.reactions_loading || c.notify_settings.reactions_busy {
        c.notify_settings.reactions_loading = false;
        c.notify_settings.reactions_busy = false;
        changed = true;
    }
    if c.notify_settings.peer.loading || c.notify_settings.peer.busy {
        c.notify_settings.peer.loading = false;
        c.notify_settings.peer.busy = false;
        changed = true;
    }
    if c.notify_settings.resetting
        || c.notify_settings.exceptions_loading
        || c.notify_settings.exception_reset_busy.is_some()
    {
        c.notify_settings.resetting = false;
        c.notify_settings.exceptions_loading = false;
        c.notify_settings.exception_reset_busy = None;
        changed = true;
    }
    if super::ringtones::on_disconnect(c) {
        changed = true;
    }
    if changed {
        c.notify_settings.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.notify_peer_seq = c.notify_peer_seq.wrapping_add(1);
    c.notify_exceptions_seq = c.notify_exceptions_seq.wrapping_add(1);
    super::ringtone_files::reset(c);
    c.notify_settings = NotifySettingsState {
        ringtone_job: c.notify_settings.ringtone_job.take(),
        ..NotifySettingsState::default()
    };
    c.raw_notify_settings.clear();
    super::ringtones::clear_state(c);
}

fn apply_loaded_settings(
    c: &mut TelegramClient,
    target: NotifyTarget,
    raw: types::PeerNotifySettings,
) {
    let config = resolved_config(c, target, &raw);
    if let NotifyTarget::Peer(chat) = target {
        c.mutes.set(chat, None, raw.mute_until);
    }
    super::ringtone_files::observe_settings(c, &raw);
    c.raw_notify_settings.insert(target, raw);
    if let Some(slot) = slot_mut(&mut c.notify_settings, target) {
        slot.loaded = true;
        slot.loading = false;
        slot.busy = false;
        slot.config = config;
    }
    sync_dialog_muted_states(c, unix_time_secs() as i32);
    super::notifications::settings_ready(c);
    c.notify_settings.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn apply_patch(
    raw: &types::PeerNotifySettings,
    patch: &NotifySettingsPatch,
    mute_until: Option<i32>,
) -> (types::InputPeerNotifySettings, types::PeerNotifySettings) {
    let show_previews = patch.show_previews.or(raw.show_previews);
    let silent = patch.silent.or(raw.silent);
    let existing_sound = raw
        .other_sound
        .clone()
        .or_else(|| raw.ios_sound.clone())
        .or_else(|| raw.android_sound.clone());
    let sound = patch
        .sound
        .as_ref()
        .map(encode_sound)
        .or_else(|| existing_sound.clone());
    let stories_muted = patch.stories_muted.or(raw.stories_muted);
    let stories_hide_sender = patch.stories_hide_sender.or(raw.stories_hide_sender);
    let existing_story_sound = raw
        .stories_other_sound
        .clone()
        .or_else(|| raw.stories_ios_sound.clone())
        .or_else(|| raw.stories_android_sound.clone());
    let stories_sound = patch
        .stories_sound
        .as_ref()
        .map(encode_sound)
        .or_else(|| existing_story_sound.clone());

    let input = types::InputPeerNotifySettings {
        show_previews,
        silent,
        mute_until,
        sound: sound.clone(),
        stories_muted,
        stories_hide_sender,
        stories_sound: stories_sound.clone(),
    };
    let mut next_raw = raw.clone();
    next_raw.show_previews = show_previews;
    next_raw.silent = silent;
    next_raw.mute_until = mute_until;
    if patch.sound.is_some() {
        next_raw.other_sound.clone_from(&sound);
        next_raw.ios_sound.clone_from(&sound);
        next_raw.android_sound = sound;
    }
    next_raw.stories_muted = stories_muted;
    next_raw.stories_hide_sender = stories_hide_sender;
    if patch.stories_sound.is_some() {
        next_raw.stories_other_sound.clone_from(&stories_sound);
        next_raw.stories_ios_sound.clone_from(&stories_sound);
        next_raw.stories_android_sound = stories_sound;
    }
    (input, next_raw)
}

#[derive(Clone, Copy)]
pub(super) enum AlertKind {
    Message,
    Story,
}

pub(super) fn configured_sound(
    raw: &types::PeerNotifySettings,
    kind: AlertKind,
) -> Option<&enums::NotificationSound> {
    if matches!(kind, AlertKind::Story) {
        raw.stories_other_sound
            .as_ref()
            .or(raw.stories_ios_sound.as_ref())
            .or(raw.stories_android_sound.as_ref())
    } else {
        raw.other_sound
            .as_ref()
            .or(raw.ios_sound.as_ref())
            .or(raw.android_sound.as_ref())
    }
}

pub(super) fn system_sound(
    c: &TelegramClient,
    sound: &NotifySound,
) -> cranpose_services::NotificationSound {
    use cranpose_services::NotificationSound;
    match sound {
        NotifySound::None => NotificationSound::Silent,
        NotifySound::Local { data, .. }
            if !data.trim().is_empty() && !data.contains(['/', '\\']) =>
        {
            NotificationSound::Named(data.clone())
        }
        NotifySound::Ringtone(id) => match c.notify_settings.device_ringtones.get(id) {
            Some(crate::notify_settings::RingtoneDevice::Ready(clip)) => {
                NotificationSound::Installed(clip.clone())
            }
            _ => NotificationSound::Default,
        },
        NotifySound::Default | NotifySound::Local { .. } => NotificationSound::Default,
    }
}

pub(super) fn alert_sound(
    c: &TelegramClient,
    chat: ChatId,
    topic: Option<i32>,
    kind: AlertKind,
) -> cranpose_services::NotificationSound {
    let setting = |target| {
        c.raw_notify_settings
            .get(&target)
            .and_then(|raw| configured_sound(raw, kind))
    };
    if let Some(sound) = topic
        .and_then(|id| c.notify_settings.topic_alerts.get(&(chat, id)))
        .and_then(|alerts| alerts.sound.as_ref())
    {
        return system_sound(c, sound);
    }
    let sound = setting(NotifyTarget::Peer(chat))
        .or_else(|| setting(NotifyTarget::Category(category_for_chat(c, chat))));
    sound
        .map(|value| system_sound(c, &decode_sound(value)))
        .unwrap_or_default()
}

// Resolve inherited values for display only. The raw server settings retain
// their absent fields for the next partial write.
fn resolved_config(
    c: &TelegramClient,
    target: NotifyTarget,
    raw: &types::PeerNotifySettings,
) -> PeerNotifyConfig {
    let defaults = PeerNotifyConfig::default();
    let base = match target {
        NotifyTarget::Category(_) => &defaults,
        NotifyTarget::Peer(chat) => {
            &c.notify_settings
                .category(category_for_chat(c, chat))
                .config
        }
    };
    PeerNotifyConfig {
        show_previews: raw.show_previews.unwrap_or(base.show_previews),
        silent: raw.silent.unwrap_or(base.silent),
        mute_until: raw.mute_until.unwrap_or(base.mute_until),
        sound: configured_sound(raw, AlertKind::Message)
            .map_or_else(|| base.sound.clone(), decode_sound),
        stories_muted: raw.stories_muted.unwrap_or(base.stories_muted),
        stories_hide_sender: raw.stories_hide_sender.unwrap_or(base.stories_hide_sender),
        stories_sound: configured_sound(raw, AlertKind::Story)
            .map_or_else(|| base.stories_sound.clone(), decode_sound),
    }
}

pub(super) fn decode_sound(sound: &enums::NotificationSound) -> NotifySound {
    match sound {
        enums::NotificationSound::Default(_) => NotifySound::Default,
        enums::NotificationSound::None(_) => NotifySound::None,
        enums::NotificationSound::Local(local) => NotifySound::Local {
            title: local.title.clone(),
            data: local.data.clone(),
        },
        enums::NotificationSound::Ringtone(ring) => NotifySound::Ringtone(ring.id),
    }
}

pub(super) fn encode_sound(sound: &NotifySound) -> enums::NotificationSound {
    match sound {
        NotifySound::Default => enums::NotificationSound::Default(types::NotificationSoundDefault),
        NotifySound::None => enums::NotificationSound::None(types::NotificationSoundNone),
        NotifySound::Local { title, data } => {
            enums::NotificationSound::Local(types::NotificationSoundLocal {
                title: title.clone(),
                data: data.clone(),
            })
        }
        NotifySound::Ringtone(id) => {
            enums::NotificationSound::Ringtone(types::NotificationSoundRingtone { id: *id })
        }
    }
}

fn default_peer_notify_settings() -> types::PeerNotifySettings {
    types::PeerNotifySettings {
        show_previews: Some(true),
        silent: Some(false),
        mute_until: Some(0),
        ios_sound: Some(enums::NotificationSound::Default(
            types::NotificationSoundDefault,
        )),
        android_sound: Some(enums::NotificationSound::Default(
            types::NotificationSoundDefault,
        )),
        other_sound: Some(enums::NotificationSound::Default(
            types::NotificationSoundDefault,
        )),
        stories_muted: Some(false),
        stories_hide_sender: Some(false),
        stories_ios_sound: Some(enums::NotificationSound::Default(
            types::NotificationSoundDefault,
        )),
        stories_android_sound: Some(enums::NotificationSound::Default(
            types::NotificationSoundDefault,
        )),
        stories_other_sound: Some(enums::NotificationSound::Default(
            types::NotificationSoundDefault,
        )),
    }
}

fn input_notify_category(category: NotifyCategory) -> enums::InputNotifyPeer {
    match category {
        NotifyCategory::Users => enums::InputNotifyPeer::InputNotifyUsers(types::InputNotifyUsers),
        NotifyCategory::Chats => enums::InputNotifyPeer::InputNotifyChats(types::InputNotifyChats),
        NotifyCategory::Broadcasts => {
            enums::InputNotifyPeer::InputNotifyBroadcasts(types::InputNotifyBroadcasts)
        }
    }
}

fn input_notify_target(c: &TelegramClient, target: NotifyTarget) -> Option<enums::InputNotifyPeer> {
    match target {
        NotifyTarget::Category(category) => Some(input_notify_category(category)),
        NotifyTarget::Peer(chat) => c
            .input_peer_for(chat)
            .map(|peer| enums::InputNotifyPeer::InputNotifyPeer(types::InputNotifyPeer { peer })),
    }
}

fn slot_ref(state: &NotifySettingsState, target: NotifyTarget) -> Option<&NotifySettingsSlot> {
    match target {
        NotifyTarget::Category(cat) => Some(state.category(cat)),
        NotifyTarget::Peer(chat) => (state.peer_target == Some(chat)).then_some(&state.peer),
    }
}

fn slot_mut(
    state: &mut NotifySettingsState,
    target: NotifyTarget,
) -> Option<&mut NotifySettingsSlot> {
    match target {
        NotifyTarget::Category(cat) => Some(state.category_mut(cat)),
        NotifyTarget::Peer(chat) => (state.peer_target == Some(chat)).then_some(&mut state.peer),
    }
}

pub(super) fn has_pending_update(
    pending: &std::collections::HashMap<i64, PendingRpc>,
    target: NotifyTarget,
) -> bool {
    pending.values().any(|rpc| match rpc {
        PendingRpc::UpdateNotifyConfig(p) => p.target == target,
        PendingRpc::SnoozeDialog { chat, .. } => NotifyTarget::Peer(*chat) == target,
        _ => false,
    })
}

fn set_error(c: &mut TelegramClient, message: &str) {
    c.notify_settings.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn peer_title(c: &TelegramClient, chat: ChatId) -> String {
    if let Some(d) = c.dialogs.get(&chat.stable_key()) {
        return d.title.clone();
    }
    match chat {
        ChatId::User(uid) => c.users.get(&uid).map_or_else(
            || format!("User {uid}"),
            crate::updates::UserRecord::display_name,
        ),
        ChatId::Group(gid) | ChatId::Channel(gid) => c
            .chats
            .get(&gid)
            .map_or_else(|| format!("Chat {gid}"), |ch| ch.title.clone()),
        ChatId::Secret(sid) => format!("Secret {sid}"),
    }
}
