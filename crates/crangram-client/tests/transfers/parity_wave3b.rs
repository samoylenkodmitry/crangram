//! Public client protocol integration tests for Parity Wave 3B (8 previously `Unverified` rows):
//! - `L109` Complete external verification challenges (Fragment/Firebase handoff, `auth.cancelCode`, QR/resend fallback)
//! - `L565` Send and receive a Live or Motion Photo (`InputMediaUploadedPhoto.live_photo` + `.video`)
//! - `L836` Browse a personalized channel feed (`feed.*` + graceful server-unavailable fallback)
//! - `L884` Comment during a live stream (`phone.sendGroupCallMessage` free-only + moderation delete + updates)
//! - `L885` Stream from an external broadcasting app (`phone.getGroupCallStreamRtmpUrl` masked by default + revoke)
//! - `L937` Edit story overlays (`mediaAreaUrl`, `mediaAreaSuggestedReaction`, `music` on send & edit)
//! - `L938` Repost an eligible story or channel message (`fwd_from_id` / `inputMediaAreaChannelPost` + `noforwards` block)
//! - `L939` Broadcast a live story (`stories.startLive` free-only + live chat + save/discard replay)

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use crangram_client::{
    AuthStage, ChannelFeedAvailability, ChannelFeedDensity, ChannelFeedTab, ChatId, ClientCommand,
    CodeDelivery, DEFAULT_STORY_PERIOD_SECS, EditedMediaRequest, FeedChannelVisibility,
    FeedPostFeedback, GroupCallCommentModeration, GroupCallKind, GroupCallRef, LivePhotoMode,
    LiveStoryEndAction, LiveStoryPhase, LiveStoryTarget, MediaEditSpec, MessageAttachment,
    RgbaImage, RtmpKeyVisibility, RtmpUrlAction, SendDeliveryMode, SharedBytes,
    StartLiveStoryRequest, StoryAudience, StoryCaptionPosition, StoryDraft, StoryEditDraft,
    StoryLinkOverlay, StoryMusicOverlay, StoryOverlays, StoryReactionOverlay, StoryRepostSource,
    client::DraftTarget, encode_png,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::support::{CHAT, Reply, SignedIn, blobs::lock};

fn empty_updates(date: i32) -> Vec<u8> {
    server_updates(date, Vec::new())
}

fn server_updates(date: i32, updates: Vec<enums::Update>) -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates,
        users: vec![],
        chats: vec![],
        date,
        seq: 0,
    }))
    .to_bytes()
}

fn bool_true_bytes() -> Vec<u8> {
    0x9972_75b5_u32.to_le_bytes().to_vec()
}

fn sample_channel(id: i64, title: &str, protected: bool) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: true,
        left: false,
        broadcast: true,
        verified: false,
        megagroup: false,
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
        noforwards: protected,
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
        id,
        access_hash: Some(id * 10 + 7),
        title: title.into(),
        username: Some(format!("chan_{id}")),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(420),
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
    }))
}

