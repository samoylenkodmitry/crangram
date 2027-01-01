// Chat folder CRUD (`messages.updateDialogFilter`), ordering (`messages.updateDialogFiltersOrder`),
// and cross-device live update synchronization.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync};
use crate::{
    ChatId, DirtySlices, FolderRule, MAX_FOLDER_TITLE_CHARS, updates::extract_dialog_filter_rule,
};

const MIN_CUSTOM_FOLDER_ID: i32 = 2;
const MAX_CUSTOM_FOLDER_ID: i32 = 255;

fn begin(c: &mut TelegramClient) {
    c.folder_editor.busy = true;
    c.folder_editor.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(super) fn toggle_tags(c: &mut TelegramClient, visibility: crate::FolderTagVisibility) {
    let enabled = visibility == crate::FolderTagVisibility::Show;
    if c.folder_editor.busy || c.folder_editor.tags_enabled == enabled {
        return;
    }
    if !c.is_premium() {
        set_error(c, "Folder tags require Telegram Premium");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect before changing folder tags");
        return;
    }
    let request = functions::messages::ToggleDialogFilterTags { enabled };
    start_write(c, &request, PendingRpc::ToggleDialogFilterTags(visibility));
}

pub(super) fn on_tags_toggled(
    c: &mut TelegramClient,
    visibility: crate::FolderTagVisibility,
    body: &[u8],
) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Telegram rejected the folder tag change");
        return;
    }
    c.folder_editor.busy = false;
    c.folder_editor.error = None;
    c.folder_editor.tags_enabled = visibility == crate::FolderTagVisibility::Show;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

fn pin_target(c: &TelegramClient, id: i32) -> Option<FolderRule> {
    if id < MIN_CUSTOM_FOLDER_ID || c.folder_editor.busy {
        return None;
    }
    c.dialog_filters
        .iter()
        .find(|filter| filter.id() == id)
        .map(FolderRule::from_dialog_filter_rule)
}

pub(super) fn set_pin(c: &mut TelegramClient, id: i32, chat: ChatId, state: sync::PinState) {
    let pinned = state == sync::PinState::Pinned;
    let Some(mut rule) = pin_target(c, id) else {
        return;
    };
    if chat.is_secret()
        || !c
            .dialogs
            .get(&chat.stable_key())
            .is_some_and(|dialog| dialog.id == chat && sync::dialog_in_folder(c, dialog, id))
        || rule.pinned_peers.contains(&chat) == pinned
    {
        return;
    }
    if pinned {
        rule.pinned_peers.insert(0, chat);
    } else {
        // A pin also includes its peer. Keep that membership when the pin goes away.
        rule.pinned_peers.retain(|&peer| peer != chat);
        if !rule.include_peers.contains(&chat) {
            rule.include_peers.push(chat);
        }
    }
    handle_save_folder(c, rule);
}

pub(super) fn reorder_pins(c: &mut TelegramClient, id: i32, order: Vec<ChatId>) {
    let Some(mut rule) = pin_target(c, id) else {
        return;
    };
    let requested: std::collections::HashSet<_> = order.iter().copied().collect();
    if order.len() < 2
        || requested.len() != order.len()
        || order.iter().any(|chat| !rule.pinned_peers.contains(chat))
    {
        return;
    }
    // Only the rows in the menu's snapshot move. Leave every unseen peer in its slot.
    let mut changed = false;
    for (slot, chat) in rule
        .pinned_peers
        .iter_mut()
        .filter(|peer| requested.contains(*peer))
        .zip(order)
    {
        changed |= *slot != chat;
        *slot = chat;
    }
    if changed {
        handle_save_folder(c, rule);
    }
}

pub(super) fn edit_folder(c: &mut TelegramClient, original: &FolderRule, rule: FolderRule) {
    if c.folder_editor.busy {
        return;
    }
    if original.id != rule.id
        || !c.dialog_filters.iter().any(|filter| {
            filter.id() == rule.id && &FolderRule::from_dialog_filter_rule(filter) == original
        })
    {
        set_error(
            c,
            "This folder changed on another device. Review the latest version before saving.",
        );
        return;
    }
    handle_save_folder(c, rule);
}

