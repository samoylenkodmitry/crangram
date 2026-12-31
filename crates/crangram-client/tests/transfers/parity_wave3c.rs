//! End-to-end client integration tests for Wave 3C Telegram free parity (final 10 rows):
//! L912 (Mini App file/location/motion permissions & revocation),
//! L989 & L990 (browser chooser, tab history, downloads, Mini App tabs),
//! L1128-L1131 (guest bots, bot-to-bot permissions, delegated bots, automated group guard bot),
//! L1132-L1133 (AI text editing with style/translation/cancellation & post/article summarization).

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use crangram_client::{
    AiComposeMode, AiComposeTone, AiEditRequest, AiFeatureAvailability, AssignGuardBotRequest,
    BotSettingToggle, BotTokenAction, BrowserDownloadStatus, BrowserTabSource,
    CreateDelegatedBotRequest, GuardJoinPolicy, InAppBrowserState, MASKED_BOT_TOKEN,
    MiniAppDeviceFeature, MiniAppPermissionDecision, SummaryTarget, SummaryViewMode,
    UpdateBotPermissionsRequest, UpdateBotProfileRequest,
    model::{ChatId, ClientCommand},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn, blobs::lock};

fn empty_updates(now: i32) -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: Vec::new(),
        users: Vec::new(),
        chats: Vec::new(),
        date: now,
        seq: 0,
    }))
    .to_bytes()
}

fn bool_true_bytes() -> Vec<u8> {
    0x9972_75b5_u32.to_le_bytes().to_vec()
}

fn minimal_user(
    id: i64,
    first_name: &str,
    username: &str,
    bot_guestchat: bool,
    bot_guard: bool,
    bot_can_manage_bots: bool,
) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: false,
        mutual_contact: false,
        deleted: false,
        bot: true,
        bot_chat_history: false,
        bot_nochats: false,
        verified: false,
        restricted: false,
        min: false,
        bot_inline_geo: false,
        support: false,
        scam: false,
        apply_min_photo: false,
        fake: false,
        bot_attach_menu: false,
        premium: false,
        attach_menu_enabled: false,
        bot_can_edit: true,
        close_friend: false,
        stories_hidden: false,
        stories_unavailable: false,
        contact_require_premium: false,
        bot_business: false,
        bot_has_main_app: false,
        bot_forum_view: false,
        bot_forum_can_manage_topics: false,
        bot_can_manage_bots,
        bot_guestchat,
        bot_guard,
        bot_forum_sidebar: false,
        id,
        access_hash: Some(id * 10),
        first_name: Some(first_name.to_owned()),
        last_name: None,
        username: Some(username.to_owned()),
        phone: None,
        photo: None,
        status: None,
        bot_info_version: Some(1),
        restriction_reason: None,
        bot_inline_placeholder: None,
        lang_code: None,
        emoji_status: None,
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

#[test]
fn mini_app_file_location_and_motion_permissions_toggle_and_revoke_independently() {
    let mut s = SignedIn::new(|_| Reply::Silence);
    let bot_id = 9001;

    // Grant Location only; File and Motion must stay NotRequested.
    s.client
        .dispatch(ClientCommand::SetMiniAppDevicePermission {
            bot_id,
            feature: MiniAppDeviceFeature::Location,
            decision: MiniAppPermissionDecision::Granted,
        });
    s.client.tick();
    let perms = s
        .client
        .snapshot_ref()
        .mini_apps
        .device_permissions_for(bot_id);
    assert_eq!(perms.location, MiniAppPermissionDecision::Granted);
    assert_eq!(
        perms.file_attachment,
        MiniAppPermissionDecision::NotRequested
    );
    assert_eq!(perms.device_motion, MiniAppPermissionDecision::NotRequested);

    // Grant File and Motion, then revoke Location independently.
    s.client
        .dispatch(ClientCommand::SetMiniAppDevicePermission {
            bot_id,
            feature: MiniAppDeviceFeature::FileAttachment,
            decision: MiniAppPermissionDecision::Granted,
        });
    s.client
        .dispatch(ClientCommand::SetMiniAppDevicePermission {
            bot_id,
            feature: MiniAppDeviceFeature::DeviceMotion,
            decision: MiniAppPermissionDecision::Granted,
        });
    s.client
        .dispatch(ClientCommand::SetMiniAppDevicePermission {
            bot_id,
            feature: MiniAppDeviceFeature::Location,
            decision: MiniAppPermissionDecision::Revoked,
        });
    s.client.tick();

    let perms = s
        .client
        .snapshot_ref()
        .mini_apps
        .device_permissions_for(bot_id);
    assert_eq!(perms.file_attachment, MiniAppPermissionDecision::Granted);
    assert_eq!(perms.device_motion, MiniAppPermissionDecision::Granted);
    assert_eq!(perms.location, MiniAppPermissionDecision::Revoked);

    // Revoking Motion leaves FileAttachment intact.
    s.client
        .dispatch(ClientCommand::SetMiniAppDevicePermission {
            bot_id,
            feature: MiniAppDeviceFeature::DeviceMotion,
            decision: MiniAppPermissionDecision::Revoked,
        });
    s.client.tick();
    let perms = s
        .client
        .snapshot_ref()
        .mini_apps
        .device_permissions_for(bot_id);
    assert_eq!(perms.file_attachment, MiniAppPermissionDecision::Granted);
    assert_eq!(perms.device_motion, MiniAppPermissionDecision::Revoked);
}

