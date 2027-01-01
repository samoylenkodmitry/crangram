//! Offline integration tests for extended profiles (birthday, personal channel, saved music,
//! peer colors, emoji status, paginated groups in common) and contact-specific profile photos (`D07`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, CommonChatsPage, ContactPhotoAction, PeerColorTarget, ProfileBirthday,
    ProfileMusicAction,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            account::{
                SaveMusic, UpdateBirthday, UpdateColor, UpdateEmojiStatus, UpdatePersonalChannel,
            },
            messages::{GetCommonChats, GetDialogs},
            photos::UploadContactProfilePhoto,
            upload::SaveFilePart,
            users::{GetFullUser, GetSavedMusic},
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

pub(super) fn other_user(id: i64, access_hash: i64) -> enums::User {
    sample_user(id, access_hash, "Recipient", false, None, None)
}

fn sample_user(
    id: i64,
    access_hash: i64,
    first: &str,
    self_: bool,
    color_id: Option<i32>,
    emoji_doc_id: Option<i64>,
) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_,
        contact: !self_,
        mutual_contact: !self_,
        deleted: false,
        bot: false,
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
        bot_can_edit: false,
        close_friend: false,
        stories_hidden: false,
        stories_unavailable: false,
        contact_require_premium: false,
        bot_business: false,
        bot_has_main_app: false,
        bot_forum_view: false,
        bot_forum_can_manage_topics: false,
        bot_can_manage_bots: false,
        bot_guestchat: false,
        bot_guard: false,
        bot_forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        first_name: Some(first.into()),
        last_name: None,
        username: Some(first.to_lowercase()),
        phone: None,
        photo: None,
        status: None,
        bot_info_version: None,
        restriction_reason: None,
        bot_inline_placeholder: None,
        lang_code: None,
        emoji_status: emoji_doc_id.map(|document_id| {
            enums::EmojiStatus::EmojiStatus(types::EmojiStatus {
                document_id,
                until: None,
            })
        }),
        usernames: None,
        stories_max_id: None,
        color: color_id.map(|c| {
            enums::PeerColor::PeerColor(types::PeerColor {
                color: Some(c),
                background_emoji_id: None,
            })
        }),
        profile_color: color_id.map(|c| {
            enums::PeerColor::PeerColor(types::PeerColor {
                color: Some(c + 1),
                background_emoji_id: None,
            })
        }),
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

fn sample_channel(
    id: i64,
    access_hash: i64,
    title: &str,
    username: Option<&str>,
    broadcast: bool,
    creator: bool,
) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator,
        left: false,
        broadcast,
        verified: false,
        megagroup: !broadcast,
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
        in_news: false,
        forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        title: title.into(),
        username: username.map(str::to_owned),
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
    }))
}

fn sample_audio_doc(id: i64, title: &str, performer: &str, duration: i32) -> enums::Document {
    enums::Document::Document(Box::new(types::Document {
        id,
        access_hash: id * 10,
        file_reference: vec![1, 2, 3],
        date: 1_700_000_000,
        mime_type: "audio/mpeg".into(),
        size: 1_234_567,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![enums::DocumentAttribute::Audio(Box::new(
            types::DocumentAttributeAudio {
                voice: false,
                duration,
                title: Some(title.into()),
                performer: Some(performer.into()),
                waveform: None,
            },
        ))],
    }))
}

fn audio_message(doc: enums::Document) -> enums::MessageMedia {
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: false,
        round: false,
        voice: false,
        document: Some(doc),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}

fn named_track(title: &str, artist: &str, file_name: &str) -> enums::Document {
    let mut doc = sample_audio_doc(71, title, artist, 90);
    let enums::Document::Document(music) = &mut doc else {
        panic!("sample music")
    };
    music.mime_type = "application/octet-stream".into();
    music.attributes.push(enums::DocumentAttribute::Filename(
        types::DocumentAttributeFilename {
            file_name: file_name.into(),
        },
    ));
    doc
}

#[test]
fn audio_metadata_distinguishes_a_music_title_from_an_uploaded_filename() {
    use crangram_client::extended_profile::extract_music_track;

    let track =
        extract_music_track(&named_track("  ", "  ", "Field_Notes_2.1.M4A")).expect("track");
    assert_eq!(track.title, "Field Notes 2.1");
    assert_eq!(track.performer, None);
    assert_eq!(track.mime_type, "audio/mp4");
    let mirrored = extract_music_track(&named_track("Old_Upload.mp3", "", "Old_Upload.mp3"))
        .expect("old upload");
    assert_eq!(mirrored.title, "Old Upload");
    let tagged = extract_music_track(&named_track("  A_B.Live  ", "  Artist  ", "take_12.mp3"))
        .expect("track");
    assert_eq!(tagged.title, "A_B.Live");
    assert_eq!(tagged.performer.as_deref(), Some("Artist"));
    assert_eq!(tagged.mime_type, "audio/mpeg");
}

#[test]
fn audio_in_a_chat_keeps_the_playback_format_when_the_file_becomes_a_readable_title() {
    use crangram_client::MessageAttachment;
    use crangram_tl::api::functions::messages::GetHistory;

    use super::support::{calls, history};

    let mut app = SignedIn::new(|query| {
        if !calls::<GetHistory>(query) {
            return Reply::unknown();
        }
        let doc = named_track(" ", "  Artist ", "Sample_Field_Recording.ogg");
        let media = audio_message(doc);
        Reply::Result(history(&[(42, media)]))
    });
    assert!(app.tick_until(|client| !client.snapshot_ref().active_messages.is_empty()));
    let Some(MessageAttachment::Audio {
        title,
        performer,
        mime_type,
        ..
    }) = &app.client.snapshot_ref().active_messages[0].attachment
    else {
        panic!("audio attachment")
    };
    assert_eq!(title, "Sample Field Recording");
    assert_eq!(performer.as_deref(), Some("Artist"));
    assert_eq!(mime_type, "audio/ogg");
}

