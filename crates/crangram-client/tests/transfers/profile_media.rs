//! Account username CRUD/reorder/toggle and profile photo/video history/upload/delete (`D06`)
//! exercised through public `TelegramClient` commands.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ClientCommand, ProfilePhotoVisibility, ProfileUsernameCheckState, normalize_username_for_check,
    normalize_username_for_update,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            account::{CheckUsername, ReorderUsernames, ToggleUsername, UpdateUsername},
            messages::GetDialogs,
            photos::{DeletePhotos, GetUserPhotos, UpdateProfilePhoto, UploadProfilePhoto},
            upload::SaveFilePart,
        },
        types,
    },
};

use super::support::{ACCOUNT, Reply, SignedIn, blobs::lock};

fn self_user(
    username: Option<&str>,
    usernames: Vec<(&str, bool, bool)>,
    photo_id: Option<i64>,
) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: true,
        contact: false,
        mutual_contact: false,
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
        id: 5,
        access_hash: Some(500),
        first_name: Some("Self".into()),
        last_name: None,
        username: username.map(str::to_owned),
        phone: None,
        photo: photo_id.map(|pid| {
            enums::UserProfilePhoto::UserProfilePhoto(types::UserProfilePhoto {
                has_video: false,
                personal: false,
                photo_id: pid,
                stripped_thumb: None,
                dc_id: 2,
            })
        }),
        status: None,
        bot_info_version: None,
        restriction_reason: None,
        bot_inline_placeholder: None,
        lang_code: None,
        emoji_status: None,
        usernames: (!usernames.is_empty()).then(|| {
            usernames
                .into_iter()
                .map(|(name, editable, active)| types::Username {
                    editable,
                    active,
                    deletable: false,
                    expired: false,
                    username: name.to_owned(),
                })
                .collect()
        }),
        stories_max_id: None,
        color: None,
        profile_color: None,
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

fn sample_photo(id: i64, access_hash: i64, is_video: bool) -> enums::Photo {
    enums::Photo::Photo(Box::new(types::Photo {
        has_stickers: false,
        id,
        access_hash,
        file_reference: vec![1, 2, 3, (id & 0xff) as u8],
        date: 1_700_000_000 + (id as i32),
        sizes: vec![enums::PhotoSize::PhotoCachedSize(Box::new(
            types::PhotoCachedSize {
                r#type: "s".into(),
                w: 160,
                h: 160,
                bytes: vec![0xff, 0xd8, 0xff, 0xd9],
            },
        ))],
        video_sizes: is_video.then(|| {
            vec![enums::VideoSize::VideoSize(Box::new(types::VideoSize {
                r#type: "u".into(),
                w: 640,
                h: 640,
                size: 4096,
                video_start_ts: Some(0.5),
            }))]
        }),
        dc_id: 2,
    }))
}