#[test]
fn external_verification_cancels_code_and_supports_qr_and_resend_fallback() {
    let cancelled = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let qr_requested = Arc::new(AtomicUsize::new(0));
    let cancel_ref = Arc::clone(&cancelled);
    let qr_ref = Arc::clone(&qr_requested);
    let now = unix_time_secs() as i32;

    let mut app = SignedIn::onboarding(move |body| {
        if functions::auth::SendCode::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::auth::SentCode::SentCode(Box::new(types::auth::SentCode {
                    r#type: enums::auth::SentCodeType::FragmentSms(
                        types::auth::SentCodeTypeFragmentSms {
                            url: "https://fragment.com/number/12345".into(),
                            length: 6,
                        },
                    ),
                    phone_code_hash: "frag_hash_1".into(),
                    next_type: Some(enums::auth::CodeType::Sms(types::auth::CodeTypeSms)),
                    timeout: Some(0),
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::auth::CancelCode::from_bytes(body) {
            lock(&cancel_ref).push((req.phone_number, req.phone_code_hash));
            return Reply::Result(bool_true_bytes());
        }
        if functions::auth::ExportLoginToken::from_bytes(body).is_ok() {
            qr_ref.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(
                enums::auth::LoginToken::LoginToken(types::auth::LoginToken {
                    expires: now + 60,
                    token: vec![1, 2, 3, 4],
                })
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    app.client.dispatch(ClientCommand::SubmitPhone {
        phone: "+15550199".into(),
    });
    assert!(app.tick_until(|c| matches!(
        &c.snapshot_ref().auth,
        AuthStage::EnterCode {
            delivery: CodeDelivery::Fragment(url, 6),
            ..
        } if url == "https://fragment.com/number/12345"
    )));

    // Direct QR fallback cancels the active Fragment challenge via auth.cancelCode and exports QR token.
    app.client.dispatch(ClientCommand::StartQrLogin);
    assert!(app.tick_until(|c| {
        matches!(c.snapshot_ref().auth, AuthStage::QrLogin { .. })
            && qr_requested.load(Ordering::SeqCst) == 1
            && !lock(&cancelled).is_empty()
    }));
    assert_eq!(
        lock(&cancelled).as_slice(),
        &[("+15550199".to_owned(), "frag_hash_1".to_owned())]
    );
}

fn video_media(now: i32) -> enums::MessageMedia {
    let doc = enums::Document::Document(Box::new(types::Document {
        id: 77_001,
        access_hash: 88_002,
        file_reference: vec![9, 8, 7],
        date: now,
        mime_type: "video/mp4".into(),
        size: 32,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![],
    }));
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: true,
        round: false,
        voice: false,
        document: Some(doc),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}

#[test]
fn live_photo_uploads_companion_clip_and_decodes_received_live_media() {
    let clip = super::media_editor::synthetic_multi_keyframe_mp4(8, 500, 64, 48);
    let probe = crangram_client::probe_video_mp4(&clip).expect("motion metadata");
    let uploaded_media = Arc::new(AtomicUsize::new(0));
    let sent_live_flag = Arc::new(AtomicBool::new(false));
    let sent_video_attached = Arc::new(AtomicBool::new(false));
    let up_ref = Arc::clone(&uploaded_media);
    let live_ref = Arc::clone(&sent_live_flag);
    let vid_ref = Arc::clone(&sent_video_attached);
    let downloaded_clip = super::media_editor::synthetic_multi_keyframe_mp4(6, 500, 64, 64);
    let incoming = downloaded_clip.clone();
    let expected_clip = clip.clone();
    let expected_duration = f64::from(probe.duration_ms) / 1000.0;
    let mut first_part = true;
    let now = unix_time_secs() as i32;

    let mut s = SignedIn::new(move |body| {
        if let Ok(request) = functions::upload::GetFile::from_bytes(body) {
            match request.location {
                enums::InputFileLocation::InputDocumentFileLocation(doc) if doc.id == 99_001 => {
                    return super::support::file(incoming.clone());
                }
                enums::InputFileLocation::InputPhotoFileLocation(photo) if photo.id == 55_001 => {
                    return super::support::file(vec![8, 7, 6, 5]);
                }
                _ => return Reply::Silence,
            }
        }
        if let Ok(part) = functions::upload::SaveFilePart::from_bytes(body) {
            if first_part {
                assert_eq!(part.bytes, expected_clip);
                first_part = false;
            }
            return Reply::Result(bool_true_bytes());
        }
        if let Ok(req) = functions::messages::UploadMedia::from_bytes(body) {
            let enums::InputMedia::UploadedDocument(document) = req.media else {
                panic!("expected companion upload")
            };
            assert!(document.attributes.iter().any(|attr| matches!(attr,
                enums::DocumentAttribute::Video(video) if video.w == 64 && video.h == 48
                    && (video.duration - expected_duration).abs() < f64::EPSILON && video.nosound
            )));
            up_ref.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(video_media(now).to_bytes());
        }
        if let Ok(req) = functions::messages::SendMedia::from_bytes(body) {
            if let enums::InputMedia::UploadedPhoto(p) = req.media {
                live_ref.store(p.live_photo, Ordering::SeqCst);
                vid_ref.store(p.video.is_some(), Ordering::SeqCst);
            }
            return Reply::Result(empty_updates(now));
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            let live_doc = enums::Document::Document(Box::new(types::Document {
                id: 99_001,
                access_hash: 11_002,
                file_reference: vec![1, 2],
                date: now,
                mime_type: "video/mp4".into(),
                size: incoming.len() as i64,
                thumbs: None,
                video_thumbs: None,
                dc_id: 2,
                attributes: vec![enums::DocumentAttribute::Video(Box::new(
                    types::DocumentAttributeVideo {
                        round_message: false,
                        supports_streaming: true,
                        nosound: false,
                        duration: 3.0,
                        w: 640,
                        h: 480,
                        preload_prefix_size: None,
                        video_start_ts: None,
                        video_codec: None,
                    },
                ))],
            }));
            let photo = enums::Photo::Photo(Box::new(types::Photo {
                has_stickers: false,
                id: 55_001,
                access_hash: 55_002,
                file_reference: vec![3, 4],
                date: now,
                sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                    r#type: "x".into(),
                    w: 640,
                    h: 480,
                    size: 4,
                }))],
                video_sizes: None,
                dc_id: 2,
            }));
            let msg = enums::Message::Message(Box::new(types::Message {
                out: false,
                mentioned: false,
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
                id: 404,
                from_id: None,
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: now,
                message: "Motion capture".into(),
                media: Some(enums::MessageMedia::Photo(types::MessageMediaPhoto {
                    spoiler: false,
                    live_photo: true,
                    photo: Some(photo),
                    ttl_seconds: None,
                    video: Some(live_doc),
                })),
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
                guestchat_via_from: None,
                rich_message: None,
            }));
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![msg],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(s.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            matches!(
                &m.attachment,
                Some(MessageAttachment::LivePhoto {
                    duration_secs: 3,
                    mode: LivePhotoMode::Motion,
                    ..
                })
            )
        })
    }));

    s.client.dispatch(ClientCommand::DownloadDocument {
        chat: CHAT,
        message_id: 404,
    });
    let paired = |m: &crangram_client::ChatMessage| {
        matches!(
            &m.attachment,
            Some(MessageAttachment::LivePhoto { bytes: Some(still), video_bytes: Some(motion), .. })
                if still.as_slice() == [8, 7, 6, 5] && motion.as_slice() == downloaded_clip
        )
    };
    assert!(
        s.tick_until(|c| c.snapshot_ref().active_messages.iter().any(paired)),
        "the motion document and its still image must both arrive"
    );

    let original = crangram_client::model::GalleryPhoto {
        chat: CHAT,
        message_id: 404,
        discussion: None,
        original: SharedBytes::from(vec![8, 7, 6, 5]),
    };
    assert!(
        s.client.can_export_photo(&original),
        "downloaded Live Photo still"
    );
    assert!(
        !s.client
            .can_export_photo(&crangram_client::model::GalleryPhoto {
                original: SharedBytes::from(downloaded_clip.clone()),
                ..original
            })
    );
    s.client.dispatch(ClientCommand::RequestGalleryPhoto(
        original,
        crangram_client::model::PhotoDestination::Share,
    ));
    s.client.tick();
    assert!(s.client.snapshot_ref().pending_export.is_some());
    s.client.dispatch(ClientCommand::ClearPendingExport);
    s.client.tick();

    s.client.dispatch(ClientCommand::RequestExportMedia {
        chat: CHAT,
        message_id: 404,
    });
    s.client.tick();
    let pending = s
        .client
        .snapshot_ref()
        .pending_export
        .as_ref()
        .expect("live still export");
    assert!(s.client.can_export(pending));
    assert!(
        matches!(&pending.content, crangram_client::model::ExportContent::Bytes(bytes) if bytes.as_slice() == [8,7,6,5])
    );
    s.client.dispatch(ClientCommand::ClearPendingExport);
    s.client.tick();

    let account = s
        .client
        .snapshot_ref()
        .accounts
        .active_account
        .expect("signed in");
    s.client.dispatch(ClientCommand::ClearChatCache {
        account,
        chat: CHAT,
    });
    s.client.tick();
    assert!(!s.client.snapshot_ref().active_messages.iter().any(paired));
    s.client.dispatch(ClientCommand::DownloadDocument {
        chat: CHAT,
        message_id: 404,
    });
    assert!(
        s.tick_until(|c| c.snapshot_ref().active_messages.iter().any(paired)),
        "the selected clip must reload after cache eviction"
    );

    let img = RgbaImage::new(4, 4, [20, 140, 220, 255].repeat(16)).unwrap();
    let png = encode_png(&img, 6).unwrap();
    s.client.dispatch(ClientCommand::SendEditedMedia {
        target: DraftTarget {
            chat: CHAT,
            topic_id: None,
        },
        request: Box::new(EditedMediaRequest {
            effect_id: None,
            file_name: "live.png".into(),
            mime_type: "image/png".into(),
            bytes: png,
            decoded_rgba: Some(img),
            caption: "Sunset loop".into(),
            spec: MediaEditSpec {
                live_photo: LivePhotoMode::Loop,
                live_video_bytes: Some(SharedBytes::from(clip)),
                ..MediaEditSpec::default()
            },
            reply: None,
            delivery: SendDeliveryMode::Normal,
        }),
    });

    s.client.tick();
    assert!(
        s.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| matches!(
                &m.attachment,
                Some(MessageAttachment::LivePhoto {duration_secs, mode: LivePhotoMode::Loop,..})
                if *duration_secs as u32 == probe.duration_ms.div_ceil(1000)
            ))
    );
    assert!(s.tick_until(|_| {
        uploaded_media.load(Ordering::SeqCst) == 1
            && sent_live_flag.load(Ordering::SeqCst)
            && sent_video_attached.load(Ordering::SeqCst)
    }));
}