fn start_write(
    c: &mut TelegramClient,
    request: &impl crangram_tl::TlFunction,
    pending: PendingRpc,
) {
    match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, request, pending) {
        Ok(_) => begin(c),
        Err(reason) => set_error(c, reason),
    }
}

pub(crate) fn handle_save_folder(c: &mut TelegramClient, mut rule: FolderRule) {
    if c.folder_editor.busy {
        return;
    }
    rule.normalize();
    if rule.title.is_empty() {
        set_error(c, "Folder name cannot be empty");
        return;
    }
    if rule.title.chars().count() > MAX_FOLDER_TITLE_CHARS {
        set_error(
            c,
            format!("Folder name must be at most {MAX_FOLDER_TITLE_CHARS} characters"),
        );
        return;
    }
    if !rule.has_inclusion() {
        set_error(c, "Include at least one chat type or specific chat");
        return;
    }
    if rule.id < 0 || rule.id == 1 {
        set_error(c, "Cannot overwrite built-in chat folders");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect before saving chat folders");
        return;
    }

    let limits = c.folder_editor.limits;
    let creating = rule.id == 0;
    let id = if creating {
        if !limits.can_create(c.dialog_filters.len()) {
            set_error(c, "The account has reached its chat folder limit.");
            return;
        }
        let Some(next) = allocate_folder_id(c) else {
            set_error(c, "No free chat folder slots remain");
            return;
        };
        next
    } else {
        rule.id
    };
    rule.id = id;
    // An unchanged form must preserve newer metadata from another session.
    let tag = rule.appearance.pending_tag.take();
    if tag.is_some() && (!c.is_premium() || !c.folder_editor.tags_enabled) {
        set_error(c, "Folder colors require Premium and enabled folder tags");
        return;
    }
    let before = if creating {
        rule.appearance.tag_color = None;
        crate::folders::FolderUsage::default()
    } else if let Some(existing) = c.dialog_filters.iter().find(|f| f.id() == id) {
        rule.preserve_appearance(existing);
        rule.is_chatlist = matches!(existing, crate::updates::DialogFilterRule::Chatlist { .. });
        rule.normalize();
        crate::folders::FolderUsage::from(existing)
    } else {
        set_error(c, "This folder is no longer available.");
        return;
    };
    if let Some(error) = limits.check_usage(&rule, before) {
        set_error(c, error);
        return;
    }

    if let Some(tag) = tag {
        rule.appearance.tag_color = Some(tag.wire());
    }
    let tl_filter = match rule.to_tl(|chat| resolve_folder_peer(c, chat)) {
        Ok(filter) => filter,
        Err(missing) => {
            set_error(
                c,
                format!(
                    "Cannot save folder: peer {} is not loaded yet. Reload chats and retry.",
                    missing.stable_key()
                ),
            );
            return;
        }
    };
    let req = functions::messages::UpdateDialogFilter {
        id,
        filter: Some(tl_filter),
    };
    start_write(
        c,
        &req,
        PendingRpc::UpdateDialogFilter {
            id,
            saved: Some(Box::new(rule)),
        },
    );
}

pub(crate) fn handle_delete_folder(c: &mut TelegramClient, id: i32) {
    if c.folder_editor.busy {
        return;
    }
    if id < MIN_CUSTOM_FOLDER_ID {
        set_error(c, "Built-in folders cannot be deleted");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect before deleting a chat folder");
        return;
    }
    let req = functions::messages::UpdateDialogFilter { id, filter: None };
    start_write(c, &req, PendingRpc::UpdateDialogFilter { id, saved: None });
}

pub(crate) fn handle_reorder_folders(c: &mut TelegramClient, requested: Vec<i32>) {
    if c.folder_editor.busy {
        return;
    }
    let premium = c.is_premium();
    let mut order = Vec::with_capacity(c.dialog_filters.len() + 1);
    for id in requested {
        let custom = id >= MIN_CUSTOM_FOLDER_ID && c.dialog_filters.iter().any(|f| f.id() == id);
        if (custom || (premium && id == 0)) && !order.contains(&id) {
            order.push(id);
        }
    }
    for existing in &c.dialog_filters {
        let id = existing.id();
        if id >= MIN_CUSTOM_FOLDER_ID && !order.contains(&id) {
            order.push(id);
        }
    }
    if premium && !order.contains(&0) {
        order.insert(c.folder_editor.all_chats_position.min(order.len()), 0);
    }
    if order.len() < 2 {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect before reordering chat folders");
        return;
    }
    let req = functions::messages::UpdateDialogFiltersOrder {
        order: order.clone(),
    };
    start_write(c, &req, PendingRpc::UpdateDialogFiltersOrder { order });
}