#[test]
fn the_player_returns_to_the_audio_message_but_ignores_a_stale_source() {
    use crangram_tl::api::functions::messages::GetHistory;

    use super::support::{CHAT, calls, history, photo};

    const TRACK: i32 = 81;
    const PHOTO: i32 = 82;
    let mut app = SignedIn::new(|query| {
        if calls::<GetHistory>(query) {
            let track = audio_message(sample_audio_doc(101, "Island", "CranArtist", 185));
            return Reply::Result(history(&[(TRACK, track), (PHOTO, photo(PHOTO, 256))]));
        }
        Reply::unknown()
    });
    assert!(app.tick_until(|client| {
        client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == i64::from(TRACK))
    }));
    let other = ChatId::User(82);
    app.client.dispatch(ClientCommand::OpenChat(Some(other)));
    app.client.tick();
    let open = |id| ClientCommand::OpenAudioSource {
        chat: CHAT,
        message_id: i64::from(id),
    };
    for stale in [PHOTO, TRACK + 100] {
        app.client.dispatch(open(stale));
        app.client.tick();
        assert_eq!(app.client.snapshot_ref().active_chat, Some(other));
        assert_eq!(app.client.snapshot_ref().jump_target_message_id, None);
    }
    app.client.dispatch(open(TRACK));
    app.client.tick();
    let snap = app.client.snapshot_ref();
    assert_eq!(snap.active_chat, Some(CHAT));
    assert_eq!(snap.jump_target_message_id, Some(i64::from(TRACK)));
}

fn sample_photo(id: i64) -> enums::Photo {
    enums::Photo::Photo(Box::new(types::Photo {
        has_stickers: false,
        id,
        access_hash: id * 7,
        file_reference: vec![9, 8],
        date: 1_700_000_000,
        sizes: vec![enums::PhotoSize::PhotoCachedSize(Box::new(
            types::PhotoCachedSize {
                r#type: "s".into(),
                w: 32,
                h: 32,
                bytes: vec![0xff, 0xd8, 0xff, 0xd9],
            },
        ))],
        video_sizes: None,
        dc_id: 2,
    }))
}

pub(super) fn sample_user_full(
    id: i64,
    birthday: Option<types::Birthday>,
    personal_channel_id: Option<i64>,
    saved_music: Option<enums::Document>,
    personal_photo: Option<enums::Photo>,
    common_chats_count: i32,
) -> types::UserFull {
    types::UserFull {
        blocked: false,
        phone_calls_available: true,
        phone_calls_private: false,
        can_pin_message: true,
        has_scheduled: false,
        video_calls_available: true,
        voice_messages_forbidden: false,
        translations_disabled: false,
        stories_pinned_available: false,
        blocked_my_stories_from: false,
        wallpaper_overridden: false,
        contact_require_premium: false,
        read_dates_private: false,
        sponsored_enabled: false,
        can_view_revenue: false,
        bot_can_manage_emoji_status: false,
        display_gifts_button: false,
        noforwards_my_enabled: false,
        noforwards_peer_enabled: false,
        unofficial_security_risk: false,
        id,
        about: Some("Bio text".into()),
        settings: types::PeerSettings {
            report_spam: false,
            add_contact: false,
            block_contact: false,
            share_contact: false,
            need_contacts_exception: false,
            report_geo: false,
            autoarchived: false,
            invite_members: false,
            request_chat_broadcast: false,
            business_bot_paused: false,
            business_bot_can_reply: false,
            spam: false,
            geo_distance: None,
            request_chat_title: None,
            request_chat_date: None,
            business_bot_id: None,
            business_bot_manage_url: None,
            charge_paid_message_stars: None,
            registration_month: None,
            phone_country: None,
            name_change_date: None,
            photo_change_date: None,
            bot_inviter_id: None,
            bot_owner_id: None,
        },
        personal_photo,
        profile_photo: None,
        fallback_photo: Some(sample_photo(888)),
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
        bot_info: None,
        pinned_msg_id: None,
        common_chats_count,
        folder_id: None,
        ttl_period: None,
        theme: None,
        private_forward_name: None,
        bot_group_admin_rights: None,
        bot_broadcast_admin_rights: None,
        wallpaper: None,
        stories: None,
        business_work_hours: None,
        business_location: None,
        business_greeting_message: None,
        business_away_message: None,
        business_intro: None,
        birthday,
        personal_channel_id,
        personal_channel_message: personal_channel_id.map(|_| 1),
        stargifts_count: None,
        starref_program: None,
        bot_verification: None,
        send_paid_messages_stars: None,
        disallowed_gifts: None,
        stars_rating: None,
        stars_my_pending_rating: None,
        stars_my_pending_rating_date: None,
        main_tab: None,
        saved_music,
        note: None,
        bot_manager_id: None,
        wallet_card: None,
        share_theme: None,
        bot_profile_widget: None,
    }
}

fn sample_dialog(peer: enums::Peer) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer,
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
    }))
}