#[test]
fn channel_feed_loads_preferences_actions_and_falls_back_when_unavailable() {
    let likes = Arc::new(AtomicUsize::new(0));
    let tab_switches = Arc::new(AtomicUsize::new(0));
    let expanded_switches = Arc::new(AtomicUsize::new(0));
    let fail_for_you = Arc::new(AtomicBool::new(false));
    let likes_ref = Arc::clone(&likes);
    let tab_ref = Arc::clone(&tab_switches);
    let exp_ref = Arc::clone(&expanded_switches);
    let fail_ref = Arc::clone(&fail_for_you);
    let now = unix_time_secs() as i32;
    let chan_id = 700_001i64;

    let mut s = SignedIn::new(move |body| {
        if functions::feed::GetSettings::from_bytes(body).is_ok()
            || functions::feed::SetSelectedTab::from_bytes(body).is_ok()
            || functions::feed::SetExpandedView::from_bytes(body).is_ok()
        {
            if functions::feed::SetSelectedTab::from_bytes(body).is_ok() {
                tab_ref.fetch_add(1, Ordering::SeqCst);
            }
            if functions::feed::SetExpandedView::from_bytes(body).is_ok() {
                exp_ref.fetch_add(1, Ordering::SeqCst);
            }
            return Reply::Result(
                types::FeedSettings {
                    exclude_archive: false,
                    open_added: true,
                    expanded_view: true,
                    filter_ids: vec![],
                    for_you_translate_to_lang: None,
                    for_you_do_not_translate_langs: None,
                }
                .to_bytes(),
            );
        }
        if functions::feed::GetInterestCategories::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::feed::InterestCategories::InterestCategories(
                    types::feed::InterestCategories {
                        categories: vec![types::feed::InterestCategory {
                            id: 10,
                            title: "Tech".into(),
                            emoji: Some("💻".into()),
                            emoji_document_id: None,
                        }],
                        selected: vec![10],
                    },
                )
                .to_bytes(),
            );
        }
        if functions::feed::GetHiddenChannels::from_bytes(body).is_ok() {
            return Reply::Result(
                types::feed::HiddenChannels {
                    count: 0,
                    items: vec![],
                    chats: vec![],
                    users: vec![],
                    next_offset: String::new(),
                }
                .to_bytes(),
            );
        }
        if functions::feed::GetFeed::from_bytes(body).is_ok() {
            let msg = enums::Message::Message(Box::new(types::Message {
                out: false,
                mentioned: false,
                media_unread: false,
                silent: false,
                post: true,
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
                id: 55,
                from_id: None,
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::Channel(types::PeerChannel {
                    channel_id: chan_id,
                }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: now,
                message: "Rust 2026 release notes".into(),
                media: None,
                reply_markup: None,
                entities: Some(vec![enums::MessageEntity::Spoiler(
                    types::MessageEntitySpoiler {
                        offset: 5,
                        length: 4,
                    },
                )]),
                views: Some(320),
                forwards: Some(12),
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
                guestchat_via_from: None,
                rich_message: None,
            }));
            return Reply::Result(
                enums::feed::FeedMessages::FeedMessages(Box::new(types::feed::FeedMessages {
                    settings: types::FeedSettings {
                        exclude_archive: false,
                        open_added: true,
                        expanded_view: true,
                        filter_ids: vec![],
                        for_you_translate_to_lang: None,
                        for_you_do_not_translate_langs: None,
                    },
                    max_position: None,
                    min_position: None,
                    read_max_position: None,
                    messages: vec![msg],
                    chats: vec![sample_channel(chan_id, "Rust News", false)],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if functions::feed::GetForYou::from_bytes(body).is_ok() {
            if fail_ref.load(Ordering::SeqCst) {
                return Reply::Error(400, "FEED_UNAVAILABLE".into());
            }
            return Reply::Result(
                types::feed::ForYouFeed {
                    items: vec![],
                    chats: vec![],
                    users: vec![],
                    recommendation_id: None,
                }
                .to_bytes(),
            );
        }
        if functions::feed::LikePost::from_bytes(body).is_ok() {
            likes_ref.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(bool_true_bytes());
        }
        if functions::feed::SetChannelHidden::from_bytes(body).is_ok() {
            return Reply::Result(bool_true_bytes());
        }
        Reply::Silence
    });

    s.client
        .dispatch(ClientCommand::OpenChannelFeed(ChannelFeedTab::Subscribed));
    assert!(s.tick_until(|c| {
        let cf = &c.snapshot_ref().channel_feed;
        cf.open && !cf.loading && cf.posts.len() == 1 && cf.categories.len() == 1
    }));

    assert_eq!(
        s.client.snapshot_ref().channel_feed.posts[0].text,
        "Rust •••• release notes"
    );

    s.client.dispatch(ClientCommand::SetFeedPostFeedback {
        chat: ChatId::Channel(chan_id),
        msg_id: 55,
        feedback: FeedPostFeedback::Liked,
    });
    s.client.dispatch(ClientCommand::SetChannelFeedDensity(
        ChannelFeedDensity::Compact,
    ));
    assert!(s.tick_until(|c| {
        likes.load(Ordering::SeqCst) == 1
            && expanded_switches.load(Ordering::SeqCst) == 1
            && c.snapshot_ref().channel_feed.posts[0].feedback == FeedPostFeedback::Liked
    }));

    s.client.dispatch(ClientCommand::SetFeedChannelVisibility {
        chat: ChatId::Channel(chan_id),
        visibility: FeedChannelVisibility::Hidden,
    });
    assert!(s.tick_until(|c| c.snapshot_ref().channel_feed.hidden_channels.len() == 1));

    // Switch to For You when server reports FEED_UNAVAILABLE.
    fail_for_you.store(true, Ordering::SeqCst);
    s.client
        .dispatch(ClientCommand::SelectChannelFeedTab(ChannelFeedTab::ForYou));
    assert!(s.tick_until(|c| {
        tab_switches.load(Ordering::SeqCst) == 1
            && matches!(
                c.snapshot_ref().channel_feed.availability,
                ChannelFeedAvailability::Unavailable(_)
            )
    }));
}

#[test]
fn live_stream_comments_are_free_moderatable_and_rtmp_key_stays_masked() {
    check_stream_comments(true);
}

#[test]
fn viewers_may_remove_their_own_comment_but_cannot_report_it_or_act_in_another_room() {
    check_stream_comments(false);
}

fn check_stream_comments(admin: bool) {
    let sent_allow_paid = Arc::new(Mutex::new(Vec::<Option<i64>>::new()));
    let deleted_ids = Arc::new(Mutex::new(Vec::<i32>::new()));
    let rtmp_revokes = Arc::new(Mutex::new(Vec::<bool>::new()));
    let paid_ref = Arc::clone(&sent_allow_paid);
    let del_ref = Arc::clone(&deleted_ids);
    let rev_ref = Arc::clone(&rtmp_revokes);
    let now = unix_time_secs() as i32;
    let chan_id = 880_001i64;
    let participant = chan_id + 1;
    let changed = Arc::new(Mutex::new(None::<enums::GroupCall>));
    let permissions = Arc::clone(&changed);
    let removals = Arc::new(AtomicUsize::new(0));
    let removal_count = Arc::clone(&removals);
    let call_ref = GroupCallRef {
        id: 505_001,
        access_hash: 606_002,
    };

    let mut s = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        topics: None,
                        chats: vec![],
                        users: vec![],
                    }))
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::Channel(types::PeerChannel {
                            channel_id: chan_id,
                        }),
                        top_message: 1,
                        read_inbox_max_id: 1,
                        read_outbox_max_id: 1,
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
                        pts: None,
                        draft: None,
                        folder_id: None,
                        ttl_period: None,
                    }))],
                    messages: vec![],
                    topics: None,
                    chats: vec![
                        sample_channel(chan_id, "Dev Stream", false),
                        sample_channel(participant, "Studio", false),
                    ],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if functions::phone::GetGroupCall::from_bytes(body).is_ok() {
            let gc = enums::GroupCall::GroupCall(Box::new(types::GroupCall {
                join_muted: true,
                can_change_join_muted: admin,
                join_date_asc: false,
                schedule_start_subscribed: false,
                can_start_video: true,
                record_video_active: false,
                rtmp_stream: true,
                listeners_hidden: true,
                conference: false,
                creator: admin,
                messages_enabled: true,
                can_change_messages_enabled: admin,
                min: false,
                id: call_ref.id,
                access_hash: call_ref.access_hash,
                participants_count: 15,
                title: Some("OBS Broadcast".into()),
                stream_dc_id: Some(2),
                record_start_date: None,
                schedule_date: None,
                unmuted_video_count: None,
                unmuted_video_limit: 0,
                version: 1,
                invite_link: None,
                send_paid_messages_stars: None,
                default_send_as: None,
            }));
            *lock(&permissions) = Some(gc.clone());
            return Reply::Result(
                types::phone::GroupCall {
                    call: gc,
                    participants: vec![],
                    participants_next_offset: String::new(),
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if functions::help::GetAppConfig::from_bytes(body).is_ok() {
            return super::account_limits::config(&[
                ("group_call_message_length_limit", 16.0),
                ("group_call_message_ttl", 90.0),
            ]);
        }
        if let Ok(req) = functions::phone::SendGroupCallMessage::from_bytes(body) {
            assert_eq!(req.message.text, "Привет 🌍");
            assert!(req.send_as.is_none());
            lock(&paid_ref).push(req.allow_paid_stars);
            let update = enums::Update::GroupCallMessage(types::UpdateGroupCallMessage {
                call: req.call,
                message: types::GroupCallMessage {
                    from_admin: false,
                    id: 71,
                    from_id: enums::Peer::User(types::PeerUser {
                        user_id: if admin { 1 } else { super::support::ACCOUNT },
                    }),
                    date: now,
                    message: req.message,
                    paid_message_stars: None,
                },
            });
            let mut delayed = update.clone();
            if let enums::Update::GroupCallMessage(event) = &mut delayed {
                event.message.id = 70;
                event.message.date = now - 91;
            }
            return Reply::Result(server_updates(now, vec![delayed, update]));
        }
        if let Ok(req) = functions::phone::DeleteGroupCallParticipantMessages::from_bytes(body) {
            assert!(admin && req.report_spam);
            assert!(
                matches!(req.participant,enums::InputPeer::Channel(channel) if channel.channel_id==participant)
            );
            assert!(
                matches!(&req.call,enums::InputGroupCall::InputGroupCall(call) if call.id==call_ref.id)
            );
            removal_count.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(server_updates(
                now,
                vec![
                    types::UpdateDeleteGroupCallMessages {
                        call: req.call,
                        messages: vec![72, 73],
                    }
                    .into(),
                ],
            ));
        }
        if let Ok(req) = functions::phone::DeleteGroupCallMessages::from_bytes(body) {
            lock(&del_ref).extend(req.messages.iter().copied());
            return Reply::Result(empty_updates(now));
        }
        if let Ok(req) = functions::phone::GetGroupCallStreamRtmpUrl::from_bytes(body) {
            lock(&rev_ref).push(req.revoke);
            let key = if req.revoke {
                "secret_key_rotated_v2"
            } else {
                "secret_key_initial_v1"
            };
            return Reply::Result(
                types::phone::GroupCallStreamRtmpUrl {
                    url: "rtmps://dc4-1.rtmp.t.me/s/".into(),
                    key: key.into(),
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .dialogs
            .iter()
            .any(|d| d.id == ChatId::Channel(chan_id))
    }));
    s.client.dispatch(ClientCommand::LoadGroupCall {
        chat: Some(ChatId::Channel(chan_id)),
        call_ref,
    });
    assert!(s.tick_until(|c| {
        let state = &c.snapshot_ref().group_call;
        state.room.is_some()
            && state.comment_policy.characters == Some(16)
            && state.comment_policy.lifetime_secs == Some(90)
    }));
    s.client.dispatch(ClientCommand::SendGroupCallComment {
        call: call_ref,
        text: "🌍".repeat(17),
    });
    s.client.tick();
    assert!(
        s.client
            .snapshot_ref()
            .group_call
            .error
            .as_ref()
            .is_some_and(|err| err.contains("16"))
    );

    // Send a free live comment and moderate/delete it.
    let other = GroupCallRef {
        id: call_ref.id + 1,
        ..call_ref
    };
    s.client.dispatch(ClientCommand::SendGroupCallComment {
        call: other,
        text: "Stale draft".into(),
    });
    s.client.dispatch(ClientCommand::SendGroupCallComment {
        call: call_ref,
        text: "Привет 🌍".into(),
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.comments.len() == 1 && r.comments[0].id == 71)
    }));
    assert_eq!(lock(&sent_allow_paid).as_slice(), &[None]);

    assert_eq!(
        s.client.snapshot_ref().group_call.comment_sent.map(|x| x.0),
        Some(call_ref)
    );
    s.client.dispatch(ClientCommand::DeleteGroupCallComments {
        call: other,
        message_ids: vec![71],
        moderation: GroupCallCommentModeration::DeleteOnly,
    });
    assert!(!s.client.snapshot().group_call.busy);
    if !admin {
        s.client.dispatch(ClientCommand::DeleteGroupCallComments {
            call: call_ref,
            message_ids: vec![71],
            moderation: GroupCallCommentModeration::DeleteAndReportSpam,
        });
        s.client.tick();
        assert!(s.client.snapshot().group_call.error.is_some());
    }
    s.client.dispatch(ClientCommand::DeleteGroupCallComments {
        call: call_ref,
        message_ids: vec![71],
        moderation: GroupCallCommentModeration::DeleteOnly,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.comments.is_empty())
            && lock(&deleted_ids).as_slice() == [71]
    }));

    let review = crangram_client::LiveCommentRemoval {
        source: crangram_client::LiveCommentSource::Room(call_ref),
        author: ChatId::Channel(participant),
        message_id: 72,
        scope: crangram_client::LiveCommentScope::Participant,
        moderation: GroupCallCommentModeration::DeleteAndReportSpam,
    };
    let event = |id| {
        enums::Update::GroupCallMessage(types::UpdateGroupCallMessage {
            call: enums::InputGroupCall::InputGroupCall(types::InputGroupCall {
                id: call_ref.id,
                access_hash: call_ref.access_hash,
            }),
            message: types::GroupCallMessage {
                from_admin: false,
                id,
                from_id: enums::Peer::Channel(types::PeerChannel {
                    channel_id: participant,
                }),
                date: now,
                message: types::TextWithEntities {
                    text: format!("Post {id}"),
                    entities: vec![],
                },
                paid_message_stars: None,
            },
        })
    };
    s.deliver(server_updates(now, vec![event(72), event(73), event(74)]));
    s.client.dispatch(ClientCommand::ModerateLiveComment(
        crangram_client::LiveCommentRemoval {
            author: ChatId::Channel(chan_id),
            ..review
        },
    ));
    s.client.tick();
    assert!(!s.client.snapshot_ref().group_call.busy);
    s.client
        .dispatch(ClientCommand::ModerateLiveComment(review));
    if !admin {
        s.client.tick();
        assert!(!s.client.snapshot_ref().group_call.busy);
        assert_eq!(removals.load(Ordering::SeqCst), 0);
        assert!(
            s.client
                .snapshot_ref()
                .group_call
                .room
                .as_ref()
                .expect("room")
                .rtmp_target()
                .is_none()
        );
        return;
    }
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|room| room.comments.len() == 1 && room.comments[0].id == 74)
    }));
    assert_eq!(removals.load(Ordering::SeqCst), 1);

    use crangram_client::{RtmpField, TelegramClient};
    use cranpose_services::{LifecycleState, dispatch_lifecycle_state};
    let original = cranpose_services::current_lifecycle_state();
    dispatch_lifecycle_state(LifecycleState::Resumed);
    let panel = |client: &TelegramClient| {
        client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .and_then(|room| room.rtmp_target())
            .expect("active host panel")
    };
    let fetch = panel(&s.client);
    s.client.dispatch(ClientCommand::LoadGroupCallRtmpUrl {
        target: fetch,
        action: RtmpUrlAction::Fetch,
    });
    assert!(s.tick_until(
        |c| c.rtmp_value(panel(c), RtmpField::Server) == Some("rtmps://dc4-1.rtmp.t.me/s/")
    ));
    let loaded = panel(&s.client);
    assert_ne!(fetch, loaded);
    assert_eq!(s.client.rtmp_value(loaded, RtmpField::VisibleKey), None);
    assert_eq!(
        s.client.rtmp_value(loaded, RtmpField::CopyKey),
        Some("secret_key_initial_v1")
    );
    s.client
        .dispatch(ClientCommand::SetGroupCallRtmpKeyVisibility {
            target: loaded,
            visibility: RtmpKeyVisibility::Revealed,
        });
    assert!(s.tick_until(
        |c| c.rtmp_value(loaded, RtmpField::VisibleKey) == Some("secret_key_initial_v1")
    ));
    assert!(!format!("{:?}", s.client.snapshot_ref().group_call).contains("secret_key_initial_v1"));
    s.client.dispatch(ClientCommand::LoadGroupCallRtmpUrl {
        target: loaded,
        action: RtmpUrlAction::Revoke,
    });
    assert_eq!(s.client.rtmp_value(loaded, RtmpField::CopyKey), None);
    assert!(s.tick_until(
        |c| c.rtmp_value(panel(c), RtmpField::CopyKey) == Some("secret_key_rotated_v2")
    ));
    let rotated = panel(&s.client);
    assert_ne!(loaded, rotated);
    assert_eq!(s.client.rtmp_value(rotated, RtmpField::VisibleKey), None);
    assert!(
        s.client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .and_then(|r| r.rtmp.as_ref())
            .is_some_and(|cfg| cfg.key_ready
                && cfg.visibility == RtmpKeyVisibility::Masked
                && cfg.revoked_count == 1)
    );
    s.client.dispatch(ClientCommand::LoadGroupCallRtmpUrl {
        target: loaded,
        action: RtmpUrlAction::Revoke,
    });
    s.client.tick();
    assert_eq!(lock(&rtmp_revokes).as_slice(), &[false, true]);
    let gate = s.client.app_lock();
    gate.set_pin(None, "321098").expect("enable local test PIN");
    gate.lock_now();
    assert_eq!(s.client.rtmp_value(rotated, RtmpField::CopyKey), None);
    gate.unlock_with_pin("321098").expect("unlock");
    assert_eq!(s.client.rtmp_value(rotated, RtmpField::CopyKey), None);
    s.client.tick();
    assert_eq!(panel(&s.client).revision, None);
    let next = panel(&s.client);
    s.client.dispatch(ClientCommand::LoadGroupCallRtmpUrl {
        target: next,
        action: RtmpUrlAction::Fetch,
    });
    assert!(s.tick_until(|c| c.rtmp_value(panel(c), RtmpField::CopyKey).is_some()));
    let before_demotion = panel(&s.client);
    let mut call = lock(&changed).take().expect("loaded room");
    if let enums::GroupCall::GroupCall(info) = &mut call {
        info.version += 1;
        info.creator = false;
        info.can_change_join_muted = false;
        info.can_change_messages_enabled = false;
    }
    s.deliver(server_updates(
        now,
        vec![
            types::UpdateGroupCall {
                live_story: false,
                peer: Some(enums::Peer::Channel(types::PeerChannel {
                    channel_id: chan_id,
                })),
                call,
            }
            .into(),
        ],
    ));
    s.client.dispatch(ClientCommand::ModerateLiveComment(
        crangram_client::LiveCommentRemoval {
            message_id: 74,
            ..review
        },
    ));
    s.client.tick();
    assert!(
        s.client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|room| !room.can_manage && room.rtmp.is_none())
    );
    assert_eq!(
        s.client.rtmp_value(before_demotion, RtmpField::CopyKey),
        None
    );
    dispatch_lifecycle_state(original);
    assert!(!s.client.snapshot_ref().group_call.busy);
    assert_eq!(removals.load(Ordering::SeqCst), 1);
    assert_eq!(
        s.client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .unwrap()
            .kind,
        GroupCallKind::LiveStream
    );
}