pub(crate) fn on_folder_updated(
    c: &mut TelegramClient,
    id: i32,
    saved: Option<Box<FolderRule>>,
    body: &[u8],
) {
    c.folder_editor.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        set_error(c, "Telegram rejected the folder update");
        return;
    }
    c.folder_editor.error = None;
    if let Some(rule) = saved {
        c.folder_editor.confirm(id);
        let title = rule.title.clone();
        upsert_dialog_filter(c, rule.into_dialog_filter_rule());
        c.status_banner = Some(format!("Saved folder \"{title}\""));
    } else {
        remove_dialog_filter(c, id);
        c.status_banner = Some("Chat folder deleted".into());
    }
    sync::recompute_folder_unreads(c);
    c.mark_dirty();
}

pub(crate) fn on_folders_reordered(c: &mut TelegramClient, order: Vec<i32>, body: &[u8]) {
    c.folder_editor.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.folder_editor.error = Some("Telegram rejected the new folder order".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    c.folder_editor.error = None;
    apply_order(c, &order);
    sync::recompute_folder_unreads(c);
    c.status_banner = Some("Chat folder order updated".into());
    c.mark_dirty();
}

pub(crate) fn on_folder_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    set_error(c, format_rpc_error(err));
}

pub(crate) fn remember_filter_peers(c: &mut TelegramClient, filter: &enums::DialogFilter) {
    let raw_peers: Vec<&enums::InputPeer> = match filter {
        enums::DialogFilter::DialogFilter(f) => f
            .pinned_peers
            .iter()
            .chain(f.include_peers.iter())
            .chain(f.exclude_peers.iter())
            .collect(),
        enums::DialogFilter::Chatlist(f) => f
            .pinned_peers
            .iter()
            .chain(f.include_peers.iter())
            .collect(),
        enums::DialogFilter::Default(_) => Vec::new(),
    };
    for peer in raw_peers {
        if let Some(chat_id) = crate::updates::input_peer_to_chat_id(peer, c.session.user_id) {
            c.folder_peer_cache
                .insert(chat_id.stable_key(), peer.clone());
        }
    }
}