#[test]
fn in_app_browser_tracks_chooser_history_downloads_and_mini_app_tabs() {
    let mut state = InAppBrowserState::default();

    // Reject non-HTTP(S) schemes.
    state.open_chooser("javascript:alert(1)", None, BrowserTabSource::ChatLink);
    assert!(state.chooser.is_none());
    assert!(state.error.is_some());

    // Open chooser for a chat link and dismiss to return to chat.
    state.open_chooser(
        "https://docs.cranpose.dev/start",
        Some("Cranpose Docs".into()),
        BrowserTabSource::Chat {
            chat: CHAT,
            chat_title: "Alice".into(),
        },
    );
    assert_eq!(
        state.chooser.as_ref().map(|p| p.url.as_str()),
        Some("https://docs.cranpose.dev/start")
    );
    state.dismiss_chooser();
    assert!(state.chooser.is_none());

    // Open an in-app tab from a Mini App, build history, record download, minimize, and reopen.
    let tab_id = state
        .open_tab(
            "https://mini.example.org/home",
            Some("Mini Shop".into()),
            BrowserTabSource::MiniApp {
                bot_id: 55,
                bot_name: "ShopBot".into(),
            },
        )
        .expect("valid https url");
    state.navigate_active("https://mini.example.org/item/42".into(), None);
    state.navigate_active("https://mini.example.org/specs.pdf".into(), None);
    assert_eq!(
        state.go_back_active().as_deref(),
        Some("https://mini.example.org/item/42")
    );
    assert_eq!(
        state.go_forward_active().as_deref(),
        Some("https://mini.example.org/specs.pdf")
    );
    state.record_download(
        tab_id,
        "specs.pdf".into(),
        "https://mini.example.org/specs.pdf".into(),
        12_345,
        BrowserDownloadStatus::Completed,
    );

    // Minimize and reopen: history, Mini App source, and downloads must all remain intact.
    state.minimize_active();
    assert!(state.active_tab().is_none());
    assert_eq!(state.tabs.len(), 1);
    state.reopen_tab(tab_id);
    let reopened = state.active_tab().expect("reopened tab");
    assert_eq!(reopened.history.len(), 3);
    assert_eq!(reopened.downloads.len(), 1);
    assert_eq!(reopened.downloads[0].file_name, "specs.pdf");
    assert!(matches!(
        reopened.source,
        BrowserTabSource::MiniApp { bot_id: 55, .. }
    ));
}

