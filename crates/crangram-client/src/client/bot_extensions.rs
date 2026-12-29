// Client RPC orchestration for bot URL login confirmation, requested peer selection,
// and Telegram Games high scores, updates, and score sharing (B03).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, random_i64, sync, tracked_rpc};
use crate::{
    ActiveGameSession, BotExtensionsState, ChatId, DirtySlices, GameHighScoreRow, GameScoreUpdate,
    MAX_REQUESTED_PEERS_LIMIT, MessageAttachment, RequestedPeerCandidate, RequestedPeerRequest,
    UrlAuthDecision, UrlAuthPrompt, UrlAuthTarget,
    bot_extensions::{filter_requested_peer_candidates, format_game_score_share},
};

#[derive(Clone, Debug, Default)]
pub(crate) struct BotExtensionsRuntime {
    pub(crate) state: BotExtensionsState,
    pub(crate) url_auth_seq: u64,
    pub(crate) peer_picker_seq: u64,
    pub(crate) game_seq: u64,
}

pub(crate) fn handle_request_url_auth(c: &mut TelegramClient, target: UrlAuthTarget) {
    let trimmed_url = target.url.trim();
    if trimmed_url.is_empty() {
        set_error(c, "Bot login URL is empty.".into());
        return;
    }
    if target.chat.is_some_and(ChatId::is_secret) {
        set_error(c, "Bot login is not available in secret chats.".into());
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to confirm bot login.".into());
        return;
    }
    let (peer, msg_id, button_id) = match (
        target.chat.and_then(|chat| c.input_peer_for(chat)),
        target.message_id.and_then(|id| i32::try_from(id).ok()),
        target.button_id,
    ) {
        (Some(p), Some(m), Some(b)) => (Some(p), Some(m), Some(b)),
        _ => (None, None, None),
    };
    let req = functions::messages::RequestUrlAuth {
        peer,
        msg_id,
        button_id,
        url: Some(trimmed_url.to_owned()),
        in_app_origin: None,
    };
    c.bot_ext.url_auth_seq = c.bot_ext.url_auth_seq.wrapping_add(1);
    let seq = c.bot_ext.url_auth_seq;
    c.bot_ext.state.url_auth_loading = true;
    c.bot_ext.state.url_auth_prompt = None;
    c.bot_ext.state.url_auth_accepted_url = None;
    c.bot_ext.state.error = None;
    c.bot_ext.state.status_message = None;
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::RequestUrlAuth {
            seq,
            target: UrlAuthTarget {
                url: trimmed_url.to_owned(),
                ..target
            },
        },
    ) {
        c.bot_ext.state.url_auth_loading = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn on_request_url_auth(
    c: &mut TelegramClient,
    seq: u64,
    target: UrlAuthTarget,
    body: &[u8],
) {
    if seq != c.bot_ext.url_auth_seq {
        return;
    }
    c.bot_ext.state.url_auth_loading = false;
    let Ok(result) = enums::UrlAuthResult::from_bytes(body) else {
        set_error(c, "Unexpected bot login response from Telegram.".into());
        return;
    };
    match result {
        enums::UrlAuthResult::Request(req) => {
            let (bot_id, bot_title, bot_username) = decode_bot_user(&req.bot);
            c.bot_ext.state.url_auth_prompt = Some(UrlAuthPrompt {
                target,
                bot_id,
                bot_title,
                bot_username,
                domain: req.domain,
                request_write_access: req.request_write_access,
                request_phone_number: req.request_phone_number,
                match_codes_first: req.match_codes_first,
                is_app: req.is_app,
                request_wallet: req.request_wallet,
                browser: req.browser.filter(|v| !v.trim().is_empty()),
                platform: req.platform.filter(|v| !v.trim().is_empty()),
                region: req.region.filter(|v| !v.trim().is_empty()),
                match_codes: req.match_codes.unwrap_or_default(),
            });
            c.bot_ext.state.error = None;
        }
        enums::UrlAuthResult::Accepted(acc) => {
            c.bot_ext.state.url_auth_prompt = None;
            c.bot_ext.state.url_auth_accepted_url = acc.url.or(Some(target.url));
            c.bot_ext.state.status_message = Some("Bot login confirmed.".into());
            c.bot_ext.state.error = None;
        }
        enums::UrlAuthResult::Default(_) => {
            c.bot_ext.state.url_auth_prompt = None;
            c.bot_ext.state.url_auth_accepted_url = Some(target.url);
            c.bot_ext.state.status_message =
                Some("This link does not require Telegram login; opening directly.".into());
            c.bot_ext.state.error = None;
        }
    }
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_accept_url_auth(c: &mut TelegramClient, decision: UrlAuthDecision) {
    let Some(prompt) = c.bot_ext.state.url_auth_prompt.clone() else {
        return;
    };
    if prompt.request_wallet {
        set_error(
            c,
            "Wallet login authorization is not supported in CranGram.".into(),
        );
        return;
    }
    let trimmed_code = decision
        .match_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if prompt.match_codes_first && trimmed_code.is_none() {
        set_error(
            c,
            "Select or enter the verification match code before confirming login.".into(),
        );
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to authorize login.".into());
        return;
    }
    let target = prompt.target;
    let (peer, msg_id, button_id) = match (
        target.chat.and_then(|chat| c.input_peer_for(chat)),
        target.message_id.and_then(|id| i32::try_from(id).ok()),
        target.button_id,
    ) {
        (Some(p), Some(m), Some(b)) => (Some(p), Some(m), Some(b)),
        _ => (None, None, None),
    };
    let req = functions::messages::AcceptUrlAuth {
        write_allowed: prompt.request_write_access && decision.write_allowed,
        share_phone_number: prompt.request_phone_number && decision.share_phone_number,
        peer,
        msg_id,
        button_id,
        url: Some(target.url.clone()),
        match_code: trimmed_code,
        tonconnect_session: None,
    };
    c.bot_ext.url_auth_seq = c.bot_ext.url_auth_seq.wrapping_add(1);
    let seq = c.bot_ext.url_auth_seq;
    c.bot_ext.state.url_auth_loading = true;
    c.bot_ext.state.error = None;
    c.bot_ext.state.status_message = None;
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::AcceptUrlAuth {
            seq,
            fallback_url: target.url,
        },
    ) {
        c.bot_ext.state.url_auth_loading = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn on_accept_url_auth(
    c: &mut TelegramClient,
    seq: u64,
    fallback_url: String,
    body: &[u8],
) {
    if seq != c.bot_ext.url_auth_seq {
        return;
    }
    c.bot_ext.state.url_auth_loading = false;
    let Ok(result) = enums::UrlAuthResult::from_bytes(body) else {
        set_error(
            c,
            "Unexpected login authorization reply from Telegram.".into(),
        );
        return;
    };
    match result {
        enums::UrlAuthResult::Accepted(acc) => {
            c.bot_ext.state.url_auth_prompt = None;
            c.bot_ext.state.url_auth_accepted_url = acc.url.or(Some(fallback_url));
            c.bot_ext.state.status_message = Some("Authorized Telegram login.".into());
            c.bot_ext.state.error = None;
        }
        enums::UrlAuthResult::Default(_) => {
            c.bot_ext.state.url_auth_prompt = None;
            c.bot_ext.state.url_auth_accepted_url = Some(fallback_url);
            c.bot_ext.state.status_message = Some("Opened link without login.".into());
            c.bot_ext.state.error = None;
        }
        enums::UrlAuthResult::Request(_) => {
            set_error(
                c,
                "Telegram requested additional login confirmation.".into(),
            );
        }
    }
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_cancel_url_auth(c: &mut TelegramClient) {
    c.bot_ext.url_auth_seq = c.bot_ext.url_auth_seq.wrapping_add(1);
    c.bot_ext.state.url_auth_loading = false;
    c.bot_ext.state.url_auth_prompt = None;
    c.bot_ext.state.url_auth_accepted_url = None;
    c.bot_ext.state.error = None;
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_open_requested_peer_picker(
    c: &mut TelegramClient,
    mut request: RequestedPeerRequest,
) {
    if request.chat.is_secret() {
        set_error(c, "Peer sharing is not available in secret chats.".into());
        return;
    }
    request.max_quantity = request.max_quantity.clamp(1, MAX_REQUESTED_PEERS_LIMIT);
    let all_candidates = collect_local_peer_candidates(c);
    let filtered = filter_requested_peer_candidates(&request.filter, &all_candidates);
    c.bot_ext.peer_picker_seq = c.bot_ext.peer_picker_seq.wrapping_add(1);
    c.bot_ext.state.peer_picker = Some(request);
    c.bot_ext.state.peer_candidates = filtered;
    c.bot_ext.state.submitting_peers = false;
    c.bot_ext.state.error = None;
    c.bot_ext.state.status_message = None;
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_submit_requested_peers(c: &mut TelegramClient, selected: Vec<ChatId>) {
    let Some(req_info) = c.bot_ext.state.peer_picker.clone() else {
        return;
    };
    if c.bot_ext.state.submitting_peers {
        return;
    }
    if selected.is_empty() {
        set_error(c, "Select at least one peer to share with the bot.".into());
        return;
    }
    if selected.len() > req_info.max_quantity {
        set_error(
            c,
            format!(
                "This bot allows selecting at most {} peer(s).",
                req_info.max_quantity
            ),
        );
        return;
    }
    let Some(bot_peer) = c.input_peer_for(req_info.chat) else {
        set_error(c, "Bot chat is unavailable.".into());
        return;
    };
    let Ok(msg_id) = i32::try_from(req_info.message_id) else {
        set_error(c, "Invalid bot request message ID.".into());
        return;
    };
    let mut input_peers = Vec::with_capacity(selected.len());
    for peer_id in &selected {
        let Some(input_peer) = c.input_peer_for(*peer_id) else {
            set_error(c, "One of the selected peers is unavailable.".into());
            return;
        };
        input_peers.push(input_peer);
    }
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to share peers with the bot.".into());
        return;
    }
    c.bot_ext.peer_picker_seq = c.bot_ext.peer_picker_seq.wrapping_add(1);
    let seq = c.bot_ext.peer_picker_seq;
    c.bot_ext.state.submitting_peers = true;
    c.bot_ext.state.error = None;
    c.bot_ext.state.status_message = None;
    let req = functions::messages::SendBotRequestedPeer {
        peer: bot_peer,
        msg_id: Some(msg_id),
        webapp_req_id: None,
        button_id: req_info.button_id,
        requested_peers: input_peers,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SendBotRequestedPeer {
            seq,
            count: selected.len(),
        },
    ) {
        c.bot_ext.state.submitting_peers = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn on_requested_peers_sent(
    c: &mut TelegramClient,
    seq: u64,
    count: usize,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    if seq != c.bot_ext.peer_picker_seq {
        return;
    }
    c.bot_ext.state.submitting_peers = false;
    c.bot_ext.state.peer_picker = None;
    c.bot_ext.state.peer_candidates.clear();
    c.bot_ext.state.error = None;
    c.bot_ext.state.status_message = Some(format!("Shared {count} selected peer(s) with bot."));
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_close_requested_peer_picker(c: &mut TelegramClient) {
    c.bot_ext.peer_picker_seq = c.bot_ext.peer_picker_seq.wrapping_add(1);
    c.bot_ext.state.submitting_peers = false;
    c.bot_ext.state.peer_picker = None;
    c.bot_ext.state.peer_candidates.clear();
    c.bot_ext.state.error = None;
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_open_game(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if chat.is_secret() {
        set_error(
            c,
            "Telegram Games are not available in secret chats.".into(),
        );
        return;
    }
    let Ok(msg_id) = i32::try_from(message_id) else {
        set_error(c, "Invalid game message ID.".into());
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Game chat is unavailable.".into());
        return;
    };
    let (title, description) = lookup_game_metadata(c, chat, message_id);
    c.bot_ext.game_seq = c.bot_ext.game_seq.wrapping_add(1);
    let seq = c.bot_ext.game_seq;
    c.bot_ext.state.active_game = Some(ActiveGameSession {
        chat,
        message_id,
        title,
        description,
        launch_url: None,
        scores: Vec::new(),
        loading: true,
        submitting_score: false,
    });
    c.bot_ext.state.error = None;
    c.bot_ext.state.status_message = None;
    if !c.link.is_ready() {
        if let Some(game) = &mut c.bot_ext.state.active_game {
            game.loading = false;
        }
        set_error(c, "Connect to Telegram to load game scores.".into());
        return;
    }
    let scores_req = functions::messages::GetGameHighScores {
        peer: peer.clone(),
        id: msg_id,
        user_id: enums::InputUser::Self_(types::InputUserSelf),
    };
    let launch_req = functions::messages::GetBotCallbackAnswer {
        game: true,
        peer,
        msg_id,
        data: None,
        password: None,
    };
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &scores_req,
        PendingRpc::GetGameHighScores { seq },
    );
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &launch_req,
        PendingRpc::LaunchGameCallback { seq },
    );
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_refresh_game_scores(c: &mut TelegramClient) {
    let Some(game) = c.bot_ext.state.active_game.as_ref() else {
        return;
    };
    let chat = game.chat;
    let message_id = game.message_id;
    let Ok(msg_id) = i32::try_from(message_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Game chat is unavailable.".into());
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to refresh scores.".into());
        return;
    }
    c.bot_ext.game_seq = c.bot_ext.game_seq.wrapping_add(1);
    let seq = c.bot_ext.game_seq;
    if let Some(active) = &mut c.bot_ext.state.active_game {
        active.loading = true;
    }
    c.bot_ext.state.error = None;
    let req = functions::messages::GetGameHighScores {
        peer,
        id: msg_id,
        user_id: enums::InputUser::Self_(types::InputUserSelf),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetGameHighScores { seq },
    ) {
        if let Some(active) = &mut c.bot_ext.state.active_game {
            active.loading = false;
        }
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn on_game_high_scores(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.bot_ext.game_seq {
        return;
    }
    let Ok(resp) = types::messages::HighScores::from_bytes(body) else {
        if let Some(active) = &mut c.bot_ext.state.active_game {
            active.loading = false;
        }
        set_error(
            c,
            "Unexpected game high-scores payload from Telegram.".into(),
        );
        return;
    };
    let mut names: HashMap<i64, String> = HashMap::new();
    for user in &resp.users {
        let (uid, title, _) = decode_bot_user(user);
        if uid != 0 {
            names.insert(uid, title);
        }
    }
    let self_uid = c.session.user_id;
    let mut rows: Vec<GameHighScoreRow> = resp
        .scores
        .into_iter()
        .map(|row| {
            let display_name = names
                .get(&row.user_id)
                .cloned()
                .or_else(|| {
                    c.users
                        .get(&row.user_id)
                        .map(crate::updates::UserRecord::display_name)
                })
                .unwrap_or_else(|| format!("Player {}", row.user_id));
            GameHighScoreRow {
                pos: row.pos,
                user_id: row.user_id,
                display_name,
                score: row.score,
                is_self: self_uid == Some(row.user_id),
            }
        })
        .collect();
    rows.sort_by_key(|r| r.pos);
    if let Some(active) = &mut c.bot_ext.state.active_game {
        active.scores = rows;
        active.loading = false;
    }
    c.bot_ext.state.error = None;
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn on_launch_game_callback(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.bot_ext.game_seq {
        return;
    }
    let Ok(answer) = types::messages::BotCallbackAnswer::from_bytes(body) else {
        return;
    };
    if let Some(active) = &mut c.bot_ext.state.active_game {
        active.launch_url = answer.url.filter(|u| !u.trim().is_empty());
        if active.launch_url.is_some() {
            c.bot_ext.state.status_message = Some("Game launch URL ready.".into());
        } else if let Some(msg) = answer.message.filter(|m| !m.trim().is_empty()) {
            c.bot_ext.state.status_message = Some(msg);
        }
    }
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_submit_game_score(c: &mut TelegramClient, update: GameScoreUpdate) {
    let Some(game) = c.bot_ext.state.active_game.as_ref() else {
        return;
    };
    if game.submitting_score {
        return;
    }
    if update.score < 0 {
        set_error(c, "Game score must be 0 or greater.".into());
        return;
    }
    let chat = game.chat;
    let Ok(msg_id) = i32::try_from(game.message_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Game chat is unavailable.".into());
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to submit a game score.".into());
        return;
    }
    c.bot_ext.game_seq = c.bot_ext.game_seq.wrapping_add(1);
    let seq = c.bot_ext.game_seq;
    if let Some(active) = &mut c.bot_ext.state.active_game {
        active.submitting_score = true;
    }
    c.bot_ext.state.error = None;
    c.bot_ext.state.status_message = None;
    let req = functions::messages::SetGameScore {
        edit_message: update.edit_message,
        force: update.force,
        peer,
        id: msg_id,
        user_id: enums::InputUser::Self_(types::InputUserSelf),
        score: update.score,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SetGameScore {
            seq,
            score: update.score,
        },
    ) {
        if let Some(active) = &mut c.bot_ext.state.active_game {
            active.submitting_score = false;
        }
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn on_game_score_updated(
    c: &mut TelegramClient,
    seq: u64,
    score: i32,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    if seq != c.bot_ext.game_seq {
        return;
    }
    if let Some(active) = &mut c.bot_ext.state.active_game {
        active.submitting_score = false;
    }
    c.bot_ext.state.status_message = Some(format!("Game score updated to {score}."));
    c.bot_ext.state.error = None;
    handle_refresh_game_scores(c);
}

pub(crate) fn handle_share_game_score(c: &mut TelegramClient, target_chat: ChatId) {
    let Some(game) = c.bot_ext.state.active_game.as_ref() else {
        return;
    };
    if target_chat.is_secret() {
        set_error(
            c,
            "Cannot share cloud game scores into secret chats.".into(),
        );
        return;
    }
    let Some(peer) = c.input_peer_for(target_chat) else {
        set_error(c, "Target chat is unavailable for sharing score.".into());
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to share your score.".into());
        return;
    }
    let self_row = game
        .scores
        .iter()
        .find(|row| row.is_self)
        .or_else(|| game.scores.first());
    let (score, rank) = self_row.map_or((0, None), |r| (r.score, Some(r.pos)));
    let text = format_game_score_share(&game.title, score, rank);
    let req = functions::messages::SendMessage {
        no_webpage: true,
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer,
        reply_to: None,
        message: text,
        random_id: random_i64(),
        reply_markup: None,
        entities: None,
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: None,
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
        rich_message: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ShareGameScore,
    ) {
        set_error(c, err);
        return;
    }
    c.bot_ext.state.status_message = Some("Shared game score to chat.".into());
    c.bot_ext.state.error = None;
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn on_game_score_shared(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    sync::handle_updates_bytes(c, body, now_ms);
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn handle_close_game(c: &mut TelegramClient) {
    c.bot_ext.game_seq = c.bot_ext.game_seq.wrapping_add(1);
    c.bot_ext.state.active_game = None;
    c.bot_ext.state.error = None;
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.bot_ext.state.url_auth_loading = false;
    c.bot_ext.state.submitting_peers = false;
    if let Some(active) = &mut c.bot_ext.state.active_game {
        active.loading = false;
        active.submitting_score = false;
    }
    set_error(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let had_work = c.bot_ext.state.url_auth_loading
        || c.bot_ext.state.submitting_peers
        || c.bot_ext
            .state
            .active_game
            .as_ref()
            .is_some_and(|g| g.loading || g.submitting_score);
    c.bot_ext.url_auth_seq = c.bot_ext.url_auth_seq.wrapping_add(1);
    c.bot_ext.peer_picker_seq = c.bot_ext.peer_picker_seq.wrapping_add(1);
    c.bot_ext.game_seq = c.bot_ext.game_seq.wrapping_add(1);
    c.bot_ext.state.url_auth_loading = false;
    c.bot_ext.state.submitting_peers = false;
    if let Some(active) = &mut c.bot_ext.state.active_game {
        active.loading = false;
        active.submitting_score = false;
    }
    if had_work {
        c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.bot_ext = BotExtensionsRuntime::default();
}

fn collect_local_peer_candidates(c: &TelegramClient) -> Vec<RequestedPeerCandidate> {
    let mut out = Vec::with_capacity(c.users.len() + c.chats.len());
    for user in c.users.values() {
        if user.is_self {
            continue;
        }
        let chat = ChatId::User(user.id);
        out.push(RequestedPeerCandidate {
            chat,
            title: user.display_name(),
            username: user.username.clone(),
            is_bot: user.is_bot,
            is_group: false,
            is_broadcast: false,
            is_forum: false,
            is_creator: false,
            avatar_color: avatar_color_for(chat),
        });
    }
    for record in c.chats.values() {
        let chat = if record.is_channel {
            ChatId::Channel(record.id)
        } else {
            ChatId::Group(record.id)
        };
        let is_broadcast = record.is_broadcast && !record.is_megagroup;
        out.push(RequestedPeerCandidate {
            chat,
            title: record.title.clone(),
            username: record.username.clone(),
            is_bot: false,
            is_group: !is_broadcast,
            is_broadcast,
            is_forum: record.is_forum,
            is_creator: record.is_creator,
            avatar_color: avatar_color_for(chat),
        });
    }
    out
}

fn lookup_game_metadata(c: &TelegramClient, chat: ChatId, message_id: i64) -> (String, String) {
    if let Some(messages) = c.messages.get(&chat.stable_key())
        && let Some(msg) = messages.iter().find(|m| m.id == message_id)
        && let Some(MessageAttachment::InfoCard {
            title, subtitle, ..
        }) = &msg.attachment
    {
        return (title.clone(), subtitle.clone());
    }
    ("Telegram Game".to_owned(), String::new())
}

fn decode_bot_user(user: &enums::User) -> (i64, String, Option<String>) {
    match user {
        enums::User::User(u) => {
            let first = u.first_name.as_deref().unwrap_or_default().trim();
            let last = u.last_name.as_deref().unwrap_or_default().trim();
            let full = match (first.is_empty(), last.is_empty()) {
                (false, false) => format!("{first} {last}"),
                (false, true) => first.to_owned(),
                (true, false) => last.to_owned(),
                (true, true) => u
                    .username
                    .as_deref()
                    .map_or_else(|| format!("Bot {}", u.id), |name| format!("@{name}")),
            };
            (u.id, full, u.username.clone())
        }
        enums::User::Empty(e) => (e.id, format!("User {}", e.id), None),
    }
}

fn avatar_color_for(chat: ChatId) -> u8 {
    (chat.stable_key().unsigned_abs() % 8) as u8
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.bot_ext.state.error = Some(message);
    c.mark_dirty_slices(DirtySlices::BOT_EXTENSIONS);
}