#[test]
fn extended_profile_views_user_details_paginates_common_chats_and_manages_contact_photos() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 401 });
    let common_cursors = Arc::new(Mutex::new(Vec::<i64>::new()));
    let photo_calls = Arc::new(Mutex::new(Vec::<(bool, bool, bool)>::new()));
    let common_srv = Arc::clone(&common_cursors);
    let photo_srv = Arc::clone(&photo_calls);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(alice_peer.clone())],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(401, 1001, "Alice", false, Some(3), Some(555))],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetFullUser::from_bytes(query).is_ok() {
            let full = sample_user_full(
                401,
                Some(types::Birthday {
                    day: 14,
                    month: 5,
                    year: Some(1995),
                }),
                Some(9001),
                Some(sample_audio_doc(77, "Synthwave", "Alice", 215)),
                None,
                3,
            );
            let resp = types::users::UserFull {
                full_user: full,
                chats: vec![sample_channel(
                    9001,
                    99001,
                    "Alice Notes",
                    Some("alice_notes"),
                    true,
                    false,
                )],
                users: vec![sample_user(401, 1001, "Alice", false, Some(3), Some(555))],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = GetCommonChats::from_bytes(query) {
            lock(&common_srv).push(req.max_id);
            let chats = if req.max_id == 0 {
                vec![
                    sample_channel(300, 3000, "Rust Dev", Some("rust_dev"), false, false),
                    sample_channel(200, 2000, "Cranpose Crew", None, false, false),
                ]
            } else {
                vec![sample_channel(100, 1000, "Arch Linux", None, false, false)]
            };
            let resp =
                enums::messages::Chats::Slice(types::messages::ChatsSlice { count: 3, chats });
            return Reply::Result(resp.to_bytes());
        }

        if GetSavedMusic::from_bytes(query).is_ok() {
            let resp = enums::users::SavedMusic::SavedMusic(types::users::SavedMusic {
                count: 2,
                documents: vec![
                    sample_audio_doc(77, "Synthwave", "Alice", 215),
                    sample_audio_doc(78, "Night Drive", "FM-84", 240),
                ],
            });
            return Reply::Result(resp.to_bytes());
        }

        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = UploadContactProfilePhoto::from_bytes(query) {
            lock(&photo_srv).push((req.save, req.suggest, req.file.is_some()));
            let resp = types::photos::Photo {
                photo: sample_photo(777),
                users: vec![sample_user(401, 1001, "Alice", false, Some(3), Some(555))],
            };
            return Reply::Result(resp.to_bytes());
        }

        Reply::Silence
    });

    let alice = ChatId::User(401);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));
    app.client.dispatch(ClientCommand::OpenChatInfo(alice));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| !i.loading && i.extended.birthday.is_some())
    }));

    // Verify all extended profile metadata decoded cleanly.
    {
        let info = app.client.snapshot_ref().chat_info.as_ref().unwrap();
        assert_eq!(
            info.extended
                .birthday
                .map(ProfileBirthday::format_label)
                .as_deref(),
            Some("May 14, 1995")
        );
        assert_eq!(
            info.extended
                .personal_channel
                .as_ref()
                .map(|c| c.title.as_str()),
            Some("Alice Notes")
        );
        assert_eq!(
            info.extended
                .pinned_music
                .as_ref()
                .map(|t| t.title.as_str()),
            Some("Synthwave")
        );
        assert_eq!(
            info.extended.name_color.as_ref().and_then(|c| c.color_id),
            Some(3)
        );
        assert_eq!(
            info.extended
                .profile_color
                .as_ref()
                .and_then(|c| c.color_id),
            Some(4)
        );
        assert_eq!(
            info.extended.emoji_status.as_ref().map(|s| s.document_id),
            Some(555)
        );
        assert!(info.extended.has_fallback_photo);
        assert!(!info.extended.has_personal_photo);
    }

    // Paginate Groups in Common (First -> 2 items, More with max_id 200 -> 3 items total).
    app.client.dispatch(ClientCommand::LoadCommonChats {
        chat: alice,
        page: CommonChatsPage::First,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.common_chats.len() == 2 && i.extended.common_chats_has_more)
    }));
    app.client.dispatch(ClientCommand::LoadCommonChats {
        chat: alice,
        page: CommonChatsPage::More,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref().chat_info.as_ref().is_some_and(|i| {
            i.extended.common_chats.len() == 3 && !i.extended.common_chats_has_more
        })
    }));
    assert_eq!(lock(&common_cursors).as_slice(), &[0, 200]);

    // Load full saved music list.
    app.client
        .dispatch(ClientCommand::LoadSavedMusic { chat: alice });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.saved_music.len() == 2)
    }));

    // Upload personal contact photo, suggest contact photo, and reset personal photo.
    app.client.dispatch(ClientCommand::SetContactProfilePhoto {
        user_id: 401,
        action: ContactPhotoAction::SavePersonal,
        file_name: Some("alice.jpg".into()),
        bytes: Some(vec![0xff, 0xd8, 0xff, 0xd9]),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.has_personal_photo && !i.extended.contact_photo_busy)
    }));

    app.client.dispatch(ClientCommand::SetContactProfilePhoto {
        user_id: 401,
        action: ContactPhotoAction::Suggest,
        file_name: Some("suggest.jpg".into()),
        bytes: Some(vec![0xff, 0xd8, 0xff, 0xd9]),
    });
    assert!(app.tick_until(|c| {
        lock(&photo_calls).len() == 2
            && !c
                .snapshot_ref()
                .chat_info
                .as_ref()
                .unwrap()
                .extended
                .contact_photo_busy
    }));

    app.client.dispatch(ClientCommand::SetContactProfilePhoto {
        user_id: 401,
        action: ContactPhotoAction::ResetPersonal,
        file_name: None,
        bytes: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| !i.extended.has_personal_photo && !i.extended.contact_photo_busy)
    }));

    assert_eq!(
        lock(&photo_calls).as_slice(),
        &[
            (true, false, true),  // SavePersonal with file
            (false, true, true),  // Suggest with file
            (true, false, false), // ResetPersonal without file
        ]
    );
}