#[test]
fn account_usernames_check_sequence_update_toggle_and_reorder() {
    // Pure validation edge cases.
    assert!(normalize_username_for_check("ab").is_err());
    assert!(normalize_username_for_check("1starts_digit").is_err());
    assert!(normalize_username_for_check("bad__double").is_err());
    assert!(normalize_username_for_check("trailing_").is_err());
    assert_eq!(
        normalize_username_for_check("@valid_name1"),
        Ok("valid_name1".into())
    );
    assert_eq!(normalize_username_for_update("   "), Ok(String::new()));

    let check_calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let update_calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let toggle_calls = Arc::new(Mutex::new(Vec::<(String, bool)>::new()));
    let reorder_calls = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let decline_toggle_once = Arc::new(Mutex::new(true));

    let check_srv = Arc::clone(&check_calls);
    let update_srv = Arc::clone(&update_calls);
    let toggle_srv = Arc::clone(&toggle_calls);
    let reorder_srv = Arc::clone(&reorder_calls);
    let dec_srv = Arc::clone(&decline_toggle_once);

    let mut app = SignedIn::new(move |query| {
        if GetDialogs::from_bytes(query).is_ok() {
            let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![],
                messages: vec![],
                chats: vec![],
                users: vec![self_user(
                    Some("alpha_dev"),
                    vec![("alpha_dev", true, true), ("collectible_one", false, true)],
                    Some(901),
                )],
                topics: None,
            }));
            return Reply::Result(empty.to_bytes());
        }

        if let Ok(req) = CheckUsername::from_bytes(query) {
            lock(&check_srv).push(req.username.clone());
            if req.username == "stale_name" {
                return Reply::Error(400, "USERNAME_OCCUPIED".into());
            }
            if req.username == "pending_fresh" {
                return Reply::Silence;
            }
            return Reply::Result((req.username == "fresh_handle").to_bytes());
        }

        if let Ok(req) = UpdateUsername::from_bytes(query) {
            lock(&update_srv).push(req.username.clone());
            let next_list = if req.username.is_empty() {
                vec![("collectible_one", false, true)]
            } else {
                vec![
                    (req.username.as_str(), true, true),
                    ("collectible_one", false, true),
                ]
            };
            let user = self_user(
                (!req.username.is_empty()).then_some(req.username.as_str()),
                next_list,
                Some(901),
            );
            return Reply::Result(user.to_bytes());
        }

        if let Ok(req) = ToggleUsername::from_bytes(query) {
            lock(&toggle_srv).push((req.username.clone(), req.active));
            let mut dec = lock(&dec_srv);
            if *dec {
                *dec = false;
                return Reply::Result(false.to_bytes());
            }
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = ReorderUsernames::from_bytes(query) {
            lock(&reorder_srv).push(req.order);
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().profile.is_some()));

    // 1. Invalid username rejected locally with 0 RPCs.
    app.client
        .dispatch(ClientCommand::CheckAccountUsername("no".into()));
    app.client.tick();
    assert!(lock(&check_calls).is_empty());
    assert!(matches!(
        app.client.snapshot_ref().profile_media.username_check,
        ProfileUsernameCheckState::Unavailable { .. }
    ));

    // 2. Monotonic sequence isolation: stale error for "stale_name" must NOT clobber newer "pending_fresh".
    app.client
        .dispatch(ClientCommand::CheckAccountUsername("stale_name".into()));
    app.client
        .dispatch(ClientCommand::CheckAccountUsername("pending_fresh".into()));
    for _ in 0..8 {
        app.client.tick();
    }
    assert_eq!(
        app.client.snapshot_ref().profile_media.username_check,
        ProfileUsernameCheckState::Checking {
            username: "pending_fresh".into()
        }
    );

    // Valid check resolves Available.
    app.client
        .dispatch(ClientCommand::CheckAccountUsername("@fresh_handle".into()));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().profile_media.username_check
            == ProfileUsernameCheckState::Available {
                username: "fresh_handle".into(),
            }
    }));

    // 3. Update primary username + busy guard rejects overlapping call.
    app.client
        .dispatch(ClientCommand::UpdateAccountUsername("@fresh_handle".into()));
    app.client.dispatch(ClientCommand::UpdateAccountUsername(
        "@blocked_second".into(),
    ));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.username_busy));
    assert_eq!(lock(&update_calls).as_slice(), &["fresh_handle".to_owned()]);
    assert_eq!(
        app.client
            .snapshot_ref()
            .profile
            .as_ref()
            .and_then(|p| p.username.as_deref()),
        Some("fresh_handle")
    );
    assert_eq!(app.client.snapshot_ref().profile_media.usernames.len(), 2);

    // 4. Toggle public username: declined boolFalse keeps active=true; confirmed boolTrue flips to false.
    app.client.dispatch(ClientCommand::TogglePublicUsername {
        username: "collectible_one".into(),
        active: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.username_busy));
    assert!(
        app.client
            .snapshot_ref()
            .profile_media
            .usernames
            .iter()
            .find(|u| u.username == "collectible_one")
            .unwrap()
            .active
    );

    app.client.dispatch(ClientCommand::TogglePublicUsername {
        username: "collectible_one".into(),
        active: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.username_busy));
    assert!(
        !app.client
            .snapshot_ref()
            .profile_media
            .usernames
            .iter()
            .find(|u| u.username == "collectible_one")
            .unwrap()
            .active
    );

    // 5. Reorder public usernames persists server-confirmed order.
    app.client
        .dispatch(ClientCommand::ReorderPublicUsernames(vec![
            "collectible_one".into(),
            "fresh_handle".into(),
        ]));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.username_busy));
    let names: Vec<String> = app
        .client
        .snapshot_ref()
        .profile_media
        .usernames
        .iter()
        .map(|u| u.username.clone())
        .collect();
    assert_eq!(names, vec!["collectible_one", "fresh_handle"]);

    // 6. Empty string clears primary editable username.
    app.client
        .dispatch(ClientCommand::UpdateAccountUsername(String::new()));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.username_busy));
    assert_eq!(lock(&update_calls).last().map(String::as_str), Some(""));
}