pub(crate) fn on_update_dialog_filter(
    c: &mut TelegramClient,
    id: i32,
    filter: Option<&enums::DialogFilter>,
) {
    // A late pin or edit confirmation must not restore a deleted or replaced filter.
    let incoming = filter.and_then(|f| extract_dialog_filter_rule(f, c.session.user_id));
    let request = c.pending_rpcs.iter().find_map(|(&key, rpc)| {
        matches!(rpc, PendingRpc::UpdateDialogFilter { id: pending, .. } if *pending == id)
            .then_some(key)
    });
    if let Some(key) = request
        && let Some(PendingRpc::UpdateDialogFilter { saved, .. }) = c.pending_rpcs.remove(&key)
    {
        c.folder_editor.busy = false;
        match (saved, incoming.as_ref()) {
            (Some(expected), Some(actual))
                if expected.as_ref() == &FolderRule::from_dialog_filter_rule(actual) =>
            {
                c.folder_editor.confirm(id)
            }
            (None, None) if filter.is_none() => c.folder_editor.error = None,
            _ => set_error(
                c,
                "Another device changed this folder before Telegram confirmed the edit.",
            ),
        }
    }
    if let Some(f) = filter {
        remember_filter_peers(c, f);
        if let Some(rule) = incoming
            && rule.id() >= MIN_CUSTOM_FOLDER_ID
        {
            upsert_dialog_filter(c, rule);
        }
    } else {
        remove_dialog_filter(c, id);
    }
    sync::recompute_folder_unreads(c);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_update_dialog_filter_order(c: &mut TelegramClient, order: &[i32]) {
    // A server push can overtake the acknowledgement of a local drag.
    let mut superseded = false;
    c.pending_rpcs.retain(|_, rpc| {
        let pending = matches!(rpc, PendingRpc::UpdateDialogFiltersOrder { .. });
        superseded |= pending;
        !pending
    });
    if superseded {
        c.folder_editor.busy = false;
    }
    apply_order(c, order);
    sync::recompute_folder_unreads(c);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_update_dialog_filters(c: &mut TelegramClient) {
    if c.link.is_ready() {
        c.send_rpc_tracked(
            &functions::messages::GetDialogFilters,
            PendingRpc::GetDialogFilters,
        );
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.folder_editor.busy {
        c.folder_editor.busy = false;
        c.folder_editor.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.folders.clear();
    c.default_folder_id = None;
    c.active_folder_id = 0;
    c.folder_manually_selected = false;
    c.folder_editor = crate::FolderEditorState::default();
    c.folder_plans = super::account_limits::FolderPlans::default();
    c.folder_peer_cache.clear();
}

pub(crate) fn snapshot_folder_rules(c: &TelegramClient) -> Vec<FolderRule> {
    c.dialog_filters
        .iter()
        .map(FolderRule::from_dialog_filter_rule)
        .collect()
}

fn resolve_folder_peer(c: &TelegramClient, chat: ChatId) -> Option<enums::InputPeer> {
    if let Some(cached) = c.folder_peer_cache.get(&chat.stable_key()) {
        return Some(cached.clone());
    }
    match chat {
        ChatId::User(uid) => {
            if c.session.user_id == Some(uid) {
                return Some(enums::InputPeer::Self_(
                    crangram_tl::api::types::InputPeerSelf,
                ));
            }
            if c.users.contains_key(&uid)
                || c.dialogs
                    .get(&chat.stable_key())
                    .is_some_and(|d| d.access_hash != 0)
            {
                c.input_peer_for(chat)
            } else {
                None
            }
        }
        ChatId::Group(gid) => {
            if c.chats.contains_key(&gid) || c.dialogs.contains_key(&chat.stable_key()) {
                c.input_peer_for(chat)
            } else {
                None
            }
        }
        ChatId::Channel(cid) => {
            if c.chats.get(&cid).is_some_and(|r| r.access_hash != 0)
                || c.dialogs
                    .get(&chat.stable_key())
                    .is_some_and(|d| d.access_hash != 0)
            {
                c.input_peer_for(chat)
            } else {
                None
            }
        }
        ChatId::Secret(_) => None,
    }
}

fn allocate_folder_id(c: &TelegramClient) -> Option<i32> {
    (MIN_CUSTOM_FOLDER_ID..=MAX_CUSTOM_FOLDER_ID)
        .find(|&candidate| !c.dialog_filters.iter().any(|f| f.id() == candidate))
}

fn upsert_dialog_filter(c: &mut TelegramClient, rule: crate::updates::DialogFilterRule) {
    if let Some(existing) = c.dialog_filters.iter_mut().find(|f| f.id() == rule.id()) {
        *existing = rule;
    } else {
        c.dialog_filters.push(rule);
    }
}

fn remove_dialog_filter(c: &mut TelegramClient, id: i32) {
    if let Some(index) = c.dialog_filters.iter().position(|f| f.id() == id) {
        if index < c.folder_editor.all_chats_position {
            c.folder_editor.all_chats_position -= 1;
        }
        c.dialog_filters.remove(index);
    }
    if c.active_folder_id == id {
        c.active_folder_id = 0;
    }
    if c.default_folder_id == Some(id) {
        c.default_folder_id = None;
        let _ = crate::storage::save_default_launch_folder_for_session(&c.session, None);
    }
}

fn apply_order(c: &mut TelegramClient, order: &[i32]) {
    let mut ordered = Vec::with_capacity(c.dialog_filters.len());
    c.folder_editor.all_chats_position = 0;
    for &id in order {
        if id == 0 {
            c.folder_editor.all_chats_position = ordered.len();
        } else if let Some(pos) = c.dialog_filters.iter().position(|f| f.id() == id) {
            ordered.push(c.dialog_filters.remove(pos));
        }
    }
    ordered.append(&mut c.dialog_filters);
    c.dialog_filters = ordered;
}

fn set_error(c: &mut TelegramClient, message: impl Into<String>) {
    c.folder_editor.busy = false;
    c.folder_editor.error = Some(message.into());
    c.status_banner.clone_from(&c.folder_editor.error);
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}