#[test]
fn self_extended_profile_guards_unloaded_validates_birthday_links_channel_music_and_colors() {
    let channel_peer = enums::Peer::Channel(types::PeerChannel { channel_id: 8001 });
    let birthdays = Arc::new(Mutex::new(Vec::<Option<types::Birthday>>::new()));
    let channels = Arc::new(Mutex::new(Vec::<bool>::new()));
    let music_unsaved = Arc::new(Mutex::new(Vec::<i64>::new()));
    let colors = Arc::new(Mutex::new(Vec::<(bool, Option<i32>)>::new()));

    let bday_srv = Arc::clone(&birthdays);
    let ch_srv = Arc::clone(&channels);
    let music_srv = Arc::clone(&music_unsaved);
    let color_srv = Arc::clone(&colors);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(channel_peer.clone())],
                messages: vec![],
                chats: vec![sample_channel(
                    8001,
                    88001,
                    "My Dev Channel",
                    Some("my_dev_channel"),
                    true,
                    true,
                )],
                users: vec![],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetFullUser::from_bytes(query).is_ok() {
            let full = sample_user_full(
                1,
                None,
                None,
                Some(sample_audio_doc(91, "Track One", "Artist", 180)),
                None,
                0,
            );
            let resp = types::users::UserFull {
                full_user: full,
                chats: vec![],
                users: vec![sample_user(1, 0, "Self", true, None, None)],
            };
            return Reply::Result(resp.to_bytes());
        }

        if GetSavedMusic::from_bytes(query).is_ok() {
            let resp = enums::users::SavedMusic::SavedMusic(types::users::SavedMusic {
                count: 1,
                documents: vec![sample_audio_doc(91, "Track One", "Artist", 180)],
            });
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = UpdateBirthday::from_bytes(query) {
            lock(&bday_srv).push(req.birthday);
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = UpdatePersonalChannel::from_bytes(query) {
            lock(&ch_srv).push(!matches!(req.channel, enums::InputChannel::Empty(_)));
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = SaveMusic::from_bytes(query) {
            if let enums::InputDocument::InputDocument(doc) = req.id
                && req.unsave
            {
                lock(&music_srv).push(doc.id);
            }
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = UpdateColor::from_bytes(query) {
            let cid = match req.color {
                Some(enums::PeerColor::PeerColor(c)) => c.color,
                _ => None,
            };
            lock(&color_srv).push((req.for_profile, cid));
            return Reply::Result(true.to_bytes());
        }

        if UpdateEmojiStatus::from_bytes(query).is_ok() {
            return Reply::Error(400, "PREMIUM_ACCOUNT_REQUIRED".into());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    // 1. Unloaded guard blocks writes with 0 RPCs before LoadSelfExtendedProfile.
    app.client
        .dispatch(ClientCommand::UpdateBirthday(Some(ProfileBirthday {
            day: 14,
            month: 5,
            year: Some(1995),
        })));
    app.client.tick();
    assert!(lock(&birthdays).is_empty());
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .error
            .is_some()
    );

    // 2. Load extended profile -> populates eligible channels and saved music.
    app.client.dispatch(ClientCommand::LoadSelfExtendedProfile);
    assert!(app.tick_until(|c| c.snapshot_ref().self_extended_profile.loaded));
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .eligible_channels
            .len(),
        1
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .saved_music
            .len(),
        1
    );

    // 3. Invalid calendar birthday (Feb 30) fails locally with 0 RPCs.
    app.client
        .dispatch(ClientCommand::UpdateBirthday(Some(ProfileBirthday {
            day: 30,
            month: 2,
            year: Some(1995),
        })));
    app.client.tick();
    assert!(lock(&birthdays).is_empty());

    // 4. Valid birthday update and clear.
    app.client
        .dispatch(ClientCommand::UpdateBirthday(Some(ProfileBirthday {
            day: 14,
            month: 5,
            year: Some(1995),
        })));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .birthday
            .is_some()
    );

    app.client.dispatch(ClientCommand::UpdateBirthday(None));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .birthday
            .is_none()
    );
    assert_eq!(lock(&birthdays).len(), 2);

    // 5. Link and unlink personal channel.
    app.client
        .dispatch(ClientCommand::UpdatePersonalChannel(Some(8001)));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .personal_channel
            .as_ref()
            .map(|c| c.title.as_str()),
        Some("My Dev Channel")
    );
    app.client
        .dispatch(ClientCommand::UpdatePersonalChannel(None));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .personal_channel
            .is_none()
    );
    assert_eq!(lock(&channels).as_slice(), &[true, false]);

    // 6. Remove saved music track.
    app.client.dispatch(ClientCommand::UpdateSavedMusic {
        doc_id: 91,
        access_hash: 910,
        file_reference: vec![1, 2, 3],
        action: ProfileMusicAction::Unsave,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .saved_music
            .is_empty()
    );
    assert_eq!(lock(&music_unsaved).as_slice(), &[91]);

    // 7. Update accent color + honest non-paid handling of PREMIUM_ACCOUNT_REQUIRED on emoji status.
    app.client.dispatch(ClientCommand::UpdateAccountColor {
        target: PeerColorTarget::Name,
        color_id: Some(5),
        background_emoji_id: None,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
    assert_eq!(lock(&colors).as_slice(), &[(false, Some(5))]);

    app.client
        .dispatch(ClientCommand::UpdateAccountEmojiStatus {
            document_id: Some(999),
            until: None,
        });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Telegram Premium"))
    );
}

#[test]
fn contact_photo_guard_survives_profile_reopen_and_home_dc_migration() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 405 });
    let save_parts = Arc::new(Mutex::new(0usize));
    let save_parts_srv = Arc::clone(&save_parts);
    let upload_rpcs = Arc::new(Mutex::new(0usize));
    let upload_rpcs_srv = Arc::clone(&upload_rpcs);
    let migrate_once = Arc::new(Mutex::new(true));
    let migrate_srv = Arc::clone(&migrate_once);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(alice_peer.clone())],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(405, 4050, "Alice", false, None, None)],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetFullUser::from_bytes(query).is_ok() {
            let full = types::users::UserFull {
                full_user: sample_user_full(405, None, None, None, None, 0),
                chats: vec![],
                users: vec![sample_user(405, 4050, "Alice", false, None, None)],
            };
            return Reply::Result(full.to_bytes());
        }

        if GetCommonChats::from_bytes(query).is_ok() {
            let mut do_migrate = lock(&migrate_srv);
            if *do_migrate {
                *do_migrate = false;
                return Reply::Error(303, "USER_MIGRATE_3".into());
            }
            let resp = enums::messages::Chats::Slice(types::messages::ChatsSlice {
                count: 0,
                chats: vec![],
            });
            return Reply::Result(resp.to_bytes());
        }

        if SaveFilePart::from_bytes(query).is_ok() {
            // Hold the first upload in flight while we close & reopen the profile.
            *lock(&save_parts_srv) += 1;
            return Reply::Silence;
        }

        if UploadContactProfilePhoto::from_bytes(query).is_ok() {
            *lock(&upload_rpcs_srv) += 1;
            let resp = types::photos::Photo {
                photo: sample_photo(778),
                users: vec![sample_user(405, 4050, "Alice", false, None, None)],
            };
            return Reply::Result(resp.to_bytes());
        }

        Reply::Silence
    });

    let alice = ChatId::User(405);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));

    // 1. Open Alice's profile and start Suggest upload (part 0 stays unacked).
    app.client.dispatch(ClientCommand::OpenChatInfo(alice));
    assert!(app.tick_until(|c| c.snapshot_ref().chat_info.is_some()));
    app.client.dispatch(ClientCommand::SetContactProfilePhoto {
        user_id: 405,
        action: ContactPhotoAction::Suggest,
        file_name: Some("first.jpg".into()),
        bytes: Some(vec![0xff, 0xd8, 0xff, 0xd9]),
    });
    assert!(app.tick_until(|_| *lock(&save_parts) == 1));
    assert!(
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.contact_photo_busy)
    );

    // 2. Close and reopen Alice's profile while upload is still queued in MediaQueue.
    app.client.dispatch(ClientCommand::CloseChatInfo);
    app.client.tick();
    assert!(app.client.snapshot_ref().chat_info.is_none());

    app.client.dispatch(ClientCommand::OpenChatInfo(alice));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.contact_photo_busy),
        "reopened profile must preserve contact_photo_busy while upload is queued"
    );

    // 3. Second Suggest while first upload is still queued in MediaQueue MUST be ignored.
    app.client.dispatch(ClientCommand::SetContactProfilePhoto {
        user_id: 405,
        action: ContactPhotoAction::Suggest,
        file_name: Some("duplicate.jpg".into()),
        bytes: Some(vec![0xff, 0xd8, 0x01, 0xd9]),
    });
    for _ in 0..10 {
        app.client.tick();
    }
    assert_eq!(
        *lock(&save_parts),
        1,
        "duplicate suggest queued a second upload part"
    );

    // 4. Trigger home DC migration via USER_MIGRATE_3 on GetCommonChats:
    //    - common_chats_loading resets to false via extended_profile::on_disconnect
    //    - contact_photo_busy remains true because the queued upload survives reset_uploads()
    //    - a follow-up Suggest after migration is still rejected!
    app.client.dispatch(ClientCommand::LoadCommonChats {
        chat: alice,
        page: CommonChatsPage::First,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| !i.extended.common_chats_loading)
            && c.snapshot_ref().active_dc_id == 3
    }));
    assert!(
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.contact_photo_busy),
        "queued contact photo upload remains guarded across home DC migration"
    );

    app.client.dispatch(ClientCommand::SetContactProfilePhoto {
        user_id: 405,
        action: ContactPhotoAction::Suggest,
        file_name: Some("third.jpg".into()),
        bytes: Some(vec![0xff, 0xd8, 0x02, 0xd9]),
    });
    for _ in 0..5 {
        app.client.tick();
    }
    assert_eq!(*lock(&upload_rpcs), 0);

    // 5. Final RPC phase: drop the first harness and verify that when SaveFilePart finishes
    //    and UploadContactProfilePhoto is in flight, closing/reopening the profile STILL
    //    guards user 405 via active_contact_photo_users and rejects a second Suggest.
    drop(app);
    let final_parts = Arc::new(Mutex::new(0usize));
    let final_rpcs = Arc::new(Mutex::new(0usize));
    let final_parts_srv = Arc::clone(&final_parts);
    let final_rpcs_srv = Arc::clone(&final_rpcs);
    let alice_peer2 = enums::Peer::User(types::PeerUser { user_id: 405 });
    let mut app2 = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![sample_dialog(alice_peer2.clone())],
                    messages: vec![],
                    chats: vec![],
                    users: vec![sample_user(405, 4050, "Alice", false, None, None)],
                    topics: None,
                }))
                .to_bytes(),
            );
        }
        if GetFullUser::from_bytes(query).is_ok() {
            return Reply::Result(
                types::users::UserFull {
                    full_user: sample_user_full(405, None, None, None, None, 0),
                    chats: vec![],
                    users: vec![sample_user(405, 4050, "Alice", false, None, None)],
                }
                .to_bytes(),
            );
        }
        if SaveFilePart::from_bytes(query).is_ok() {
            *lock(&final_parts_srv) += 1;
            return Reply::Result(true.to_bytes());
        }
        if UploadContactProfilePhoto::from_bytes(query).is_ok() {
            *lock(&final_rpcs_srv) += 1;
            // Hold the final RPC in flight.
            return Reply::Silence;
        }
        Reply::Silence
    });
    assert!(app2.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));
    app2.client.dispatch(ClientCommand::OpenChatInfo(alice));
    assert!(app2.tick_until(|c| c.snapshot_ref().chat_info.is_some()));
    app2.client.dispatch(ClientCommand::SetContactProfilePhoto {
        user_id: 405,
        action: ContactPhotoAction::Suggest,
        file_name: Some("final_rpc.jpg".into()),
        bytes: Some(vec![0xff, 0xd8, 0xff, 0xd9]),
    });
    assert!(app2.tick_until(|_| *lock(&final_rpcs) == 1));
    app2.client.dispatch(ClientCommand::CloseChatInfo);
    app2.client.tick();
    app2.client.dispatch(ClientCommand::OpenChatInfo(alice));
    app2.client.tick();
    assert!(
        app2.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.contact_photo_busy),
        "reopened profile must preserve contact_photo_busy while final RPC is in flight"
    );
    app2.client.dispatch(ClientCommand::SetContactProfilePhoto {
        user_id: 405,
        action: ContactPhotoAction::Suggest,
        file_name: Some("dup_during_rpc.jpg".into()),
        bytes: Some(vec![0xff, 0xd8, 0x05, 0xd9]),
    });
    for _ in 0..10 {
        app2.client.tick();
    }
    assert_eq!(*lock(&final_parts), 1);
    assert_eq!(*lock(&final_rpcs), 1);
}

