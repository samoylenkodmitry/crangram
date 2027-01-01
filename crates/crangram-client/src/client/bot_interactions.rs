//! Client RPC orchestration and TL decoding for bot start parameters, command discovery,
//! menu buttons, reply keyboards, inline callback buttons, and inline query results (`B01`).

use std::collections::{HashMap, HashSet, VecDeque};

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, random_i64, sync, tracked_rpc};
use crate::{
    BotCallbackFeedback, BotChatState, BotCommandItem, BotMenuAction, ChatId, DirtySlices,
    InlineBotResultItem, InlineButtonAction, InlineKeyboardButton, InlineQueryState,
    InlineSwitchPmPrompt, MessageInlineKeyboard, ReplyKeyboardButton, ReplyKeyboardButtonKind,
    ReplyKeyboardState, bot_interactions::validate_start_param,
};

const MAX_INLINE_KEYBOARDS: usize = 128;
const MAX_RESOLVED_INLINE_BOTS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineBotPage {
    Replace,
    Append,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallbackButtonKind {
    Data,
    Game,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct BotRuntimeStore {
    pub(crate) descriptions: HashMap<i64, String>,
    pub(crate) commands_by_chat: HashMap<i64, Vec<BotCommandItem>>,
    pub(crate) menu_by_chat: HashMap<i64, BotMenuAction>,
    pub(crate) reply_keyboards: HashMap<i64, ReplyKeyboardState>,
    pub(crate) force_replies: HashMap<i64, (i64, Option<String>)>,
    pub(crate) inline_keyboards: HashMap<(i64, i64), MessageInlineKeyboard>,
    pub(crate) inline_keyboard_order: VecDeque<(i64, i64)>,
    pub(crate) resolved_bots: HashMap<String, (i64, i64)>,
    pub(crate) resolved_bot_order: VecDeque<String>,
    pub(crate) pending_inline: Option<(u64, ChatId, String, String, String)>,
    pub(crate) inline_seq: u64,
    pub(crate) start_seq: u64,
    pub(crate) callback_seq: u64,
    pub(crate) checkout_seq: u64,
    pub(crate) saved_form: Option<super::checkout::provider::Form>,
    pub(crate) giveaway_order: Option<std::sync::Arc<super::checkout::GiveawayOrder>>,
    pub(crate) provider_payments:
        HashMap<super::checkout::provider::Source, super::checkout::provider::Charge>,
    pub(crate) stars_form: Option<i64>,
    pub(crate) star_payments: HashMap<(ChatId, i64), (u64, crate::StarPayment)>,
    pub(crate) checkout: Option<crate::Checkout>,
    pub(crate) giveaways: HashSet<i64>,
    pub(crate) receipt_seq: u64,
    pub(crate) receipt: Option<crate::PaymentReceipt>,
    pub(crate) callback_in_flight: Option<(ChatId, i64)>,
    pub(crate) callback_feedback: Option<BotCallbackFeedback>,
    pub(crate) inline_query: InlineQueryState,
    pub(crate) starting_bot: bool,
    pub(crate) status_message: Option<String>,
    pub(crate) error: Option<String>,
}

impl BotRuntimeStore {
    fn put_inline_keyboard(
        &mut self,
        chat_key: i64,
        message_id: i64,
        keyboard: MessageInlineKeyboard,
    ) {
        let key = (chat_key, message_id);
        if !self.inline_keyboards.contains_key(&key) {
            while self.inline_keyboard_order.len() >= MAX_INLINE_KEYBOARDS {
                if let Some(old) = self.inline_keyboard_order.pop_front() {
                    self.inline_keyboards.remove(&old);
                }
            }
            self.inline_keyboard_order.push_back(key);
        }
        self.inline_keyboards.insert(key, keyboard);
    }

    fn remove_inline_keyboard(&mut self, chat_key: i64, message_id: i64) {
        let key = (chat_key, message_id);
        if self.inline_keyboards.remove(&key).is_some() {
            self.inline_keyboard_order.retain(|k| k != &key);
        }
    }

    fn put_resolved_bot(&mut self, username: String, user_id: i64, access_hash: i64) {
        if !self.resolved_bots.contains_key(&username) {
            while self.resolved_bot_order.len() >= MAX_RESOLVED_INLINE_BOTS {
                if let Some(old) = self.resolved_bot_order.pop_front() {
                    self.resolved_bots.remove(&old);
                }
            }
            self.resolved_bot_order.push_back(username.clone());
        }
        self.resolved_bots.insert(username, (user_id, access_hash));
    }
}

fn remove_purchase(rows: &mut Vec<Vec<InlineKeyboardButton>>) {
    for row in rows.iter_mut() {
        row.retain(|b| {
            !matches!(
                b.action,
                InlineButtonAction::Buy | InlineButtonAction::ReviewInvoice(_)
            )
        });
    }
    rows.retain(|row| !row.is_empty());
}

pub(super) fn delivered(c: &mut TelegramClient, chat: ChatId, source: i64) {
    let key = chat.stable_key();
    if let Some(kb) = c.bot_store.inline_keyboards.get_mut(&(key, source)) {
        remove_purchase(&mut kb.rows);
        if kb.rows.is_empty() {
            c.bot_store.remove_inline_keyboard(key, source);
        }
    }
    super::checkout::revealed(c, chat, source);
}

pub(crate) fn ingest_message_markup(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    message: &types::Message,
) {
    let key = chat.stable_key();
    if c.bot_store.giveaway_order.is_none()
        && c.bot_store
            .checkout
            .as_ref()
            .is_some_and(|v| v.chat == chat && v.source == message_id)
        && (message.edit_date.is_some()
            || !matches!(&message.media,Some(enums::MessageMedia::Invoice(i)) if i.receipt_msg_id.is_none()))
    {
        super::checkout::dismiss(c);
    }
    let Some(markup) = message.reply_markup.as_ref() else {
        c.bot_store.remove_inline_keyboard(key, message_id);
        return;
    };
    match markup {
        enums::ReplyMarkup::ReplyInlineMarkup(inline) => {
            let mut rows = decode_inline_rows(&inline.rows);
            if let Some(enums::MessageMedia::Invoice(invoice)) = message.media.as_ref()
                && let Some(button) = rows
                    .iter_mut()
                    .flatten()
                    .find(|button| button.action == InlineButtonAction::Buy)
            {
                if let Some(receipt) = crate::invoice::receipt(invoice) {
                    button.text = "Receipt".into();
                    button.action = InlineButtonAction::Receipt(receipt);
                } else if matches!(
                    invoice.extended_media.as_deref(),
                    Some(enums::MessageExtendedMedia::MessageExtendedMedia(_))
                ) {
                    remove_purchase(&mut rows);
                } else if invoice.receipt_msg_id.is_none() && invoice.total_amount > 0 {
                    button.text = "Review order".into();
                    button.action = InlineButtonAction::ReviewInvoice(crate::InvoiceOffer {
                        currency: invoice.currency.clone(),
                        amount: invoice.total_amount,
                        test: invoice.test,
                        shipping: invoice.shipping_address_requested,
                    });
                }
            }
            if rows.is_empty() {
                c.bot_store.remove_inline_keyboard(key, message_id);
            } else {
                c.bot_store
                    .put_inline_keyboard(key, message_id, MessageInlineKeyboard { rows });
            }
            if inline.force_reply {
                c.bot_store.force_replies.insert(key, (message_id, None));
            }
        }
        enums::ReplyMarkup::ReplyKeyboardMarkup(kb) => {
            let rows = decode_reply_rows(&kb.rows);
            let should_replace = c
                .bot_store
                .reply_keyboards
                .get(&key)
                .is_none_or(|existing| message_id >= existing.message_id);
            if should_replace && !rows.is_empty() {
                c.bot_store.reply_keyboards.insert(
                    key,
                    ReplyKeyboardState {
                        chat,
                        message_id,
                        rows,
                        single_use: kb.single_use,
                        persistent: kb.persistent,
                        placeholder: kb.placeholder.clone(),
                    },
                );
            }
            if kb.force_reply {
                c.bot_store
                    .force_replies
                    .insert(key, (message_id, kb.placeholder.clone()));
            }
        }
        enums::ReplyMarkup::ReplyKeyboardHide(_) => {
            c.bot_store.reply_keyboards.remove(&key);
        }
        enums::ReplyMarkup::ReplyKeyboardForceReply(fr) => {
            c.bot_store
                .force_replies
                .insert(key, (message_id, fr.placeholder.clone()));
        }
    }
    if c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn ingest_user_bot_info(
    c: &mut TelegramClient,
    user_id: i64,
    info: Option<&types::BotInfo>,
) {
    let Some(info) = info else {
        return;
    };
    let chat = ChatId::User(user_id);
    let key = chat.stable_key();
    if let Some(desc) = info.description.as_ref().filter(|d| !d.trim().is_empty()) {
        c.bot_store.descriptions.insert(key, desc.clone());
    }
    let commands: Vec<BotCommandItem> = info
        .commands
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|cmd| BotCommandItem {
            command: cmd.command.clone(),
            description: cmd.description.clone(),
        })
        .collect();
    c.bot_store.commands_by_chat.insert(key, commands);
    let menu = info
        .menu_button
        .as_ref()
        .map_or(BotMenuAction::Default, decode_menu_button);
    c.bot_store.menu_by_chat.insert(key, menu);
    if c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn ingest_group_bot_infos(
    c: &mut TelegramClient,
    chat: ChatId,
    infos: &[types::BotInfo],
) {
    let mut commands = Vec::new();
    let mut seen = HashSet::new();
    for info in infos {
        for cmd in info.commands.as_deref().unwrap_or(&[]) {
            if seen.insert(cmd.command.clone()) {
                commands.push(BotCommandItem {
                    command: cmd.command.clone(),
                    description: cmd.description.clone(),
                });
            }
        }
    }
    if !commands.is_empty() {
        c.bot_store
            .commands_by_chat
            .insert(chat.stable_key(), commands);
        if c.active_chat == Some(chat) {
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }
}

pub(crate) fn on_open_chat(c: &mut TelegramClient, chat: Option<ChatId>) {
    c.bot_store.inline_seq = c.bot_store.inline_seq.wrapping_add(1);
    c.bot_store.inline_query = InlineQueryState::default();
    c.bot_store.pending_inline = None;
    c.bot_store.error = None;
    c.bot_store.status_message = None;
    if let Some(ChatId::User(uid)) = chat
        && c.users.get(&uid).is_some_and(|u| u.is_bot)
        && !c
            .bot_store
            .commands_by_chat
            .contains_key(&ChatId::User(uid).stable_key())
        && c.link.is_ready()
    {
        super::contact_policy::request(c, ChatId::User(uid));
    }
}

pub(crate) fn handle_start_bot(
    c: &mut TelegramClient,
    bot_user_id: i64,
    bot_access_hash: i64,
    chat: ChatId,
    start_param: String,
) {
    if c.bot_store.starting_bot {
        return;
    }
    if chat.is_secret() {
        set_error(c, "Bots cannot be started inside secret chats.".into());
        return;
    }
    let param = match validate_start_param(&start_param) {
        Ok(p) => p,
        Err(msg) => {
            set_error(c, msg.to_owned());
            return;
        }
    };
    let access_hash = if bot_access_hash != 0 {
        bot_access_hash
    } else {
        c.users.get(&bot_user_id).map_or(0, |u| u.access_hash)
    };
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Target chat is unavailable for starting the bot.".into());
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram before starting a bot.".into());
        return;
    }
    c.bot_store.start_seq = c.bot_store.start_seq.wrapping_add(1);
    let seq = c.bot_store.start_seq;
    c.bot_store.starting_bot = true;
    c.bot_store.error = None;
    c.bot_store.status_message = None;
    let req = functions::messages::StartBot {
        bot: enums::InputUser::InputUser(types::InputUser {
            user_id: bot_user_id,
            access_hash,
        }),
        peer,
        random_id: random_i64(),
        start_param: param,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::StartBot { seq },
    ) {
        c.bot_store.starting_bot = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_bot_started(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
    }
    if seq != c.bot_store.start_seq {
        return;
    }
    c.bot_store.starting_bot = false;
    c.bot_store.error = None;
    c.bot_store.status_message = Some("Bot started.".into());
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_invoke_inline_callback(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    data: Vec<u8>,
    kind: CallbackButtonKind,
) {
    if chat.is_secret() {
        return;
    }
    if c.bot_store.callback_in_flight == Some((chat, message_id)) {
        return;
    }
    let Ok(msg_id) = i32::try_from(message_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Connect to Telegram to press bot buttons.".into());
        return;
    }
    c.bot_store.callback_seq = c.bot_store.callback_seq.wrapping_add(1);
    let seq = c.bot_store.callback_seq;
    c.bot_store.callback_in_flight = Some((chat, message_id));
    c.bot_store.error = None;
    let req = functions::messages::GetBotCallbackAnswer {
        game: kind == CallbackButtonKind::Game,
        peer,
        msg_id,
        data: (!data.is_empty()).then_some(data),
        password: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::BotCallbackAnswer {
            seq,
            chat,
            message_id,
        },
    ) {
        c.bot_store.callback_in_flight = None;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_bot_callback_answer(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    message_id: i64,
    body: &[u8],
) {
    if seq != c.bot_store.callback_seq {
        return;
    }
    c.bot_store.callback_in_flight = None;
    let Ok(answer) = types::messages::BotCallbackAnswer::from_bytes(body) else {
        set_error(c, "Unexpected bot callback reply from Telegram.".into());
        return;
    };
    let message = answer.message.filter(|m| !m.trim().is_empty());
    let url = answer.url.filter(|u| !u.trim().is_empty());
    if message.is_some() || url.is_some() {
        c.bot_store.callback_feedback = Some(BotCallbackFeedback {
            chat,
            message_id,
            message,
            alert: answer.alert,
            url,
        });
    }
    c.bot_store.error = None;
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_dismiss_callback_feedback(c: &mut TelegramClient) {
    if c.bot_store.callback_feedback.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn handle_dismiss_reply_keyboard(c: &mut TelegramClient, chat: ChatId) {
    if c.bot_store
        .reply_keyboards
        .remove(&chat.stable_key())
        .is_some()
    {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn handle_query_inline_bot(
    c: &mut TelegramClient,
    chat: ChatId,
    bot_username: String,
    query: String,
    offset: String,
) {
    if chat.is_secret() {
        set_error(c, "Inline bots are not available in secret chats.".into());
        return;
    }
    let clean_bot = bot_username
        .trim()
        .trim_start_matches('@')
        .to_ascii_lowercase();
    if clean_bot.is_empty() {
        handle_clear_inline_query(c);
        return;
    }
    c.bot_store.inline_seq = c.bot_store.inline_seq.wrapping_add(1);
    let seq = c.bot_store.inline_seq;
    let page = if offset.is_empty() {
        InlineBotPage::Replace
    } else {
        InlineBotPage::Append
    };
    c.bot_store.inline_query.bot_username.clone_from(&clean_bot);
    c.bot_store.inline_query.query.clone_from(&query);
    c.bot_store.inline_query.error = None;
    if page == InlineBotPage::Replace {
        c.bot_store.inline_query.next_offset = None;
        c.bot_store.inline_query.query_id = None;
        c.bot_store.inline_query.switch_pm = None;
    }
    if !c.link.is_ready() {
        c.bot_store.inline_query.loading = false;
        c.bot_store.inline_query.error = Some("Connect to Telegram for inline results.".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    c.bot_store.inline_query.loading = true;
    if let Some(&(user_id, access_hash)) = c.bot_store.resolved_bots.get(&clean_bot) {
        c.bot_store.inline_query.bot_user_id = Some(user_id);
        dispatch_inline_bot_query(
            c,
            seq,
            chat,
            types::InputUser {
                user_id,
                access_hash,
            },
            query,
            offset,
            page,
        );
    } else {
        c.bot_store.pending_inline = Some((seq, chat, clean_bot.clone(), query, offset));
        let req = functions::contacts::ResolveUsername {
            username: clean_bot.clone(),
            referer: None,
        };
        if let Err(err) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::ResolveInlineBot {
                seq,
                username: clean_bot,
            },
        ) {
            c.bot_store.inline_query.loading = false;
            c.bot_store.pending_inline = None;
            c.bot_store.inline_query.error = Some(err);
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_inline_bot_resolved(
    c: &mut TelegramClient,
    seq: u64,
    username: &str,
    body: &[u8],
) {
    let Ok(resolved) = types::contacts::ResolvedPeer::from_bytes(body) else {
        if seq == c.bot_store.inline_seq {
            c.bot_store.inline_query.loading = false;
            c.bot_store.inline_query.error = Some(format!("Could not find @{username}."));
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        return;
    };
    sync::ingest_users_chats(c, &resolved.users, &resolved.chats);
    let found_bot = resolved.users.iter().find_map(|u| match u {
        enums::User::User(user) if user.bot => Some((user.id, user.access_hash.unwrap_or(0))),
        _ => None,
    });
    let Some((user_id, access_hash)) = found_bot else {
        if seq == c.bot_store.inline_seq {
            c.bot_store.inline_query.loading = false;
            c.bot_store.inline_query.error = Some(format!("@{username} is not an inline bot."));
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        return;
    };
    c.bot_store
        .put_resolved_bot(username.to_owned(), user_id, access_hash);
    let Some((pending_seq, chat, _, query, offset)) = c.bot_store.pending_inline.take() else {
        return;
    };
    if pending_seq != c.bot_store.inline_seq {
        return;
    }
    c.bot_store.inline_query.bot_user_id = Some(user_id);
    let page = if offset.is_empty() {
        InlineBotPage::Replace
    } else {
        InlineBotPage::Append
    };
    dispatch_inline_bot_query(
        c,
        pending_seq,
        chat,
        types::InputUser {
            user_id,
            access_hash,
        },
        query,
        offset,
        page,
    );
}

fn dispatch_inline_bot_query(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    bot: types::InputUser,
    query: String,
    offset: String,
    page: InlineBotPage,
) {
    let Some(peer) = c.input_peer_for(chat) else {
        c.bot_store.inline_query.loading = false;
        c.bot_store.inline_query.error = Some("Chat is unavailable for inline queries.".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    let req = functions::messages::GetInlineBotResults {
        bot: enums::InputUser::InputUser(bot),
        peer,
        geo_point: None,
        query,
        offset,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::QueryInlineBot { seq, page },
    ) {
        c.bot_store.inline_query.loading = false;
        c.bot_store.inline_query.error = Some(err);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_inline_bot_results(
    c: &mut TelegramClient,
    seq: u64,
    page: InlineBotPage,
    body: &[u8],
) {
    if seq != c.bot_store.inline_seq {
        return;
    }
    c.bot_store.inline_query.loading = false;
    let Ok(resp) = types::messages::BotResults::from_bytes(body) else {
        c.bot_store.inline_query.error = Some("Unexpected inline bot reply from Telegram.".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    c.bot_store.inline_query.query_id = Some(resp.query_id);
    c.bot_store.inline_query.next_offset = resp.next_offset.filter(|o| !o.is_empty());
    c.bot_store.inline_query.switch_pm = resp.switch_pm.map(|pm| InlineSwitchPmPrompt {
        text: pm.text,
        start_param: pm.start_param,
    });
    let items: Vec<InlineBotResultItem> =
        resp.results.into_iter().map(decode_inline_result).collect();
    if page == InlineBotPage::Append {
        let seen: HashSet<String> = c
            .bot_store
            .inline_query
            .results
            .iter()
            .map(|r| r.id.clone())
            .collect();
        for item in items {
            if !seen.contains(&item.id) {
                c.bot_store.inline_query.results.push(item);
            }
        }
    } else {
        c.bot_store.inline_query.results = items;
    }
    c.bot_store.inline_query.error = None;
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_send_inline_result(
    c: &mut TelegramClient,
    chat: ChatId,
    query_id: i64,
    result_id: String,
    reply_to_id: Option<i64>,
) {
    if chat.is_secret() || !c.link.is_ready() || result_id.trim().is_empty() {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let reply_to = super::DraftTarget::active(c, chat).reply_header(reply_to_id);
    let req = functions::messages::SendInlineBotResult {
        silent: false,
        background: false,
        clear_draft: true,
        hide_via: false,
        peer,
        reply_to,
        random_id: random_i64(),
        query_id,
        id: result_id,
        schedule_date: None,
        send_as: None,
        quick_reply_shortcut: None,
        allow_paid_stars: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SendInlineBotResult,
    ) {
        set_error(c, err);
        return;
    }
    c.bot_store.inline_query = InlineQueryState::default();
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_inline_result_sent(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
    }
}

pub(crate) fn handle_clear_inline_query(c: &mut TelegramClient) {
    c.bot_store.inline_seq = c.bot_store.inline_seq.wrapping_add(1);
    c.bot_store.pending_inline = None;
    c.bot_store.inline_query = InlineQueryState::default();
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.bot_store.starting_bot = false;
    c.bot_store.callback_in_flight = None;
    c.bot_store.inline_query.loading = false;
    c.bot_store.pending_inline = None;
    set_error(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    super::giveaway::leave(c);
    super::payment_receipt::failed(c, c.bot_store.receipt_seq);
    super::checkout::provider::disconnected(c);
    super::checkout::stars::disconnected(c);
    super::checkout::failed(c, c.bot_store.checkout_seq, "OFFLINE");
    let had_work = c.bot_store.starting_bot
        || c.bot_store.callback_in_flight.is_some()
        || c.bot_store.inline_query.loading;
    c.bot_store.inline_seq = c.bot_store.inline_seq.wrapping_add(1);
    c.bot_store.start_seq = c.bot_store.start_seq.wrapping_add(1);
    c.bot_store.callback_seq = c.bot_store.callback_seq.wrapping_add(1);
    c.bot_store.starting_bot = false;
    c.bot_store.callback_in_flight = None;
    c.bot_store.inline_query.loading = false;
    c.bot_store.pending_inline = None;
    if had_work {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.bot_store = BotRuntimeStore::default();
}

pub(crate) fn snapshot_for_active(
    c: &TelegramClient,
) -> (BotChatState, Vec<(i64, MessageInlineKeyboard)>) {
    let Some(chat) = c.active_chat else {
        return (BotChatState::default(), Vec::new());
    };
    let key = chat.stable_key();
    let is_bot_chat = match chat {
        ChatId::User(uid) => c.users.get(&uid).is_some_and(|u| u.is_bot),
        _ => false,
    };
    let state = BotChatState {
        is_bot_chat,
        description: c.bot_store.descriptions.get(&key).cloned(),
        commands: c
            .bot_store
            .commands_by_chat
            .get(&key)
            .cloned()
            .unwrap_or_default(),
        menu_button: c
            .bot_store
            .menu_by_chat
            .get(&key)
            .cloned()
            .unwrap_or_default(),
        reply_keyboard: c.bot_store.reply_keyboards.get(&key).cloned(),
        force_reply: c.bot_store.force_replies.get(&key).cloned(),
        callback_in_flight: c.bot_store.callback_in_flight,
        callback_feedback: c.bot_store.callback_feedback.clone(),
        checkout: c
            .bot_store
            .checkout
            .as_ref()
            .filter(|view| view.chat == chat)
            .cloned(),
        receipt: c
            .bot_store
            .receipt
            .as_ref()
            .filter(|receipt| receipt.chat == chat)
            .cloned(),
        inline_query: c.bot_store.inline_query.clone(),
        starting_bot: c.bot_store.starting_bot,
        status_message: c.bot_store.status_message.clone(),
        error: c.bot_store.error.clone(),
    };
    let keyboards: Vec<(i64, MessageInlineKeyboard)> = c
        .bot_store
        .inline_keyboards
        .iter()
        .filter(|((chat_k, _), _)| *chat_k == key)
        .map(|((_, msg_id), kb)| (*msg_id, kb.clone()))
        .collect();
    (state, keyboards)
}

fn decode_menu_button(btn: &enums::BotMenuButton) -> BotMenuAction {
    match btn {
        enums::BotMenuButton::Default(_) => BotMenuAction::Default,
        enums::BotMenuButton::Commands(_) => BotMenuAction::Commands,
        enums::BotMenuButton::BotMenuButton(web) => BotMenuAction::WebApp {
            text: web.text.clone(),
            url: web.url.clone(),
        },
    }
}

fn decode_reply_rows(rows: &[types::KeyboardButtonRow]) -> Vec<Vec<ReplyKeyboardButton>> {
    rows.iter()
        .map(|row| {
            row.buttons
                .iter()
                .map(|btn| ReplyKeyboardButton {
                    text: btn.text.clone(),
                    kind: match &btn.r#type {
                        enums::ButtonType::Default(_) => ReplyKeyboardButtonKind::Text,
                        enums::ButtonType::RequestPhone(_) => ReplyKeyboardButtonKind::RequestPhone,
                        enums::ButtonType::RequestGeoLocation(_) => {
                            ReplyKeyboardButtonKind::RequestLocation
                        }
                        enums::ButtonType::RequestPoll(p) => {
                            ReplyKeyboardButtonKind::RequestPoll { quiz: p.quiz }
                        }
                        enums::ButtonType::RequestPeer(p) => ReplyKeyboardButtonKind::RequestPeer {
                            button_id: p.button_id,
                            filter: decode_requested_peer_filter(&p.peer_type),
                            max_quantity: usize::try_from(p.max_quantity)
                                .unwrap_or(1)
                                .clamp(1, crate::MAX_REQUESTED_PEERS_LIMIT),
                        },
                        enums::ButtonType::InputButtonTypeRequestPeer(p) => {
                            ReplyKeyboardButtonKind::RequestPeer {
                                button_id: p.button_id,
                                filter: decode_requested_peer_filter(&p.peer_type),
                                max_quantity: usize::try_from(p.max_quantity)
                                    .unwrap_or(1)
                                    .clamp(1, crate::MAX_REQUESTED_PEERS_LIMIT),
                            }
                        }
                        enums::ButtonType::SimpleWebView(w) => {
                            ReplyKeyboardButtonKind::WebView { url: w.url.clone() }
                        }
                    },
                })
                .collect()
        })
        .filter(|r: &Vec<ReplyKeyboardButton>| !r.is_empty())
        .collect()
}

fn decode_inline_rows(rows: &[types::KeyboardInlineButtonRow]) -> Vec<Vec<InlineKeyboardButton>> {
    rows.iter()
        .map(|row| {
            row.buttons
                .iter()
                .map(|btn| InlineKeyboardButton {
                    text: btn.text.clone(),
                    action: match &btn.r#type {
                        enums::InlineButtonType::Callback(cb) => InlineButtonAction::Callback {
                            data: cb.data.clone(),
                            requires_password: cb.requires_password,
                        },
                        enums::InlineButtonType::Url(u) => InlineButtonAction::Url(u.url.clone()),
                        enums::InlineButtonType::UrlAuth(u) => InlineButtonAction::UrlAuth {
                            url: u.url.clone(),
                            button_id: Some(u.button_id),
                            fwd_text: u.fwd_text.clone(),
                        },
                        enums::InlineButtonType::InputInlineButtonTypeUrlAuth(u) => {
                            InlineButtonAction::UrlAuth {
                                url: u.url.clone(),
                                button_id: None,
                                fwd_text: u.fwd_text.clone(),
                            }
                        }
                        enums::InlineButtonType::WebView(w) => {
                            InlineButtonAction::WebView(w.url.clone())
                        }
                        enums::InlineButtonType::SwitchInline(s) => {
                            InlineButtonAction::SwitchInline {
                                query: s.query.clone(),
                                same_peer: s.same_peer,
                            }
                        }
                        enums::InlineButtonType::Copy(c) => {
                            InlineButtonAction::CopyText(c.copy_text.clone())
                        }
                        enums::InlineButtonType::UserProfile(u) => {
                            InlineButtonAction::UserProfile(u.user_id)
                        }
                        enums::InlineButtonType::InputInlineButtonTypeUserProfile(_) => {
                            InlineButtonAction::Disabled
                        }
                        enums::InlineButtonType::Game(_) => InlineButtonAction::Game,
                        enums::InlineButtonType::Buy(_) => InlineButtonAction::Buy,
                        enums::InlineButtonType::Disabled(_) => InlineButtonAction::Disabled,
                    },
                })
                .collect()
        })
        .filter(|r: &Vec<InlineKeyboardButton>| !r.is_empty())
        .collect()
}

fn decode_inline_result(res: enums::BotInlineResult) -> InlineBotResultItem {
    match res {
        enums::BotInlineResult::BotInlineResult(r) => {
            let rich_fallback = inline_message_rich_preview(&r.send_message);
            InlineBotResultItem {
                id: r.id,
                result_type: r.r#type,
                title: r
                    .title
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| "Result".into()),
                description: r
                    .description
                    .filter(|d| !d.trim().is_empty())
                    .or(rich_fallback),
            }
        }
        enums::BotInlineResult::BotInlineMediaResult(m) => {
            let rich_fallback = inline_message_rich_preview(&m.send_message);
            InlineBotResultItem {
                id: m.id,
                result_type: m.r#type,
                title: m
                    .title
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| "Media result".into()),
                description: m
                    .description
                    .filter(|d| !d.trim().is_empty())
                    .or(rich_fallback),
            }
        }
    }
}

fn inline_message_rich_preview(msg: &enums::BotInlineMessage) -> Option<String> {
    let enums::BotInlineMessage::RichMessage(rm) = msg else {
        return None;
    };
    let (text, _) = crate::rich_message::extract_rich_message_text(&rm.rich_message);
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.chars().take(160).collect())
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.bot_store.error = Some(message);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn decode_requested_peer_filter(peer_type: &enums::RequestPeerType) -> crate::RequestedPeerFilter {
    match peer_type {
        enums::RequestPeerType::User(u) => crate::RequestedPeerFilter::User {
            bot: u.bot,
            premium: u.premium,
        },
        enums::RequestPeerType::Chat(ch) => crate::RequestedPeerFilter::Group {
            creator: ch.creator,
            bot_participant: ch.bot_participant,
            has_username: ch.has_username,
            forum: ch.forum,
        },
        enums::RequestPeerType::Broadcast(b) => crate::RequestedPeerFilter::Broadcast {
            creator: b.creator,
            has_username: b.has_username,
        },
        enums::RequestPeerType::CreateBot(cb) => crate::RequestedPeerFilter::CreateBot {
            suggested_name: cb.suggested_name.clone(),
            suggested_username: cb.suggested_username.clone(),
        },
    }
}
