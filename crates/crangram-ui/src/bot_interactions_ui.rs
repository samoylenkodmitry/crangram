// Liquid Glass bot interactions UI: message inline keyboards, callback toast/alert feedback,
// Start Bot bar, `/` command drawer, WebApp menu button, custom reply keyboards, and inline
// `@bot query` results panel (`B01`).

use std::sync::Arc;

use crangram_client::{
    BotCallbackFeedback, BotChatState, BotMenuAction, ChatId, InlineButtonAction,
    MessageInlineKeyboard, ReplyKeyboardButtonKind, ReplyKeyboardState, RequestedPeerRequest,
    UrlAuthTarget, parse_inline_bot_trigger,
};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, local_uri_handler, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::Handle;

use crate::{
    inline_button_confirm::{InlineButtonConfirmDialog, PendingButtonConfirmation},
    list_actions::ActionDialog,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, GlassHairline, PillButton, PillButtonEnabled, glass_modal_modifier,
        single_line_options,
    },
};

#[derive(Clone, PartialEq, Eq)]
struct PendingInlineAction {
    confirmation: PendingButtonConfirmation,
    action: InlineButtonAction,
}

#[composable]
pub(crate) fn MessageInlineKeyboardView(
    chat: ChatId,
    message_id: i64,
    keyboard: MessageInlineKeyboard,
    in_flight: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let local_notice = rememberMutableStateOf(|| None::<String>);
    let pending_confirm = rememberMutableStateOf(|| None::<PendingInlineAction>);

    if let Some(pending) = pending_confirm.get() {
        let confirmed_action = pending.action.clone();
        let uri_handler = local_uri_handler().current();
        InlineButtonConfirmDialog(
            pending.confirmation,
            palette,
            Callback::new(move || {
                match &confirmed_action {
                    InlineButtonAction::Url(url) => {
                        local_notice.set(None);
                        if crangram_client::parse_telegram_link(url).is_some() {
                            vm.get().on_open_telegram_link(url.clone());
                        } else {
                            let _ = uri_handler.open_uri(url);
                        }
                    }
                    InlineButtonAction::CopyText(text) => {
                        clipboard_write_text(text);
                        local_notice.set(Some("Copied to clipboard.".into()));
                    }
                    InlineButtonAction::Callback { data, .. } => {
                        local_notice.set(None);
                        vm.get()
                            .on_invoke_inline_callback(chat, message_id, data.clone());
                    }
                    _ => {}
                }
                pending_confirm.set(None);
            }),
            Callback::new(move || pending_confirm.set(None)),
        );
    }

    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_each(0.0, 4.0, 0.0, 0.0)
            .test_tag(format!("inline-kb-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            for (r_idx, row) in keyboard.rows.iter().enumerate() {
                let row_btns = row.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        for (c_idx, btn) in row_btns.iter().enumerate() {
                            let label = btn.text.clone();
                            let title_for_app = btn.text.clone();
                            let action = btn.action.clone();
                            let disabled = matches!(action, InlineButtonAction::Disabled);
                            let tag = format!("inline-btn-{message_id}-{r_idx}-{c_idx}");
                            PillButtonEnabled(
                                label,
                                palette.surface_elevated,
                                if disabled {
                                    palette.text_muted
                                } else {
                                    palette.accent_text
                                },
                                !disabled && !in_flight,
                                Modifier::empty().weight(1.0).test_tag(tag),
                                move || match &action {
                                    InlineButtonAction::Callback {
                                        data,
                                        requires_password,
                                    } => {
                                        if *requires_password {
                                            let preview = String::from_utf8_lossy(data);
                                            pending_confirm.set(Some(PendingInlineAction {
                                                confirmation:
                                                    PendingButtonConfirmation::BotCallback {
                                                        label: title_for_app.clone(),
                                                        summary: format!(
                                                            "Callback payload: {preview}"
                                                        ),
                                                        requires_password: true,
                                                    },
                                                action: action.clone(),
                                            }));
                                        } else {
                                            local_notice.set(None);
                                            vm.get().on_invoke_inline_callback(
                                                chat,
                                                message_id,
                                                data.clone(),
                                            );
                                        }
                                    }
                                    InlineButtonAction::Url(url) => {
                                        local_notice.set(None);
                                        pending_confirm.set(Some(PendingInlineAction {
                                            confirmation: PendingButtonConfirmation::ExternalUrl {
                                                label: title_for_app.clone(),
                                                url: url.clone(),
                                            },
                                            action: action.clone(),
                                        }));
                                    }
                                    InlineButtonAction::UrlAuth { url, button_id, .. } => {
                                        local_notice.set(None);
                                        vm.get().on_request_bot_url_auth(UrlAuthTarget {
                                            chat: Some(chat),
                                            message_id: Some(message_id),
                                            button_id: *button_id,
                                            url: url.clone(),
                                        });
                                    }
                                    InlineButtonAction::WebView(url) => {
                                        local_notice.set(None);
                                        vm.get().on_prompt_mini_app(
                                            crangram_client::MiniAppLaunchRequest {
                                                chat,
                                                bot_id: 0,
                                                bot_name: String::new(),
                                                title: title_for_app.clone(),
                                                url: Some(url.clone()),
                                                start_param: None,
                                                source: crangram_client::MiniAppLaunchSource::InlineButton,
                                            },
                                        );
                                    }
                                    InlineButtonAction::CopyText(text) => {
                                        local_notice.set(None);
                                        pending_confirm.set(Some(PendingInlineAction {
                                            confirmation: PendingButtonConfirmation::CopyText {
                                                label: title_for_app.clone(),
                                                text: text.clone(),
                                            },
                                            action: action.clone(),
                                        }));
                                    }
                                    InlineButtonAction::UserProfile(uid) => {
                                        local_notice.set(None);
                                        vm.get().on_open_chat_info(ChatId::User(*uid));
                                    }
                                    InlineButtonAction::Game => {
                                        local_notice.set(None);
                                        vm.get().on_invoke_inline_game(chat, message_id);
                                    }
                                    InlineButtonAction::SwitchInline { query, .. } => {
                                        local_notice.set(Some(format!(
                                            "Type @bot {query} in the composer to query inline."
                                        )));
                                    }
                                    InlineButtonAction::Receipt(_) => {
                                        local_notice.set(None);
                                        vm.get().on_open_receipt(chat, message_id);
                                    }
                                    InlineButtonAction::ReviewInvoice(_) => {
                                        local_notice.set(None);
                                        vm.get().on_review_invoice(message_id);
                                    }
                                    InlineButtonAction::Buy => {
                                        local_notice.set(Some(
                                            "This button has no reviewable invoice.".into(),
                                        ));
                                    }
                                    InlineButtonAction::Disabled => {}
                                },
                            );
                        }
                    },
                );
            }
            if let Some(notice) = local_notice.get() {
                Text(
                    notice,
                    Modifier::empty().test_tag(format!("inline-kb-notice-{message_id}")),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
        },
    );
}