#[test]
fn guest_bot_mentions_and_bot_to_bot_and_delegated_bot_lifecycle() {
    let created_name = Arc::new(Mutex::new(None::<String>));
    let created_c = Arc::clone(&created_name);
    let b2b_sent = Arc::new(AtomicBool::new(false));
    let b2b_c = Arc::clone(&b2b_sent);
    let guest_sent = Arc::new(AtomicBool::new(false));
    let guest_c = Arc::clone(&guest_sent);
    let revoke_calls = Arc::new(AtomicUsize::new(0));
    let revoke_c = Arc::clone(&revoke_calls);
    let info_saved = Arc::new(AtomicBool::new(false));
    let info_c = Arc::clone(&info_saved);

    let mut s = SignedIn::new(move |bytes| {
        if functions::bots::GetAdminedBots::from_bytes(bytes).is_ok() {
            let bots = vec![minimal_user(
                701,
                "Alpha Bot",
                "alpha_helper_bot",
                true,
                true,
                true,
            )];
            return Reply::Result(bots.to_bytes());
        }
        if let Ok(req) = functions::bots::CreateBot::from_bytes(bytes) {
            *lock(&created_c) = Some(req.name.clone());
            return Reply::Result(
                minimal_user(702, &req.name, &req.username, false, false, true).to_bytes(),
            );
        }
        if functions::bots::SetBotInfo::from_bytes(bytes).is_ok() {
            info_c.store(true, Ordering::SeqCst);
            return Reply::Result(bool_true_bytes());
        }
        if let Ok(req) = functions::bots::SetBotSettings::from_bytes(bytes) {
            if req.bot_to_bot_communication_mode == Some(true) {
                b2b_c.store(true, Ordering::SeqCst);
            }
            if req.guestchat == Some(true) {
                guest_c.store(true, Ordering::SeqCst);
            }
            return Reply::Result(
                minimal_user(
                    701,
                    "Alpha Bot",
                    "alpha_helper_bot",
                    req.guestchat.unwrap_or(true),
                    req.guard.unwrap_or(true),
                    req.can_manage_bots.unwrap_or(true),
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::bots::ExportBotToken::from_bytes(bytes) {
            let token = if req.revoke {
                revoke_c.fetch_add(1, Ordering::SeqCst);
                "701:ROTATED_SECRET_TOKEN"
            } else {
                "701:INITIAL_SECRET_TOKEN"
            };
            return Reply::Result(
                types::bots::ExportedBotToken {
                    token: token.to_owned(),
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    // 1. Load managed bots & verify guest-mention scope notice.
    s.client.dispatch(ClientCommand::OpenBotManagement);
    assert!(s.tick_until(|c| c.snapshot_ref().bot_management.bots.len() == 1));
    let mention = s
        .client
        .snapshot_ref()
        .bot_management
        .active_guest_mention("Hey @alpha_helper_bot summarize this");
    assert!(mention.as_ref().is_some_and(|(tag, notice)| {
        tag == "@alpha_helper_bot" && notice.contains("only this message")
    }));

    // 2. Create delegated bot (invalid username rejected before RPC; valid succeeds).
    s.client.dispatch(ClientCommand::CreateDelegatedBot(
        CreateDelegatedBotRequest {
            name: "Bad".into(),
            username: "not_valid".into(),
            manager_user_id: None,
        },
    ));
    s.client.tick();
    assert!(s.client.snapshot_ref().bot_management.error.is_some());

    s.client.dispatch(ClientCommand::CreateDelegatedBot(
        CreateDelegatedBotRequest {
            name: "Ops Delegate".into(),
            username: "ops_delegate_bot".into(),
            manager_user_id: None,
        },
    ));
    assert!(s.tick_until(|c| {
        c.snapshot_ref().bot_management.bots.len() == 2
            && lock(&created_name).as_deref() == Some("Ops Delegate")
    }));

    // 3. Edit bot profile & toggle bot-to-bot + guestchat permissions.
    s.client
        .dispatch(ClientCommand::UpdateBotProfile(UpdateBotProfileRequest {
            bot_id: 701,
            name: "Alpha Updated".into(),
            about: "Helper".into(),
            description: "Handles guest mentions".into(),
        }));
    assert!(s.tick_until(|c| {
        info_saved.load(Ordering::SeqCst)
            && c.snapshot_ref()
                .bot_management
                .bots
                .iter()
                .any(|b| b.bot_id == 701 && b.name == "Alpha Updated")
    }));

    s.client.dispatch(ClientCommand::UpdateBotPermissions(
        UpdateBotPermissionsRequest {
            bot_id: 701,
            guest_chat: Some(BotSettingToggle::Allow),
            bot_to_bot: Some(BotSettingToggle::Allow),
            can_manage_bots: None,
            guard: None,
        },
    ));
    assert!(s.tick_until(|c| {
        b2b_sent.load(Ordering::SeqCst)
            && guest_sent.load(Ordering::SeqCst)
            && c.snapshot_ref()
                .bot_management
                .bots
                .iter()
                .any(|b| b.bot_id == 701 && b.bot_to_bot_enabled && b.guest_chat_enabled)
    }));

    // 4. Reveal token, then revoke & rotate (must stay masked after rotation!).
    s.client.dispatch(ClientCommand::ManageBotToken {
        bot_id: 701,
        action: BotTokenAction::Reveal,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .bot_management
            .bots
            .iter()
            .any(|b| b.bot_id == 701 && b.display_token() == "701:INITIAL_SECRET_TOKEN")
    }));

    s.client.dispatch(ClientCommand::ManageBotToken {
        bot_id: 701,
        action: BotTokenAction::RevokeAndRotate,
    });
    assert!(s.tick_until(|c| {
        revoke_calls.load(Ordering::SeqCst) == 1
            && c.snapshot_ref().bot_management.bots.iter().any(|b| {
                b.bot_id == 701
                    && b.exported_token.as_deref() == Some("701:ROTATED_SECRET_TOKEN")
                    && b.display_token() == MASKED_BOT_TOKEN
            })
    }));

    // 5. Deliver a live message with `guestchat_via_from` and confirm attribution is recorded.
    let update = enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![enums::Update::NewMessage(types::UpdateNewMessage {
            message: enums::Message::Message(Box::new(types::Message {
                out: false,
                mentioned: true,
                media_unread: false,
                silent: false,
                post: false,
                from_scheduled: false,
                legacy: false,
                edit_hide: false,
                pinned: false,
                noforwards: false,
                invert_media: false,
                offline: false,
                video_processing_pending: false,
                paid_suggested_post_stars: false,
                paid_suggested_post_ton: false,
                id: 5001,
                from_id: Some(enums::Peer::User(types::PeerUser { user_id: 701 })),
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                guestchat_via_from: Some(enums::Peer::User(types::PeerUser { user_id: 701 })),
                reply_to: None,
                date: 1_700_000_000,
                message: "Guest bot answer here".into(),
                media: None,
                reply_markup: None,
                entities: None,
                views: None,
                forwards: None,
                replies: None,
                edit_date: None,
                post_author: None,
                grouped_id: None,
                reactions: None,
                restriction_reason: None,
                ttl_period: None,
                quick_reply_shortcut_id: None,
                effect: None,
                factcheck: None,
                report_delivery_until_date: None,
                paid_message_stars: None,
                suggested_post: None,
                schedule_repeat_period: None,
                summary_from_language: None,
                rich_message: None,
            })),
            pts: 10,
            pts_count: 1,
        })],
        users: vec![minimal_user(
            701,
            "Alpha Bot",
            "alpha_helper_bot",
            true,
            true,
            true,
        )],
        chats: Vec::new(),
        date: 1_700_000_000,
        seq: 1,
    }));
    s.deliver(update.to_bytes());
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .bot_management
            .guest_reply_for(CHAT, 5001)
            .is_some_and(|attr| attr.label == "@alpha_helper_bot")
    }));
}

#[test]
fn automated_group_moderator_assigns_guard_bot_and_reads_channel_full() {
    let ch_id = 8801_i64;
    let group_chat = ChatId::Channel(ch_id);
    let assigned_guard = Arc::new(Mutex::new(None::<(bool, bool, Option<i64>)>));
    let assigned_c = Arc::clone(&assigned_guard);

    let mut s = SignedIn::new(move |bytes| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(bytes) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: Vec::new(),
                        messages: Vec::new(),
                        chats: Vec::new(),
                        users: Vec::new(),
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            let ch = enums::Chat::Channel(Box::new(types::Channel {
                creator: true,
                left: false,
                broadcast: false,
                verified: false,
                megagroup: true,
                restricted: false,
                signatures: false,
                min: false,
                scam: false,
                has_link: false,
                has_geo: false,
                slowmode_enabled: false,
                call_active: false,
                call_not_empty: false,
                fake: false,
                gigagroup: false,
                noforwards: false,
                join_to_send: false,
                join_request: false,
                forum: false,
                stories_hidden: false,
                stories_hidden_min: false,
                stories_unavailable: false,
                signature_profiles: false,
                autotranslation: false,
                broadcast_messages_allowed: false,
                monoforum: false,
                forum_tabs: false,
                forum_sidebar: false,
                in_news: false,
                id: ch_id,
                access_hash: Some(55_555),
                title: "Moderated Group".into(),
                username: Some("mod_group".into()),
                photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
                date: 1_700_000_000,
                restriction_reason: None,
                admin_rights: None,
                banned_rights: None,
                default_banned_rights: None,
                participants_count: Some(42),
                usernames: None,
                stories_max_id: None,
                color: None,
                profile_color: None,
                emoji_status: None,
                level: None,
                subscription_until_date: None,
                bot_verification_icon: None,
                send_paid_messages_stars: None,
                linked_monoforum_id: None,
                linked_community_id: None,
                pinned_msg_id: None,
            }));
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::Channel(types::PeerChannel { channel_id: ch_id }),
                        top_message: 0,
                        read_inbox_max_id: 0,
                        read_outbox_max_id: 0,
                        unread_count: 0,
                        unread_mentions_count: 0,
                        unread_reactions_count: 0,
                        unread_poll_votes_count: 0,
                        notify_settings: types::PeerNotifySettings {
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
                        },
                        pts: Some(1),
                        draft: None,
                        folder_id: None,
                        ttl_period: None,
                    }))],
                    messages: Vec::new(),
                    chats: vec![ch],
                    users: vec![minimal_user(
                        777,
                        "Shield Guard",
                        "shield_guard_bot",
                        false,
                        true,
                        false,
                    )],
                    topics: None,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::channels::ToggleJoinRequest::from_bytes(bytes) {
            let bot_id = match req.guard_bot {
                Some(enums::InputUser::InputUser(u)) => Some(u.user_id),
                _ => None,
            };
            *lock(&assigned_c) = Some((req.enabled, req.apply_to_invites, bot_id));
            return Reply::Result(empty_updates(1_700_000_000));
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(s.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == group_chat)));

    s.client
        .dispatch(ClientCommand::OpenGroupModeration(group_chat));
    s.client.tick();

    s.client
        .dispatch(ClientCommand::AssignGuardBot(AssignGuardBotRequest {
            chat: group_chat,
            policy: GuardJoinPolicy::RequireApprovalOnInvites,
            guard_bot_id: Some(777),
        }));
    assert!(s.tick_until(|c| {
        *lock(&assigned_guard) == Some((true, true, Some(777)))
            && c.snapshot_ref().group_moderation.guard_bot_id == Some(777)
            && c.snapshot_ref().group_moderation.guard_policy
                == GuardJoinPolicy::RequireApprovalOnInvites
    }));
}