fn status_profile() -> Reply {
    let id = super::support::ACCOUNT;
    Reply::Result(
        types::users::UserFull {
            full_user: sample_user_full(id, None, None, None, None, 0),
            chats: vec![],
            users: vec![sample_user(id, 0, "Self", true, None, None)],
        }
        .to_bytes(),
    )
}

fn status_list(ids: &[i64]) -> Vec<u8> {
    let statuses = ids
        .iter()
        .map(|&document_id| {
            enums::EmojiStatus::EmojiStatus(types::EmojiStatus {
                document_id,
                until: None,
            })
        })
        .collect();
    types::account::EmojiStatuses { hash: 7, statuses }.to_bytes()
}

#[test]
fn emoji_status_picker_uses_telegram_order_and_only_saves_a_future_expiry() {
    use crangram_client::{EmojiStatusList, StatusChoices};
    use crangram_tl::api::functions::{
        account::GetDefaultEmojiStatuses, messages::GetCustomEmojiDocuments,
    };
    let expires = i32::try_from(crangram_client::schedule_now() + 3600).expect("future timestamp");
    let updates = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&updates);
    let mut app = SignedIn::new(move |query| {
        if GetFullUser::from_bytes(query).is_ok() {
            return status_profile();
        }
        if GetDefaultEmojiStatuses::from_bytes(query).is_ok() {
            return Reply::Result(status_list(&[911, 0, 812, 911]));
        }
        if let Ok(request) = GetCustomEmojiDocuments::from_bytes(query) {
            assert_eq!(request.document_id, [911, 812]);
            return Reply::Result(
                vec![
                    super::effects_dice_emoji::custom_emoji_doc(812, "🌊"),
                    super::effects_dice_emoji::custom_emoji_doc(911, "🌙"),
                ]
                .to_bytes(),
            );
        }
        if let Ok(req) = UpdateEmojiStatus::from_bytes(query) {
            lock(&sent).push(req.emoji_status);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadSelfExtendedProfile);
    assert!(app.tick_until(|c| c.snapshot_ref().self_extended_profile.loaded));
    app.client
        .dispatch(ClientCommand::LoadEmojiStatuses(EmojiStatusList::Suggested));
    assert!(app.tick_until(|c|matches!(&c.snapshot_ref().self_extended_profile.status_choices,StatusChoices::Ready(_,entries) if entries.iter().all(|item|!item.alt.is_empty()))));
    let StatusChoices::Ready(EmojiStatusList::Suggested, choices) = &app
        .client
        .snapshot_ref()
        .self_extended_profile
        .status_choices
    else {
        panic!("expected status choices")
    };
    assert_eq!(
        choices
            .iter()
            .map(|item| (item.document_id, item.alt.as_str()))
            .collect::<Vec<_>>(),
        [(911, "🌙"), (812, "🌊")]
    );
    for (document_id, until) in [(Some(0), None), (Some(911), Some(1)), (None, Some(expires))] {
        app.client
            .dispatch(ClientCommand::UpdateAccountEmojiStatus { document_id, until });
        app.client.tick();
        assert!(
            app.client
                .snapshot_ref()
                .self_extended_profile
                .error
                .is_some()
        );
    }
    assert!(lock(&updates).is_empty());
    let until = Some(expires);
    app.client
        .dispatch(ClientCommand::UpdateAccountEmojiStatus {
            document_id: Some(911),
            until,
        });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .self_extended_profile
            .emoji_status
            .as_ref()
            .is_some_and(|s| s.document_id == 911 && s.until == until)
    }));
    app.client
        .dispatch(ClientCommand::UpdateAccountEmojiStatus {
            document_id: None,
            until: None,
        });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .self_extended_profile
            .emoji_status
            .is_none()
    }));
    assert!(
        matches!(lock(&updates).as_slice(),[enums::EmojiStatus::EmojiStatus(item), enums::EmojiStatus::Empty(_)] if item.document_id==911 && item.until==until)
    );
}