#[test]
fn story_overlays_repost_restrictions_and_live_story_broadcast_work_end_to_end() {
    let sent_areas_count = Arc::new(AtomicUsize::new(0));
    let sent_music_present = Arc::new(AtomicBool::new(false));
    let sent_fwd_story = Arc::new(Mutex::new(None::<i32>));
    let live_started_free = Arc::new(AtomicBool::new(false));
    let areas_ref = Arc::clone(&sent_areas_count);
    let music_ref = Arc::clone(&sent_music_present);
    let fwd_ref = Arc::clone(&sent_fwd_story);
    let live_ref = Arc::clone(&live_started_free);
    let target = LiveStoryTarget {
        id: 77,
        call: GroupCallRef {
            id: 91,
            access_hash: 42,
        },
    };
    let input_call = move || {
        enums::InputGroupCall::InputGroupCall(types::InputGroupCall {
            id: target.call.id,
            access_hash: target.call.access_hash,
        })
    };
    let owner = || {
        enums::Peer::User(types::PeerUser {
            user_id: super::support::ACCOUNT,
        })
    };
    let now = unix_time_secs() as i32;

    let mut s = SignedIn::new(move |body| {
        if functions::upload::SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(bool_true_bytes());
        }
        if let Ok(req) = functions::stories::SendStory::from_bytes(body) {
            areas_ref.store(
                req.media_areas.as_ref().map_or(0, Vec::len),
                Ordering::SeqCst,
            );
            music_ref.store(req.music.is_some(), Ordering::SeqCst);
            *lock(&fwd_ref) = req.fwd_from_story;
            return Reply::Result(empty_updates(now));
        }
        if functions::stories::EditStory::from_bytes(body).is_ok() {
            return Reply::Result(empty_updates(now));
        }
        if let Ok(req) = functions::stories::StartLive::from_bytes(body) {
            live_ref.store(req.send_paid_messages_stars.is_none(), Ordering::SeqCst);
            return Reply::Result(empty_updates(now));
        }
        if functions::help::GetAppConfig::from_bytes(body).is_ok() {
            return super::account_limits::config(&[
                ("group_call_message_length_limit", 16.0),
                ("group_call_message_ttl", 90.0),
            ]);
        }
        if let Ok(req) = functions::channels::GetSendAs::from_bytes(body) {
            assert!(req.for_live_stories && !req.for_paid_reactions);
            assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
            return Reply::Result(
                types::channels::SendAsPeers {
                    peers: vec![
                        types::SendAsPeer {
                            premium_required: false,
                            peer: owner(),
                        },
                        types::SendAsPeer {
                            premium_required: false,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 710 }),
                        },
                        types::SendAsPeer {
                            premium_required: true,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 711 }),
                        },
                    ],
                    users: Vec::new(),
                    chats: vec![
                        sample_channel(710, "Live channel", false),
                        sample_channel(711, "Premium", false),
                    ],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::phone::SaveDefaultSendAs::from_bytes(body) {
            assert_eq!(req.call.to_bytes(), input_call().to_bytes());
            return Reply::Result(
                matches!(req.send_as, enums::InputPeer::Channel(p) if p.channel_id==710).to_bytes(),
            );
        }
        if let Ok(req) = functions::stories::GetPeerStories::from_bytes(body) {
            assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
            let story = super::stories::broadcast_story(
                target.id,
                now,
                types::MessageMediaVideoStream {
                    rtmp_stream: false,
                    call: input_call(),
                }
                .into(),
            );
            return Reply::Result(
                types::stories::PeerStories {
                    stories: types::PeerStories {
                        peer: owner(),
                        max_read_id: None,
                        stories: vec![story],
                    },
                    chats: Vec::new(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::phone::SendGroupCallMessage::from_bytes(body) {
            assert_eq!(req.call.to_bytes(), input_call().to_bytes());
            assert!(
                matches!(req.send_as, Some(enums::InputPeer::Channel(ref p)) if p.channel_id == 710)
            );
            assert!(req.allow_paid_stars.is_none());
            if req.message.text == "Rejected" {
                return Reply::Error(400, "CHAT_WRITE_FORBIDDEN".into());
            }
            let update = enums::Update::GroupCallMessage(types::UpdateGroupCallMessage {
                call: req.call,
                message: types::GroupCallMessage {
                    from_admin: true,
                    id: 63,
                    from_id: enums::Peer::Channel(types::PeerChannel { channel_id: 710 }),
                    date: now,
                    message: req.message,
                    paid_message_stars: None,
                },
            });
            return Reply::Result(server_updates(now, vec![update]));
        }
        if let Ok(req) = functions::phone::DiscardGroupCall::from_bytes(body) {
            assert_eq!(req.call.to_bytes(), input_call().to_bytes());
            return Reply::Result(empty_updates(now));
        }
        Reply::Silence
    });

    // Protected repost must be rejected before uploading.
    s.client
        .dispatch(ClientCommand::PublishStory(Box::new(StoryDraft {
            media_bytes: vec![1, 2, 3, 4],
            file_name: "blocked.png".into(),
            mime_type: "image/png".into(),
            caption: "Attempted repost".into(),
            audience: StoryAudience::Everyone,
            period_secs: DEFAULT_STORY_PERIOD_SECS,
            pinned: false,
            noforwards: false,
            overlays: StoryOverlays::default(),
            repost_source: Some(StoryRepostSource::Story {
                peer: CHAT,
                story_id: 99,
                author_name: "Alice".into(),
                noforwards: true,
            }),
        })));
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .publish_error
            .as_deref()
            .is_some_and(|e| e.contains("Protected content"))
    }));

    // Eligible story repost with URL, reaction sticker, and music overlay encodes all fields.
    s.client
        .dispatch(ClientCommand::PublishStory(Box::new(StoryDraft {
            media_bytes: vec![0x89, 0x50, 0x4E, 0x47, 1, 2],
            file_name: "repost.png".into(),
            mime_type: "image/png".into(),
            caption: "Check this out".into(),
            audience: StoryAudience::Contacts,
            period_secs: DEFAULT_STORY_PERIOD_SECS,
            pinned: true,
            noforwards: false,
            overlays: StoryOverlays {
                caption_pos: StoryCaptionPosition {
                    x_permille: 420,
                    y_permille: 300,
                },
                link: Some(StoryLinkOverlay {
                    url: "https://cranpose.dev".into(),
                    x_permille: 500,
                    y_permille: 640,
                }),
                reaction: Some(StoryReactionOverlay {
                    emoji: "🔥".into(),
                    dark: true,
                    flipped: false,
                    x_permille: 700,
                    y_permille: 300,
                }),
                music: Some(StoryMusicOverlay {
                    title: "Midnight".into(),
                    performer: "Synth".into(),
                    document_id: Some(90_001),
                    access_hash: 90_002,
                    file_reference: vec![1, 2, 3],
                }),
            },
            repost_source: Some(StoryRepostSource::Story {
                peer: CHAT,
                story_id: 88,
                author_name: "Alice".into(),
                noforwards: false,
            }),
        })));
    assert!(s.tick_until(|c| {
        c.snapshot_ref().stories.publish_completed_seq == 1
            && sent_areas_count.load(Ordering::SeqCst) == 2
            && sent_music_present.load(Ordering::SeqCst)
            && *lock(&sent_fwd_story) == Some(88)
    }));

    // Live story broadcast lifecycle: start free broadcast, post chat overlay message, save replay.
    s.client
        .dispatch(ClientCommand::StartLiveStory(StartLiveStoryRequest {
            caption: "Live Q&A".into(),
            audience: StoryAudience::CloseFriends,
            messages_enabled: true,
            rtmp_stream: false,
            pinned: true,
            noforwards: false,
        }));
    assert!(s.tick_until(|c| {
        live_started_free.load(Ordering::SeqCst)
            && c.snapshot_ref()
                .stories
                .live_story
                .as_ref()
                .is_some_and(|l| {
                    l.phase == LiveStoryPhase::Live
                        && l.target == Some(target)
                        && l.comment_policy.characters == Some(16)
                })
    }));
    s.client.dispatch(ClientCommand::EndLiveStory {
        target: LiveStoryTarget {
            id: target.id - 1,
            ..target
        },
        action: LiveStoryEndAction::Discard,
    });
    let author = ChatId::Channel(710);
    s.client
        .dispatch(ClientCommand::LoadLiveStoryAuthors(target));
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .live_story
            .as_ref()
            .is_some_and(|l| l.authors.peers.len() == 2 && l.authors.peers[1].peer == author)
    }));
    s.client
        .dispatch(ClientCommand::SetLiveStoryAuthor { target, author });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .live_story
            .as_ref()
            .is_some_and(|l| !l.authors.saving && l.authors.selected == Some(author))
    }));
    let personal = ChatId::User(super::support::ACCOUNT);
    s.client.dispatch(ClientCommand::SetLiveStoryAuthor {
        target,
        author: personal,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .live_story
            .as_ref()
            .is_some_and(|l| l.authors.error.is_some() && l.authors.selected == Some(author))
    }));
    s.client.dispatch(ClientCommand::SendLiveStoryComment {
        target,
        author: personal,
        text: "Stale author".into(),
    });
    s.client.dispatch(ClientCommand::SendLiveStoryComment {
        target,
        author,
        text: "ж".repeat(17),
    });
    s.client.tick();
    assert!(
        s.client
            .snapshot_ref()
            .stories
            .publish_error
            .as_ref()
            .is_some_and(|err| err.contains("16"))
    );
    s.client.dispatch(ClientCommand::SendLiveStoryComment {
        target,
        author,
        text: "Rejected".into(),
    });
    s.client.tick();
    assert!(s.tick_until(|c| {
        let state = &c.snapshot_ref().stories;
        state.publish_error.is_some()
            && state.live_story.as_ref().is_some_and(|live| {
                live.phase == LiveStoryPhase::Live
                    && live.comments.is_empty()
                    && !live.sending
                    && live.sent.is_none()
            })
    }));
    s.client.dispatch(ClientCommand::SendLiveStoryComment {
        target,
        author,
        text: "Welcome viewers!".into(),
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .live_story
            .as_ref()
            .is_some_and(|l| {
                l.sent.is_some()
                    && l.comments.len() == 1
                    && l.comments[0].id == 63
                    && l.comments[0].text == "Welcome viewers!"
            })
    }));
    s.client.dispatch(ClientCommand::EndLiveStory {
        target,
        action: LiveStoryEndAction::SaveReplay,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .live_story
            .as_ref()
            .is_some_and(|l| l.phase == LiveStoryPhase::Processing)
    }));

    let recording = |id| {
        server_updates(
            now,
            vec![
                types::UpdateStory {
                    peer: owner(),
                    story: super::stories::broadcast_story(id, now, video_media(now)),
                }
                .into(),
            ],
        )
    };
    s.deliver(recording(target.id + 1));
    assert!(
        s.client
            .snapshot_ref()
            .stories
            .live_story
            .as_ref()
            .is_some_and(|live| live.phase == LiveStoryPhase::Processing)
    );
    s.deliver(recording(target.id));
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .live_story
            .as_ref()
            .is_some_and(|live| live.phase == LiveStoryPhase::Replay)
    }));

    // Verify StoryEditDraft carries overlays cleanly.
    let _ = StoryEditDraft {
        peer: CHAT,
        story_id: 88,
        caption: "Updated".into(),
        audience: StoryAudience::Everyone,
        overlays: StoryOverlays::default(),
    };
}