#[test]
fn profile_photo_history_pagination_upload_video_fallback_set_active_and_delete() {
    let uploads = Arc::new(Mutex::new(Vec::<(bool, bool, bool, Option<f64>)>::new()));
    let updates = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let deletes = Arc::new(Mutex::new(Vec::<Vec<i64>>::new()));
    let empty_delete_once = Arc::new(Mutex::new(true));

    let up_srv = Arc::clone(&uploads);
    let upd_srv = Arc::clone(&updates);
    let del_srv = Arc::clone(&deletes);
    let empty_del_srv = Arc::clone(&empty_delete_once);

    let mut app = SignedIn::new(move |query| {
        if GetDialogs::from_bytes(query).is_ok() {
            let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![],
                messages: vec![],
                chats: vec![],
                users: vec![self_user(Some("photo_user"), vec![], Some(901))],
                topics: None,
            }));
            return Reply::Result(empty.to_bytes());
        }

        if let Ok(req) = crangram_tl::api::functions::users::GetFullUser::from_bytes(query)
            && matches!(req.id, enums::InputUser::Self_(_))
        {
            let mut full =
                super::extended_profile::sample_user_full(ACCOUNT, None, None, None, None, 0);
            full.fallback_photo = Some(sample_photo(900, 100, false));
            return Reply::Result(
                types::users::UserFull {
                    full_user: full,
                    users: vec![],
                    chats: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetUserPhotos::from_bytes(query) {
            let page = if req.offset == 0 {
                enums::photos::Photos::Slice(types::photos::PhotosSlice {
                    count: 2,
                    photos: vec![sample_photo(901, 111, false)],
                    users: vec![self_user(Some("photo_user"), vec![], Some(901))],
                })
            } else {
                enums::photos::Photos::Slice(types::photos::PhotosSlice {
                    count: 2,
                    photos: vec![sample_photo(902, 222, true)],
                    users: vec![],
                })
            };
            return Reply::Result(page.to_bytes());
        }

        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = UploadProfilePhoto::from_bytes(query) {
            lock(&up_srv).push((
                req.fallback,
                req.file.is_some(),
                req.video.is_some(),
                req.video_start_ts,
            ));
            let new_id = if req.video.is_some() { 904 } else { 903 };
            let resp = types::photos::Photo {
                photo: sample_photo(new_id, 444, req.video.is_some()),
                users: vec![self_user(
                    Some("photo_user"),
                    vec![],
                    if req.fallback {
                        Some(903)
                    } else {
                        Some(new_id)
                    },
                )],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = UpdateProfilePhoto::from_bytes(query) {
            let pid = match req.id {
                enums::InputPhoto::InputPhoto(p) => p.id,
                enums::InputPhoto::Empty(_) => 0,
            };
            lock(&upd_srv).push((pid, req.fallback));
            let resp = types::photos::Photo {
                photo: sample_photo(pid, 222, pid == 902),
                users: vec![self_user(
                    Some("photo_user"),
                    vec![],
                    if req.fallback { Some(902) } else { Some(pid) },
                )],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = DeletePhotos::from_bytes(query) {
            let ids: Vec<i64> = req
                .id
                .iter()
                .filter_map(|p| match p {
                    enums::InputPhoto::InputPhoto(ip) => Some(ip.id),
                    enums::InputPhoto::Empty(_) => None,
                })
                .collect();
            lock(&del_srv).push(ids.clone());
            let mut empty = lock(&empty_del_srv);
            if *empty {
                *empty = false;
                return Reply::Result(Vec::<i64>::new().to_bytes());
            }
            return Reply::Result(ids.to_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().profile.is_some()));

    // 1. Load initial page -> 1 photo loaded, has_more = true.
    app.client
        .dispatch(ClientCommand::LoadProfilePhotos { load_more: false });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let state = &c.snapshot_ref().profile_media;
        state.photos_loaded && state.public_photo.entry().is_some_and(|p| p.id == 900)
    }));
    {
        let pm = &app.client.snapshot_ref().profile_media;
        assert_eq!(pm.photos.len(), 1);
        assert_eq!(pm.photos[0].id, 901);
        assert!(pm.photos[0].is_active);
        assert!(!pm.photos[0].is_video);
        assert!(pm.photos[0].thumb_bytes.is_some());
        assert!(pm.photos_has_more);
    }

    // Load page 2 -> 2 photos total (second is profile video), has_more = false.
    app.client
        .dispatch(ClientCommand::LoadProfilePhotos { load_more: true });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().profile_media.photos.len() == 2));
    {
        let pm = &app.client.snapshot_ref().profile_media;
        assert!(!pm.photos_has_more);
        assert_eq!(pm.photos[1].id, 902);
        assert!(pm.photos[1].is_video);
    }

    // 2. Empty bytes rejected locally with 0 RPCs.
    app.client.dispatch(ClientCommand::UploadProfileMedia {
        file_name: "empty.jpg".into(),
        mime_type: "image/jpeg".into(),
        bytes: vec![],
        visibility: ProfilePhotoVisibility::Main,
        video_start_ts: None,
    });
    app.client.tick();
    assert!(lock(&uploads).is_empty());
    assert!(app.client.snapshot_ref().profile_media.error.is_some());

    // 3. Upload Main profile photo through MTProto chunked upload -> photos.uploadProfilePhoto(file=Some, fallback=false).
    app.client.dispatch(ClientCommand::UploadProfileMedia {
        file_name: "avatar.jpg".into(),
        mime_type: "image/jpeg".into(),
        bytes: vec![0xff, 0xd8, 0x01, 0x02, 0xff, 0xd9],
        visibility: ProfilePhotoVisibility::Main,
        video_start_ts: None,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        !c.snapshot_ref().profile_media.photo_busy
            && c.snapshot_ref()
                .profile_media
                .photos
                .iter()
                .any(|p| p.id == 903)
    }));
    assert_eq!(lock(&uploads)[0], (false, true, false, None));

    // A selected frame must be inside the video. Invalid times cannot start an upload.
    let clip = super::media_editor::synthetic_multi_keyframe_mp4(6, 500, 64, 64);
    let frames = crangram_client::profile_video_frames(&clip).expect("presentation times");
    assert_eq!(frames[3].as_millis(), 1500);
    for invalid in [f64::NAN, f64::INFINITY, -0.5, 3.0] {
        app.client.dispatch(ClientCommand::UploadProfileMedia {
            file_name: "loop.mp4".into(),
            mime_type: "video/mp4".into(),
            bytes: clip.clone(),
            visibility: ProfilePhotoVisibility::PublicFallback,
            video_start_ts: Some(invalid),
        });
        app.client.tick();
        assert!(!app.client.snapshot_ref().profile_media.photo_busy);
        assert!(app.client.snapshot_ref().profile_media.error.is_some());
        assert_eq!(lock(&uploads).len(), 1);
    }

    // Telegram receives the selected frame in seconds for a fallback profile video.
    app.client.dispatch(ClientCommand::UploadProfileMedia {
        file_name: "loop.mp4".into(),
        mime_type: "video/mp4".into(),
        bytes: clip,
        visibility: ProfilePhotoVisibility::PublicFallback,
        video_start_ts: Some(frames[3].as_secs_f64()),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let state = &c.snapshot_ref().profile_media;
        !state.photo_busy
            && state
                .public_photo
                .entry()
                .is_some_and(|p| p.id == 904 && p.is_video)
    }));
    assert_eq!(lock(&uploads)[1], (true, false, true, Some(1.5)));
    let history = |state: &crangram_client::ProfileMediaState| {
        state
            .photos
            .iter()
            .map(|photo| photo.id)
            .collect::<Vec<_>>()
    };
    let before = history(&app.client.snapshot_ref().profile_media);
    assert_eq!(before, vec![903, 901, 902]);
    // Telegram must acknowledge the public photo ID. Its removal cannot shrink history.
    for accepted in [false, true] {
        app.client
            .dispatch(ClientCommand::DeleteProfilePhotos(vec![904]));
        app.client.tick();
        assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.photo_busy));
        let state = &app.client.snapshot_ref().profile_media;
        assert_eq!(state.error.is_none(), accepted);
        assert_eq!(history(state), before);
        assert_eq!(
            state.public_photo.entry().map(|p| p.id),
            (!accepted).then_some(904)
        );
    }
    assert_eq!(lock(&deletes).last().cloned(), Some(vec![904]));

    // 5. Promote existing historical video 902 to Main and 901 to PublicFallback.
    app.client.dispatch(ClientCommand::SetActiveProfilePhoto {
        photo_id: 902,
        visibility: ProfilePhotoVisibility::Main,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.photo_busy));
    assert_eq!(lock(&updates)[0], (902, false));
    assert!(
        app.client
            .snapshot_ref()
            .profile_media
            .photos
            .iter()
            .find(|p| p.id == 902)
            .unwrap()
            .is_active
    );

    app.client.dispatch(ClientCommand::SetActiveProfilePhoto {
        photo_id: 901,
        visibility: ProfilePhotoVisibility::PublicFallback,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.photo_busy));
    assert_eq!(lock(&updates)[1], (901, true));

    let state = &app.client.snapshot_ref().profile_media;
    assert_eq!(state.public_photo.entry().map(|entry| entry.id), Some(901));
    assert_eq!(history(state), vec![902, 903, 901]);
    // Removing the shared photo must also clear the public slot.
    app.client
        .dispatch(ClientCommand::DeleteProfilePhotos(vec![901]));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().profile_media.photo_busy));
    let state = &app.client.snapshot_ref().profile_media;
    assert_eq!(history(state), vec![902, 903]);
    assert_eq!(
        state.public_photo,
        crangram_client::PublicProfilePhoto::Empty
    );
    assert_eq!(lock(&deletes).last().cloned(), Some(vec![901]));
}