#[test]
fn recently_used_statuses_ignore_stale_results_and_accept_remote_profile_changes() {
    use crangram_client::{EmojiStatusList, StatusChoices};
    use crangram_tl::api::functions::{
        account::{GetDefaultEmojiStatuses, GetRecentEmojiStatuses},
        messages::SetTyping,
    };
    let held = Arc::new(Mutex::new(false));
    let sent = Arc::clone(&held);
    let mut requests = 0;
    let mut app = SignedIn::new(move |data| {
        if GetFullUser::from_bytes(data).is_ok() {
            return status_profile();
        }
        if GetDefaultEmojiStatuses::from_bytes(data).is_ok() {
            assert!(!*lock(&sent));
            *lock(&sent) = true;
            return Reply::Hold;
        }
        if GetRecentEmojiStatuses::from_bytes(data).is_ok() {
            requests += 1;
            return match requests {
                1 => Reply::Error(400, "METHOD_INVALID".into()),
                2 => Reply::Result(status_list(&[])),
                _ => Reply::Disconnect,
            };
        }
        if SetTyping::from_bytes(data).is_ok() {
            *lock(&sent) = false;
            return Reply::FlushOldestHeldResult(status_list(&[424]));
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadSelfExtendedProfile);
    assert!(app.tick_until(|c| c.snapshot_ref().self_extended_profile.loaded));
    for _ in 0..2 {
        app.client
            .dispatch(ClientCommand::LoadEmojiStatuses(EmojiStatusList::Suggested));
    }
    assert!(app.tick_until(|_| *lock(&held)));
    app.client
        .dispatch(ClientCommand::LoadEmojiStatuses(EmojiStatusList::Recent));
    assert!(
        app.tick_until(|c| c.snapshot_ref().self_extended_profile.status_choices
            == StatusChoices::Failed(EmojiStatusList::Recent))
    );
    app.client
        .dispatch(ClientCommand::LoadEmojiStatuses(EmojiStatusList::Recent));
    assert!(app.tick_until(|c|matches!(&c.snapshot_ref().self_extended_profile.status_choices,StatusChoices::Ready(EmojiStatusList::Recent,choices) if choices.is_empty())));
    app.client
        .dispatch(ClientCommand::SendTyping(super::support::CHAT));
    assert!(app.tick_until(|_| !*lock(&held)));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .status_choices,
        StatusChoices::Ready(EmojiStatusList::Recent, vec![])
    );
    for (emoji_status, expected) in [
        (
            enums::EmojiStatus::EmojiStatus(types::EmojiStatus {
                document_id: 365,
                until: None,
            }),
            Some(365),
        ),
        (enums::EmojiStatus::Empty(types::EmojiStatusEmpty), None),
    ] {
        app.deliver(
            types::UpdateShort {
                date: 0,
                update: enums::Update::UserEmojiStatus(types::UpdateUserEmojiStatus {
                    user_id: super::support::ACCOUNT,
                    emoji_status,
                }),
            }
            .to_bytes(),
        );
        assert_eq!(
            app.client
                .snapshot_ref()
                .self_extended_profile
                .emoji_status
                .as_ref()
                .map(|status| status.document_id),
            expected
        );
    }
    app.client
        .dispatch(ClientCommand::LoadEmojiStatuses(EmojiStatusList::Recent));
    assert!(
        app.tick_until(|c| c.snapshot_ref().self_extended_profile.status_choices
            == StatusChoices::Failed(EmojiStatusList::Recent))
    );
}

fn business_contact(
    lat: f64,
    hours: &[(i32, i32)],
    address: &str,
) -> crangram_client::BusinessProfile {
    let id = 401;
    let mut full = sample_user_full(id, None, None, None, None, 0);
    full.business_location = Some(types::BusinessLocation {
        address: address.to_owned(),
        geo_point: Some(enums::GeoPoint::GeoPoint(Box::new(types::GeoPoint {
            lat,
            long: 21.234567,
            access_hash: 0,
            accuracy_radius: None,
        }))),
    });
    full.business_work_hours = Some(types::BusinessWorkHours {
        open_now: true,
        timezone_id: "Europe/Belgrade".into(),
        weekly_open: hours
            .iter()
            .map(|&(start_minute, end_minute)| types::BusinessWeeklyOpen {
                start_minute,
                end_minute,
            })
            .collect(),
    });
    let reply = types::users::UserFull {
        full_user: full,
        chats: vec![],
        users: vec![sample_user(id, 1001, "Business", false, None, None)],
    }
    .to_bytes();
    let mut zone_calls = 0;
    let mut app = SignedIn::new(move |query| {
        if crangram_tl::api::functions::help::GetTimezonesList::from_bytes(query).is_ok() {
            zone_calls += 1;
            match zone_calls {
                1 => {
                    return Reply::Result(
                        types::help::TimezonesList {
                            hash: 1,
                            timezones: vec![],
                        }
                        .to_bytes(),
                    );
                }
                2 => {
                    return Reply::Result(
                        types::help::TimezonesList {
                            hash: 2,
                            timezones: vec![types::Timezone {
                                id: "Europe/Belgrade".into(),
                                name: "Belgrade".into(),
                                utc_offset: 3600,
                            }],
                        }
                        .to_bytes(),
                    );
                }
                _ => panic!("duplicate time zone request"),
            }
        }
        if let Ok(request) = GetDialogs::from_bytes(query)
            && request.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![sample_dialog(enums::Peer::User(types::PeerUser {
                        user_id: id,
                    }))],
                    messages: vec![],
                    chats: vec![],
                    users: vec![sample_user(id, 1001, "Business", false, None, None)],
                    topics: None,
                }))
                .to_bytes(),
            );
        }
        if GetFullUser::from_bytes(query).is_ok() {
            return Reply::Result(reply.clone());
        }
        Reply::Silence
    });
    let chat = ChatId::User(id);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChatInfo(chat));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|info| !info.loading && info.title == "Business")
    }));
    if app
        .client
        .snapshot_ref()
        .chat_info
        .as_ref()
        .is_some_and(|info| info.extended.business.hours.is_some())
    {
        use crangram_client::BusinessZone;
        for zone in [BusinessZone::Unavailable, BusinessZone::Offset(3600)] {
            app.client
                .dispatch(ClientCommand::LoadBusinessZone(ChatId::User(999)));
            app.client.dispatch(ClientCommand::LoadBusinessZone(chat));
            app.client.dispatch(ClientCommand::LoadBusinessZone(chat));
            assert!(app.tick_until(|c| {
                c.snapshot_ref()
                    .chat_info
                    .as_ref()
                    .and_then(|info| info.extended.business.hours.as_ref())
                    .is_some_and(|schedule| schedule.zone == zone)
            }));
        }
    }
    app.client
        .snapshot()
        .chat_info
        .expect("loaded business")
        .extended
        .business
}