#[composable]
pub(crate) fn BotComposerPanel(
    chat: ChatId,
    composer_state: TextFieldState,
    bot_chat: Arc<BotChatState>,
    has_messages: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let show_commands = rememberMutableStateOf(|| false);
    let reply_notice = rememberMutableStateOf(|| None::<String>);

    if let Some(fb) = bot_chat.callback_feedback.clone() {
        BotCallbackFeedbackView(fb, palette, vm);
    }

    if let Some(err) = bot_chat.error.clone() {
        Text(
            err,
            Modifier::empty()
                .padding_symmetric(10.0, 3.0)
                .test_tag("bot-action-error"),
            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
        );
    } else if let Some(msg) = bot_chat.status_message.clone() {
        Text(
            msg,
            Modifier::empty()
                .padding_symmetric(10.0, 3.0)
                .test_tag("bot-action-status"),
            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
        );
    }

    if bot_chat.is_bot_chat
        && !has_messages
        && let ChatId::User(bot_uid) = chat
    {
        let desc = bot_chat.description.clone();
        let busy = bot_chat.starting_bot;
        Column(
            crate::glass::panel(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(8.0, 4.0)
                    .test_tag("bot-start-bar"),
                14.0,
                palette.surface,
            )
            .padding_symmetric(12.0, 8.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                if let Some(text) = desc.clone() {
                    Text(
                        text,
                        Modifier::empty(),
                        text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                }
                PillButtonEnabled(
                    if busy { "Starting…" } else { "Start Bot" }.into(),
                    palette.accent,
                    palette.text_on_accent,
                    !busy,
                    Modifier::empty().fill_max_width().test_tag("bot-start-btn"),
                    move || {
                        vm.get().on_start_bot(bot_uid, 0, chat, String::new());
                    },
                );
            },
        );
    }

    let has_commands = !bot_chat.commands.is_empty();
    let webapp_menu = match &bot_chat.menu_button {
        BotMenuAction::WebApp { text, url } => Some((text.clone(), url.clone())),
        BotMenuAction::Default | BotMenuAction::Commands => None,
    };
    let inline_trigger = parse_inline_bot_trigger(&composer_state.text());

    if has_commands || webapp_menu.is_some() || inline_trigger.is_some() {
        let open_cmds = show_commands.get();
        Row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(8.0, 3.0),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                if has_commands {
                    PillButton(
                        if open_cmds { "Hide /" } else { "Commands /" }.into(),
                        if open_cmds {
                            palette.accent
                        } else {
                            palette.surface
                        },
                        if open_cmds {
                            palette.text_on_accent
                        } else {
                            palette.accent_text
                        },
                        Modifier::empty().test_tag("bot-commands-toggle"),
                        move || show_commands.set(!open_cmds),
                    );
                }
                if let Some((text, url)) = webapp_menu.clone() {
                    let app_title = text.clone();
                    PillButton(
                        text,
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag("bot-menu-webapp"),
                        move || {
                            vm.get()
                                .on_prompt_mini_app(crangram_client::MiniAppLaunchRequest {
                                    chat,
                                    bot_id: 0,
                                    bot_name: String::new(),
                                    title: app_title.clone(),
                                    url: Some(url.clone()),
                                    start_param: None,
                                    source: crangram_client::MiniAppLaunchSource::BotMenuButton,
                                });
                        },
                    );
                }
                if let Some((bot, query)) = inline_trigger.clone() {
                    let label = format!("Search @{bot}");
                    PillButton(
                        label,
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag("inline-bot-search-btn"),
                        move || {
                            vm.get().on_query_inline_bot(
                                chat,
                                bot.clone(),
                                query.clone(),
                                String::new(),
                            );
                        },
                    );
                }
            },
        );
    }

    if show_commands.get() && has_commands {
        let commands = bot_chat.commands.clone();
        Column(
            crate::glass::panel(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(8.0, 4.0)
                    .test_tag("bot-commands-drawer"),
                14.0,
                palette.surface,
            )
            .padding_symmetric(10.0, 6.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
            move || {
                for item in commands.iter().take(12).cloned() {
                    let cmd_token = format!("/{}", item.command);
                    let cmd_desc = item.description.clone();
                    let tag = format!("bot-cmd-{}", item.command);
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let send_cmd = cmd_token.clone();
                            PillButton(
                                cmd_token.clone(),
                                palette.surface_elevated,
                                palette.accent_text,
                                Modifier::empty().test_tag(tag.clone()),
                                move || {
                                    let _ = vm.get().on_submit_composer(chat, &send_cmd, None);
                                    show_commands.set(false);
                                },
                            );
                            TextWithOptions(
                                cmd_desc.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                single_line_options(),
                            );
                        },
                    );
                }
            },
        );
    }

    let iq = &bot_chat.inline_query;
    if iq.loading || iq.error.is_some() || iq.switch_pm.is_some() || !iq.results.is_empty() {
        InlineBotResultsPanel(chat, composer_state, Arc::clone(&bot_chat), palette, vm);
    }

    if let Some(kb) = bot_chat.reply_keyboard.clone() {
        BotReplyKeyboardPanel(chat, kb, reply_notice, palette, vm);
    }
}