#[test]
fn ai_text_editing_and_post_summarization_cover_styles_cancellation_and_unavailable_fallback() {
    let hold_next_compose = Arc::new(AtomicBool::new(false));
    let hold_c = Arc::clone(&hold_next_compose);
    let fail_next_summary = Arc::new(AtomicBool::new(false));
    let fail_sum_c = Arc::clone(&fail_next_summary);
    let last_compose_tone = Arc::new(Mutex::new(None::<String>));
    let tone_c = Arc::clone(&last_compose_tone);
    let last_compose_lang = Arc::new(Mutex::new(None::<String>));
    let lang_c = Arc::clone(&last_compose_lang);

    let mut s = SignedIn::new(move |bytes| {
        if let Ok(req) = functions::messages::ComposeMessageWithAi::from_bytes(bytes) {
            *lock(&lang_c) = req.translate_to_lang.clone();
            if let Some(enums::InputAiComposeTone::Default(t)) = req.tone {
                *lock(&tone_c) = Some(t.tone);
            }
            if hold_c.load(Ordering::SeqCst) {
                return Reply::Silence;
            }
            let out = if req.translate_to_lang.as_deref() == Some("es") {
                "Hola equipo, revisemos el plan."
            } else {
                "Dear team, please review the plan."
            };
            return Reply::Result(
                types::messages::ComposedMessageWithAi {
                    result_text: types::TextWithEntities {
                        text: out.to_owned(),
                        entities: Vec::new(),
                    },
                    diff_text: None,
                }
                .to_bytes(),
            );
        }
        if functions::messages::SummarizeText::from_bytes(bytes).is_ok() {
            if fail_sum_c.load(Ordering::SeqCst) {
                return Reply::Error(400, "SUMMARY_UNAVAILABLE".into());
            }
            return Reply::Result(
                types::TextWithEntities {
                    text: "Key takeaway: Cranpose ships unified services across all targets."
                        .into(),
                    entities: Vec::new(),
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    // 1. Rewrite with Formal style.
    s.client.dispatch(ClientCommand::OpenAiTextEditor {
        text: "hey team check the plan".into(),
    });
    s.client
        .dispatch(ClientCommand::RunAiTextEdit(AiEditRequest {
            source_text: "hey team check the plan".into(),
            mode: AiComposeMode::Rewrite,
            tone: AiComposeTone::Formal,
            translate_to_lang: None,
        }));
    assert!(s.tick_until(|c| {
        c.snapshot_ref().ai_assist.edit.result_text.as_deref()
            == Some("Dear team, please review the plan.")
            && lock(&last_compose_tone).as_deref() == Some("formal")
    }));

    // 2. Translate mode.
    s.client
        .dispatch(ClientCommand::RunAiTextEdit(AiEditRequest {
            source_text: "hey team check the plan".into(),
            mode: AiComposeMode::Translate,
            tone: AiComposeTone::Neutral,
            translate_to_lang: Some("es".into()),
        }));
    assert!(s.tick_until(|c| {
        c.snapshot_ref().ai_assist.edit.result_text.as_deref()
            == Some("Hola equipo, revisemos el plan.")
            && lock(&last_compose_lang).as_deref() == Some("es")
    }));

    // 3. Cancellation preserves original text and clears loading/result.
    hold_next_compose.store(true, Ordering::SeqCst);
    s.client
        .dispatch(ClientCommand::RunAiTextEdit(AiEditRequest {
            source_text: "keep my original".into(),
            mode: AiComposeMode::Proofread,
            tone: AiComposeTone::Neutral,
            translate_to_lang: None,
        }));
    s.client.tick();
    assert!(s.client.snapshot_ref().ai_assist.edit.loading);
    s.client.dispatch(ClientCommand::CancelAiTextEdit);
    s.client.tick();
    let edit = &s.client.snapshot_ref().ai_assist.edit;
    assert!(!edit.loading);
    assert!(edit.cancelled);
    assert_eq!(edit.source_text, "keep my original");
    assert!(edit.result_text.is_none());

    // 4. Summarize post success + Original toggle.
    s.client.dispatch(ClientCommand::OpenTextSummary {
        target: SummaryTarget::Message {
            chat: CHAT,
            message_id: 99,
            title: "Tech Channel".into(),
        },
        original_text: "Full long channel post body about Cranpose unified services.".into(),
    });
    s.client.dispatch(ClientCommand::RunTextSummary {
        to_lang: None,
        tone: None,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref().ai_assist.summary.summary_text.is_some()
            && c.snapshot_ref().ai_assist.summary.disclosure_acknowledged
    }));
    s.client
        .dispatch(ClientCommand::SetSummaryViewMode(SummaryViewMode::Original));
    s.client.tick();
    assert_eq!(
        s.client.snapshot_ref().ai_assist.summary.view_mode,
        SummaryViewMode::Original
    );
    assert_eq!(
        s.client.snapshot_ref().ai_assist.summary.original_text,
        "Full long channel post body about Cranpose unified services."
    );

    // 5. Server unavailable error surfaces graceful availability notice while retaining original.
    fail_next_summary.store(true, Ordering::SeqCst);
    s.client.dispatch(ClientCommand::RunTextSummary {
        to_lang: None,
        tone: None,
    });
    assert!(s.tick_until(|c| {
        matches!(
            c.snapshot_ref().ai_assist.summary.availability,
            AiFeatureAvailability::Unavailable(_)
        ) && !c.snapshot_ref().ai_assist.summary.original_text.is_empty()
    }));
}