#[test]
fn business_hours_preserve_breaks_and_join_sunday_periods_across_midnight() {
    use crangram_client::OpeningInterval;
    let business = business_contact(
        45.123456,
        &[
            (660, 1080),
            (540, 720),
            (9900, 10320),
            (180, 270),
            (1440, 2880),
            (0, 45),
            (1080, 1090),
            (125, 125),
            (-50, 900),
            (3600, 19000),
        ],
        "  Market Square  ",
    );
    assert_eq!(business.address.as_deref(), Some("Market Square"));
    assert_eq!(
        business.location.expect("public pin").degrees(),
        (45.123456, 21.234567)
    );
    let hours = business.hours.expect("published schedule");
    assert_eq!(hours.timezone, "Europe/Belgrade");
    assert!(hours.open_at_load);
    assert_eq!(
        hours.days[0],
        [
            OpeningInterval { start: 0, end: 270 },
            OpeningInterval {
                start: 540,
                end: 1090
            }
        ]
    );
    assert_eq!(
        hours.days[1],
        [OpeningInterval {
            start: 0,
            end: 1440
        }]
    );
    assert_eq!(
        hours.days[6],
        [OpeningInterval {
            start: 1260,
            end: 1440
        }]
    );
    assert!(hours.days[2..6].iter().all(Vec::is_empty));
    let shifted = hours.in_offset(-1800).expect("90 minutes earlier");
    assert_eq!(
        shifted[6],
        [OpeningInterval {
            start: 1170,
            end: 1440
        }]
    );
    assert_eq!(
        shifted[0],
        [
            OpeningInterval { start: 0, end: 180 },
            OpeningInterval {
                start: 450,
                end: 1000
            },
            OpeningInterval {
                start: 1350,
                end: 1440
            }
        ]
    );
    let later = hours.in_offset(5 * 3600 + 1800).expect("east");
    assert!(later[6].is_empty());
    assert_eq!(
        later[0][0],
        OpeningInterval {
            start: 90,
            end: 540
        }
    );
}