#[composable]
fn BotCallbackFeedbackView(
    feedback: BotCallbackFeedback,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let text = feedback
        .message
        .clone()
        .unwrap_or_else(|| "Bot responded.".into());
    let url = feedback.url.clone();

    if feedback.alert {
        ActionDialog(
            Callback::new(move || vm.get().on_dismiss_bot_callback_feedback()),
            move |place| {
                let alert_text = text.clone();
                let alert_url = url.clone();
                Column(
                    glass_modal_modifier(
                        place
                            .padding(16.0)
                            .width_in(0.0, 340.0)
                            .test_tag("bot-callback-alert"),
                        20.0,
                        palette,
                    )
                    .padding(16.0),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                    move || {
                        Text(
                            "Bot Alert",
                            Modifier::empty(),
                            text_style(15.5, FontWeight::BOLD, palette.text_primary),
                        );
                        Text(
                            alert_text.clone(),
                            Modifier::empty(),
                            text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                        );
                        let row_url = alert_url.clone();
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                            move || {
                                if let Some(u) = row_url.clone() {
                                    PillButton(
                                        "Open Link".into(),
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("bot-callback-open-url"),
                                        move || {
                                            vm.get().on_open_telegram_link(u.clone());
                                            vm.get().on_dismiss_bot_callback_feedback();
                                        },
                                    );
                                }
                                PillButton(
                                    "OK".into(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    Modifier::empty().test_tag("bot-callback-dismiss"),
                                    move || vm.get().on_dismiss_bot_callback_feedback(),
                                );
                            },
                        );
                    },
                );
            },
        );
    } else {
        Row(
            crate::glass::panel(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(8.0, 3.0)
                    .test_tag("bot-callback-toast"),
                14.0,
                palette.accent_soft,
            )
            .padding_symmetric(10.0, 6.0),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                TextWithOptions(
                    text.clone(),
                    Modifier::empty().weight(1.0),
                    text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                    single_line_options(),
                );
                PillButton(
                    "Dismiss".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().test_tag("bot-callback-dismiss"),
                    move || vm.get().on_dismiss_bot_callback_feedback(),
                );
            },
        );
    }
}