#[test]
fn invalid_business_coordinates_or_intervals_never_create_a_map_pin_or_opening_hours() {
    let profile = business_contact(91.0, &[(800, 400)], "Market Square");
    assert!(profile.location.is_none() && profile.hours.is_none());
    assert_eq!(profile.address.as_deref(), Some("Market Square"));
    assert!(business_contact(f64::NAN, &[], "  ").is_empty());
}

mod bot_chat;
mod business_address;
mod business_hours;
mod gifts;
mod peer;

#[test]
fn a_collectible_status_uses_the_gift_id_and_current_permissions() {
    use crangram_client::{EmojiStatusList, StatusChoices};
    use crangram_tl::api::functions::account::GetCollectibleEmojiStatuses;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&calls);
    let mut app = SignedIn::new(move |body| {
        if GetFullUser::from_bytes(body).is_ok() {
            return status_profile();
        }
        if GetCollectibleEmojiStatuses::from_bytes(body).is_ok() {
            let statuses = [51, 52, 0, 52]
                .into_iter()
                .map(|id| {
                    enums::EmojiStatus::Collectible(Box::new(types::EmojiStatusCollectible {
                        collectible_id: id,
                        document_id: 911,
                        title: "Duck".into(),
                        slug: format!("Duck-{id}"),
                        pattern_document_id: 912,
                        center_color: 0,
                        edge_color: 0,
                        pattern_color: 0,
                        text_color: 0,
                        until: None,
                    }))
                })
                .collect();
            return Reply::Result(types::account::EmojiStatuses { hash: 4, statuses }.to_bytes());
        }
        if let Ok(req) = UpdateEmojiStatus::from_bytes(body) {
            let enums::EmojiStatus::InputEmojiStatusCollectible(status) = req.emoji_status else {
                panic!("expected an input collectible")
            };
            lock(&sent).push((status.collectible_id, status.until));
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadSelfExtendedProfile);
    assert!(app.tick_until(|c| c.snapshot_ref().self_extended_profile.loaded));
    let load = |app: &mut SignedIn| {
        app.client.dispatch(ClientCommand::LoadEmojiStatuses(
            EmojiStatusList::Collectibles,
        ));
        app.client.tick();
        assert!(app.tick_until(|c| matches!(
            c.snapshot_ref().self_extended_profile.status_choices,
            StatusChoices::Collectibles(_)
        )));
        let StatusChoices::Collectibles(items) = &app
            .client
            .snapshot_ref()
            .self_extended_profile
            .status_choices
        else {
            panic!("expected collectibles");
        };
        assert_eq!(items.iter().map(|v| v.id).collect::<Vec<_>>(), [51, 52]);
        assert_eq!(items[1].slug, "Duck-52");
        items[1].revision
    };
    let old = load(&mut app);
    let revision = load(&mut app);
    assert_ne!(old, revision);
    let end = i32::try_from(crangram_client::schedule_now() + 3600).expect("expiry");
    for (id, revision, until) in [
        (52, old, None),
        (911, revision, None),
        (52, revision, Some(1)),
    ] {
        app.client.dispatch(ClientCommand::SetCollectibleStatus {
            id,
            revision,
            until,
        });
        app.client.tick();
    }
    assert!(lock(&calls).is_empty());
    app.client.dispatch(ClientCommand::SetCollectibleStatus {
        id: 52,
        revision,
        until: Some(end),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .self_extended_profile
            .emoji_status
            .as_ref()
            .is_some_and(|s| {
                s.document_id == 911
                    && s.collectible_title.as_deref() == Some("Duck")
                    && s.until == Some(end)
            })
    }));
    assert_eq!(*lock(&calls), [(52, Some(end))]);
}