#[composable]
fn InlineBotResultsPanel(
    chat: ChatId,
    composer_state: TextFieldState,
    bot_chat: Arc<BotChatState>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let iq = bot_chat.inline_query.clone();
    let header = format!("@{} results", iq.bot_username);
    Column(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(8.0, 4.0)
                .test_tag("inline-bot-results"),
            14.0,
            palette.surface,
        )
        .padding_symmetric(10.0, 8.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let hdr = header.clone();
            let loading = iq.loading;
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        hdr.clone(),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                    if loading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(12.0, 12.0),
                            palette.accent,
                            1.8,
                        );
                    }
                    PillButton(
                        "Close".into(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty().test_tag("inline-bot-close"),
                        move || vm.get().on_clear_inline_bot_query(),
                    );
                },
            );

            if let Some(err) = iq.error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("inline-bot-error"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            if let Some(pm) = iq.switch_pm.clone()
                && let Some(bot_uid) = iq.bot_user_id
            {
                let start_param = pm.start_param.clone();
                PillButton(
                    pm.text,
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("inline-bot-switch-pm"),
                    move || {
                        vm.get().on_start_bot(
                            bot_uid,
                            0,
                            ChatId::User(bot_uid),
                            start_param.clone(),
                        );
                    },
                );
            }

            let query_id = iq.query_id;
            for item in iq.results.iter().take(8).cloned() {
                let res_id = item.id.clone();
                let title = item.title.clone();
                let desc = item.description.clone();
                let tag = format!("inline-result-{}", item.id);
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let t = title.clone();
                        let d = desc.clone();
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new(),
                            move || {
                                TextWithOptions(
                                    t.clone(),
                                    Modifier::empty(),
                                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                                    single_line_options(),
                                );
                                if let Some(sub) = d.clone() {
                                    TextWithOptions(
                                        sub,
                                        Modifier::empty(),
                                        text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                                        single_line_options(),
                                    );
                                }
                            },
                        );
                        let send_id = res_id.clone();
                        PillButtonEnabled(
                            "Send".into(),
                            palette.accent,
                            palette.text_on_accent,
                            query_id.is_some(),
                            Modifier::empty().test_tag(tag.clone()),
                            move || {
                                if let Some(qid) = query_id {
                                    vm.get()
                                        .on_send_inline_bot_result(chat, qid, send_id.clone());
                                    composer_state.edit(|buf| buf.clear());
                                }
                            },
                        );
                    },
                );
                GlassHairline(palette, 2.0, 2.0);
            }

            if let Some(next) = iq.next_offset.clone() {
                let bot_name = iq.bot_username.clone();
                let query_str = iq.query.clone();
                let is_loading = iq.loading;
                PillButtonEnabled(
                    "Load More".into(),
                    palette.surface_elevated,
                    palette.accent_text,
                    !is_loading,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("inline-bot-load-more"),
                    move || {
                        vm.get().on_query_inline_bot(
                            chat,
                            bot_name.clone(),
                            query_str.clone(),
                            next.clone(),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn BotReplyKeyboardPanel(
    chat: ChatId,
    kb: ReplyKeyboardState,
    notice: cranpose::prelude::MutableState<Option<String>>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let single_use = kb.single_use;
    let kb_message_id = kb.message_id;
    let placeholder = kb.placeholder.clone();
    Column(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(8.0, 4.0)
                .test_tag("bot-reply-keyboard"),
            14.0,
            palette.surface,
        )
        .padding_symmetric(10.0, 8.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(5.0)),
        move || {
            let hdr = placeholder
                .clone()
                .unwrap_or_else(|| "Bot Keyboard".to_owned());
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        hdr.clone(),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_muted),
                    );
                    PillButton(
                        "Hide".into(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty().test_tag("bot-reply-kb-dismiss"),
                        move || vm.get().on_dismiss_reply_keyboard(chat),
                    );
                },
            );

            for (r_idx, row) in kb.rows.iter().enumerate() {
                let buttons = row.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(5.0)),
                    move || {
                        for (c_idx, btn) in buttons.iter().enumerate() {
                            let label = btn.text.clone();
                            let kind = btn.kind.clone();
                            let tag = format!("bot-reply-btn-{r_idx}-{c_idx}");
                            PillButton(
                                label.clone(),
                                palette.surface_elevated,
                                palette.text_primary,
                                Modifier::empty().weight(1.0).test_tag(tag),
                                move || match &kind {
                                    ReplyKeyboardButtonKind::Text => {
                                        notice.set(None);
                                        let _ = vm.get().on_submit_composer(chat, &label, None);
                                        if single_use {
                                            vm.get().on_dismiss_reply_keyboard(chat);
                                        }
                                    }
                                    ReplyKeyboardButtonKind::RequestPhone => {
                                        notice.set(Some(
                                            "Explicit contact sharing confirmation is required before sharing your phone number."
                                                .into(),
                                        ));
                                    }
                                    ReplyKeyboardButtonKind::RequestLocation => {
                                        notice.set(Some(
                                            "Explicit location permission is required before sharing your location."
                                                .into(),
                                        ));
                                    }
                                    ReplyKeyboardButtonKind::WebView { url } => {
                                        notice.set(None);
                                        vm.get().on_open_telegram_link(url.clone());
                                    }
                                    ReplyKeyboardButtonKind::RequestPoll { .. } => {
                                        notice.set(Some(
                                            "Use the attachment menu to create and send a poll."
                                                .into(),
                                        ));
                                    }
                                    ReplyKeyboardButtonKind::RequestPeer {
                                        button_id,
                                        filter,
                                        max_quantity,
                                    } => {
                                        notice.set(None);
                                        vm.get().on_open_bot_requested_peer_picker(
                                            RequestedPeerRequest {
                                                chat,
                                                message_id: kb_message_id,
                                                button_id: *button_id,
                                                button_text: label.clone(),
                                                filter: filter.clone(),
                                                max_quantity: *max_quantity,
                                            },
                                        );
                                    }
                                },
                            );
                        }
                    },
                );
            }

            if let Some(msg) = notice.get() {
                Text(
                    msg,
                    Modifier::empty().test_tag("bot-reply-kb-notice"),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
        },
    );
}
