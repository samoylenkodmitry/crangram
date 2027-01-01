//! Headless UI tests for extended profiles, groups in common, contact photos, and Settings editor (`D07`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    AccountProfile, ChatId, ChatInfoView, ClientCommand, CommonChatSummary, CommonChatsPage,
    ContactPhotoAction, EmojiStatusSummary, ExtendedProfileView, PeerColorSummary,
    PersonalChannelSummary, ProfileBirthday, ProfileMusicAction, ProfileMusicTrack,
    SelfExtendedProfileState, SharedMediaTab,
};
use scroll::scroll_to;
use support::{conversation, render};

fn settings_snapshot(state: SelfExtendedProfileState) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("demo".into()),
        phone: None,
        dc_id: 2,
        push_status: "Disabled".into(),
        cached_blobs: 0,
        secret_chat_count: 0,
        environment: "Production".into(),
        avatar_bytes: None,
    });
    snap.self_extended_profile = state;
    snap
}

fn open_extended_profile_from_settings(robot: &mut support::Robot) {
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    let sheet = robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings sheet");
    scroll_to(
        robot,
        "settings-extended-profile",
        sheet.y + sheet.height - 16.0,
    );
    assert!(robot.find_by_tag("settings-extended-profile").click());
    robot.wait_for_motion();
}

fn peer_profile() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: None,
        phone: None,
        dc_id: 2,
        push_status: "Disabled".into(),
        cached_blobs: 0,
        secret_chat_count: 0,
        environment: "Production".into(),
        avatar_bytes: None,
    });
    snap.chat_info = Some(ChatInfoView {
        history_cleanup: Default::default(),
        chat: ChatId::User(401),
        title: "Alice".into(),
        username: Some("alice".into()),
        phone: None,
        bio: "Rustacean".into(),
        member_count: None,
        online_count: None,
        common_chats_count: Some(2),
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        avatar_bytes: None,
        avatar_color: 1,
        extended: ExtendedProfileView {
            birthday: Some(ProfileBirthday {
                day: 14,
                month: 5,
                year: Some(1995),
            }),
            personal_channel: Some(PersonalChannelSummary {
                chat: ChatId::Channel(9001),
                title: "Alice Notes".into(),
                username: Some("alice_notes".into()),
                member_count: Some(120),
            }),
            pinned_music: Some(ProfileMusicTrack {
                doc_id: 77,
                access_hash: 770,
                file_reference: vec![1, 2],
                title: "Synthwave".into(),
                performer: Some("Alice".into()),
                duration_secs: 215,
                mime_type: "audio/mpeg".into(),
            }),
            name_color: Some(PeerColorSummary {
                color_id: Some(3),
                background_emoji_id: None,
                collectible_accent_rgb: None,
            }),
            emoji_status: Some(EmojiStatusSummary {
                document_id: 555,
                until: None,
                collectible_title: Some("Plush Pepe".into()),
            }),
            has_personal_photo: true,
            common_chats: vec![CommonChatSummary {
                chat: ChatId::Channel(300),
                title: "Rust Dev".into(),
                username: Some("rust_dev".into()),
                member_count: Some(500),
                avatar_bytes: None,
            }],
            common_chats_loaded: false,
            common_chats_has_more: true,
            ..ExtendedProfileView::default()
        },
    });

    snap
}

#[test]
fn a_visible_profile_status_expires_without_another_account_update() {
    use std::time::Duration;
    let mut snap = peer_profile();
    let now = crangram_client::schedule_now();
    let status = snap
        .chat_info
        .as_mut()
        .expect("profile")
        .extended
        .emoji_status
        .as_mut()
        .expect("status");
    status.until = i32::try_from(now + 120).ok();
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_with_scheduler(snap, |_| {}, Some(Rc::clone(&time)));
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("info-status-collectible").assert_exists();
    time.advance_time_by(Duration::from_secs(122));
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("info-status-collectible").exists());
    robot.find_by_tag("info-birthday").assert_exists();
}

#[test]
fn chat_info_displays_extended_profile_loads_common_chats_and_resets_contact_photo() {
    let snap = peer_profile();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("info-status-collectible").assert_exists();
    assert!(commands.borrow().iter().any(|cmd|matches!(cmd,ClientCommand::LoadInlineEmoji{chat:ChatId::User(401),documents} if documents==&[555])));
    robot.find_by_tag("info-extended-section").assert_exists();
    robot.find_by_tag("info-birthday").assert_exists();
    robot.find_by_text("May 14, 1995").assert_exists();
    robot.find_by_tag("info-appearance-badges").assert_exists();

    assert!(robot.find_by_tag("info-personal-channel").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(ChatId::Channel(9001))))
    );

    assert!(robot.find_by_tag("info-load-music").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadSavedMusic {
            chat: ChatId::User(401)
        }
    )));

    assert!(robot.find_by_tag("info-music-action-77").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateSavedMusic {
            doc_id: 77,
            action: ProfileMusicAction::Save,
            ..
        }
    )));

    scroll_to(&mut robot, "info-contact-photo-reset", 580.0);
    assert!(robot.find_by_tag("info-contact-photo-reset").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Confirm Reset").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetContactProfilePhoto {
            user_id: 401,
            action: ContactPhotoAction::ResetPersonal,
            file_name: None,
            bytes: None,
        }
    )));

    scroll_to(&mut robot, "info-common-chats-load", 580.0);
    assert!(robot.find_by_tag("info-common-chats-load").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadCommonChats {
            chat: ChatId::User(401),
            page: CommonChatsPage::First,
        }
    )));
}

#[test]
fn settings_extended_profile_guards_unloaded_validates_birthday_and_links_channel() {
    // 1. Unloaded state hides editors and dispatches LoadSelfExtendedProfile.
    {
        let snap = settings_snapshot(SelfExtendedProfileState::default());
        let cmds = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&cmds);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

        open_extended_profile_from_settings(&mut robot);

        robot.find_by_tag("extended-profile-dialog").assert_exists();
        robot
            .find_by_tag("extended-profile-unloaded")
            .assert_exists();
        assert!(!robot.find_by_tag("ext-birthday-save").exists());
        assert!(
            cmds.borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::LoadSelfExtendedProfile))
        );
    }

    // 2. Loaded state validates birthday, links eligible personal channel, and removes saved music.
    let snap = settings_snapshot(SelfExtendedProfileState {
        loaded: true,
        eligible_channels: vec![PersonalChannelSummary {
            chat: ChatId::Channel(8001),
            title: "My Dev Channel".into(),
            username: Some("my_dev".into()),
            member_count: Some(50),
        }],
        saved_music: vec![ProfileMusicTrack {
            doc_id: 91,
            access_hash: 910,
            file_reference: vec![1, 2],
            title: "Track One".into(),
            performer: Some("Artist".into()),
            duration_secs: 180,
            mime_type: "audio/mpeg".into(),
        }],
        ..SelfExtendedProfileState::default()
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    open_extended_profile_from_settings(&mut robot);

    // Invalid birthday (02 / 30) shows local error and dispatches no UpdateBirthday command.
    assert!(robot.find_by_tag("ext-birthday-month").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("2"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("ext-birthday-day").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("30"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("ext-birthday-save").click());
    robot.wait_for_motion();
    robot.find_by_tag("extended-profile-error").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::UpdateBirthday(_)))
    );

    let dialog = robot
        .find_by_tag("extended-profile-dialog")
        .bounds()
        .expect("extended profile dialog");
    scroll_to(
        &mut robot,
        "ext-channel-8001",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("ext-channel-8001").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::UpdatePersonalChannel(Some(8001))))
    );

    scroll_to(
        &mut robot,
        "ext-music-remove-91",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("ext-music-remove-91").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateSavedMusic {
            doc_id: 91,
            action: ProfileMusicAction::Unsave,
            ..
        }
    )));
}

#[test]
fn emoji_status_options_and_expiry_require_a_separate_save() {
    use crangram_client::{CustomEmojiMatch, EmojiStatusList, StatusChoices};
    let snap = settings_snapshot(SelfExtendedProfileState {
        loaded: true,
        status_choices: StatusChoices::Ready(
            EmojiStatusList::Suggested,
            vec![CustomEmojiMatch {
                document_id: 911,
                alt: "🌙".into(),
            }],
        ),
        ..Default::default()
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::UpdateAccountEmojiStatus { document_id, until } = cmd {
            sink.borrow_mut().push((document_id, until));
        }
    });
    open_extended_profile_from_settings(&mut robot);
    let dialog = robot
        .find_by_tag("extended-profile-dialog")
        .bounds()
        .expect("profile");
    let mut tap = |tag: &str| {
        if tag.starts_with("ext-") {
            scroll_to(&mut robot, tag, dialog.y + dialog.height - 16.0);
        }
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    };
    tap("ext-status-option-911");
    let start = crangram_client::schedule_now();
    tap("ext-status-expiry");
    tap("schedule-next");
    tap("schedule-apply");
    assert!(commands.borrow().is_empty());
    tap("ext-emoji-status-save");
    assert!(
        matches!(commands.borrow().as_slice(),[(Some(911),Some(until))] if i64::from(*until)>start)
    );
    tap("ext-status-no-expiry");
    tap("ext-emoji-status-save");
    tap("ext-emoji-status-clear");
    assert_eq!(&commands.borrow()[1..], [(Some(911), None), (None, None)]);
}

#[test]
fn failed_status_list_can_retry_or_switch_without_mutating_the_profile() {
    use crangram_client::{EmojiStatusList, StatusChoices};
    let snap = settings_snapshot(SelfExtendedProfileState {
        loaded: true,
        status_choices: StatusChoices::Failed(EmojiStatusList::Recent),
        ..Default::default()
    });
    let requests = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&requests);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::LoadEmojiStatuses(list) => log.borrow_mut().push(list),
        ClientCommand::UpdateAccountEmojiStatus { .. } => panic!("unexpected profile change"),
        _ => {}
    });
    open_extended_profile_from_settings(&mut robot);
    let dialog = robot
        .find_by_tag("extended-profile-dialog")
        .bounds()
        .expect("profile");
    scroll_to(
        &mut robot,
        "ext-status-hint",
        dialog.y + dialog.height - 16.0,
    );
    robot.find_by_text("Tap the list to retry.").assert_exists();
    for tag in [
        "ext-status-recent",
        "ext-status-suggested",
        "ext-status-collectibles",
    ] {
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
    }
    assert_eq!(
        *requests.borrow(),
        [
            EmojiStatusList::Recent,
            EmojiStatusList::Suggested,
            EmojiStatusList::Collectibles
        ]
    );
}

#[test]
fn a_business_only_profile_opens_and_collapses_the_published_week() {
    use crangram_client::{BusinessHours, BusinessProfile, OpeningInterval};
    let mut snap = peer_profile();
    let info = snap.chat_info.as_mut().expect("profile");
    let mut days: [Vec<OpeningInterval>; 7] = Default::default();
    days[0] = vec![
        OpeningInterval { start: 0, end: 240 },
        OpeningInterval {
            start: 540,
            end: 1080,
        },
    ];
    days[3] = vec![OpeningInterval {
        start: 0,
        end: 1440,
    }];
    days[6] = vec![OpeningInterval {
        start: 1260,
        end: 1440,
    }];
    info.extended = ExtendedProfileView {
        business: BusinessProfile {
            address: Some("Market Square".into()),
            location: None,
            hours: Some(BusinessHours {
                timezone: "Europe/Belgrade".into(),
                zone: Default::default(),
                open_at_load: true,
                days,
            }),
        },
        ..Default::default()
    };
    let requested = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requested);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::LoadBusinessZone(chat) = cmd {
            sink.borrow_mut().push(chat);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.find_by_text("Market Square").assert_exists();
    robot.find_by_tag("business-copy-address").assert_exists();
    robot
        .find_by_text("Open at last refresh · Europe/Belgrade")
        .assert_exists();
    assert!(!robot.find_by_text("Open in Maps").exists());
    assert!(!robot.find_by_tag("business-day-Monday").exists());
    assert!(robot.find_by_tag("business-hours").click());
    robot.wait_for_motion();
    for text in [
        "Monday · 00:00–04:00, 09:00–18:00",
        "Tuesday · Closed",
        "Thursday · Open 24 hours",
        "Sunday · 21:00–24:00",
    ] {
        robot.find_by_text(text).assert_exists();
    }
    assert!(requested.borrow().is_empty());
    assert!(robot.find_by_tag("business-local").click());
    robot.wait_for_motion();
    assert_eq!(*requested.borrow(), [ChatId::User(401)]);
    let hours = snap
        .chat_info
        .as_mut()
        .expect("info")
        .extended
        .business
        .hours
        .as_mut()
        .expect("schedule");
    hours.zone = crangram_client::BusinessZone::Offset(
        cranpose_services::local_utc_offset_secs_now() - 3600,
    );
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("business-local-active").assert_exists();
    robot
        .find_by_text("Monday · 00:00–05:00, 10:00–19:00")
        .assert_exists();
    assert!(robot.find_by_tag("business-local").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Monday · 00:00–04:00, 09:00–18:00")
        .assert_exists();
    assert!(robot.find_by_tag("business-hours").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("business-day-Monday").exists());
}

#[test]
fn a_business_pin_opens_only_on_request_and_hours_respect_the_selected_clock() {
    use crangram_client::{
        BusinessHours, BusinessPoint, BusinessProfile, ClockFormat, OpeningInterval,
    };
    use cranpose_services::{
        UriHandler, UriHandlerError, clear_platform_uri_handler, set_platform_uri_handler,
    };
    struct Map(Rc<RefCell<Vec<String>>>);
    impl UriHandler for Map {
        fn open_uri(&self, url: &str) -> Result<(), UriHandlerError> {
            self.0.borrow_mut().push(url.into());
            Ok(())
        }
    }
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            clear_platform_uri_handler();
        }
    }
    let opened = Rc::new(RefCell::new(Vec::new()));
    set_platform_uri_handler(Rc::new(Map(Rc::clone(&opened))));
    let _clear = Clear;
    let mut snap = peer_profile();
    snap.localization.clock_format = ClockFormat::Hour12;
    let mut days: [Vec<OpeningInterval>; 7] = Default::default();
    days[1] = vec![OpeningInterval {
        start: 810,
        end: 1020,
    }];
    snap.chat_info.as_mut().expect("profile").extended = ExtendedProfileView {
        business: BusinessProfile {
            address: None,
            location: BusinessPoint::new(45.12345, 21.23456),
            hours: Some(BusinessHours {
                timezone: "Europe/Belgrade".into(),
                zone: Default::default(),
                open_at_load: false,
                days,
            }),
        },
        ..Default::default()
    };
    let mut robot = render(snap, |_| {});
    assert!(opened.borrow().is_empty());
    assert!(!robot.find_by_tag("business-copy-address").exists());
    assert!(robot.find_by_text("Open in Maps").click());
    robot.wait_for_motion();
    assert_eq!(
        opened.borrow().as_slice(),
        ["https://maps.google.com/?q=45.12345,21.23456"]
    );
    assert!(robot.find_by_tag("business-hours").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Tuesday · 1:30 PM–5:00 PM")
        .assert_exists();
}

#[test]
fn gifts_on_a_channel_open_on_tap_and_keep_the_selection_during_retry() {
    use std::sync::Arc;

    use crangram_client::{
        GiftCollection, ProfileGift, ProfileGifts, SearchPhase, StarsList, StarsPage,
    };
    let mut snap = peer_profile();
    let chat = ChatId::Channel(712);
    let info = snap.chat_info.as_mut().expect("profile");
    info.chat = chat;
    info.is_channel = true;
    info.common_chats_count = None;
    info.extended = ExtendedProfileView {
        gifts: Some(Arc::default()),
        ..Default::default()
    };
    let requested = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requested);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::LoadProfileGifts {
            chat,
            collection,
            page,
        } = cmd
        {
            sink.borrow_mut().push((chat, collection, page));
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    assert!(requested.borrow().is_empty());
    assert!(robot.find_by_tag("profile-gifts").click());
    robot.wait_for_motion();
    assert_eq!(*requested.borrow(), [(chat, None, StarsPage::Latest)]);
    let mut data = ProfileGifts {
        collections: vec![GiftCollection {
            id: 43,
            title: "Flowers".into(),
        }],
        page: Some(StarsList {
            entries: Arc::new(vec![ProfileGift {
                key: None,
                name: "Tulip #16".into(),
                preview: None,
                sender: Some("Nora".into()),
                pinned: true,
                hosted: true,
                attributes: vec!["Model · Pearl".into()],
            }]),
            phase: SearchPhase::Ready,
            next_offset: Some("next".into()),
        }),
        ..Default::default()
    };
    let mut publish = |state: &ProfileGifts| {
        snap.chat_info.as_mut().expect("chat").extended.gifts = Some(Arc::new(state.clone()));
        updates.set(snap.clone());
    };
    publish(&data);
    robot.wait_for_motion();
    for text in [
        "Tulip #16",
        "From Nora",
        "Pinned",
        "Hosted collectible",
        "Model · Pearl",
        "More gifts",
        "All gifts",
        "Flowers",
    ] {
        robot.find_by_text(text).assert_exists();
    }
    assert!(robot.find_by_tag("gifts-tab-1").click());
    robot.wait_for_motion();
    data.collection = Some(43);
    data.page = Some(StarsList {
        phase: SearchPhase::Loading,
        ..Default::default()
    });
    publish(&data);
    robot.wait_for_motion();
    robot.find_by_text("Loading gifts…").assert_exists();
    assert!(!robot.find_by_text("Tulip #16").exists());
    assert!(!robot.find_by_tag("gifts-page").exists());
    data.page = Some(StarsList {
        phase: SearchPhase::Failed,
        next_offset: Some("tab-next".into()),
        ..Default::default()
    });
    publish(&data);
    robot.wait_for_motion();
    robot.find_by_text("Retry gifts").assert_exists();
    assert!(robot.find_by_tag("gifts-page").click());
    robot.wait_for_motion();
    data.page = Some(StarsList::default());
    publish(&data);
    robot.wait_for_motion();
    robot.find_by_text("No public gifts").assert_exists();
    assert!(robot.find_by_tag("gifts-tab-0").click());
    robot.wait_for_motion();
    assert_eq!(
        *requested.borrow(),
        [
            (chat, None, StarsPage::Latest),
            (chat, Some(43), StarsPage::Latest),
            (chat, Some(43), StarsPage::Older),
            (chat, None, StarsPage::Latest)
        ]
    );
    assert!(robot.find_by_tag("gifts-close").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("gifts-dialog").exists());
    robot.find_by_tag("profile-gifts").assert_exists();
}

#[test]
fn an_eligible_profile_without_public_gifts_can_open_the_gift_catalog() {
    let mut snap = peer_profile();
    let profile = snap.chat_info.as_mut().expect("profile");
    profile.extended = ExtendedProfileView {
        gift_access: Some(crangram_client::GiftAccess::All),
        ..Default::default()
    };
    profile.common_chats_count = None;
    let mut robot = render(snap, |_| {});
    assert!(!robot.find_by_tag("profile-gifts").exists());
    assert!(robot.find_by_tag("send-gift").click());
}

#[test]
fn gift_options_are_reviewed_before_spending_and_the_button_uses_the_confirmed_quote() {
    use std::sync::Arc;

    use crangram_client::{
        GiftAccess, GiftAction, GiftDesign, GiftDraft, GiftQuote, GiftShop, GiftStep, StarPayment,
    };
    let mut snap = peer_profile();
    let profile = snap.chat_info.as_mut().expect("profile");
    profile.extended = ExtendedProfileView {
        gift_access: Some(GiftAccess::All),
        ..Default::default()
    };
    profile.common_chats_count = None;
    let chat = profile.chat;
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |command| {
        if let ClientCommand::Gift(action) = command {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("send-gift").click());
    robot.wait_for_motion();
    assert_eq!(*calls.borrow(), [GiftAction::Open(chat)]);
    let mut show = |session, step| {
        snap.chat_info.as_mut().expect("chat").extended.gift_shop = Some(Arc::new(GiftShop {
            session,
            step,
            test: false,
            note_limit: Some(4),
            designs: Arc::new(vec![GiftDesign {
                id: 42,
                title: "Daisy".into(),
                price: crangram_client::GiftPrice::Fixed(25),
                thumbnail: None,
                upgrade: Some(10),
                remaining: Some(21),
                premium: false,
                check_access: true,
            }]),
        }));
        updates.set(snap.clone());
    };
    show(11, GiftStep::Choose);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gift-design-42").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Gift for Alice (@alice)")
        .assert_exists();
    assert!(!robot.find_by_tag("gift-confirm").exists());
    assert!(robot.find_by_tag("gift-message").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("🎁hi"));
    robot.wait_for_motion();
    robot.find_by_text("4 / 4").assert_exists();
    assert!(robot.find_by_tag("gift-private").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gift-upgrade").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gift-review").click());
    robot.wait_for_motion();
    let draft = GiftDraft {
        id: 42,
        message: "🎁hi".into(),
        upgrade: true,
        hide_name: true,
    };
    assert_eq!(
        *calls.borrow(),
        [
            GiftAction::Open(chat),
            GiftAction::Review(11, draft.clone())
        ]
    );
    let quote = Arc::new(GiftQuote { draft, total: 35 });
    show(12, GiftStep::Checking(Arc::clone(&quote)));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("gift-confirm").exists());
    show(13, GiftStep::Confirm(quote));
    robot.wait_for_motion();
    for line in [
        "Message: 🎁hi",
        "Only the recipient will see your name.",
        "Prepaid upgrade · 10 Stars",
        "Send for 35 Stars",
    ] {
        robot.find_by_text(line).assert_exists();
    }
    assert_eq!(calls.borrow().len(), 2);
    assert!(robot.find_by_tag("gift-confirm").click());
    robot.wait_for_motion();
    assert_eq!(calls.borrow().last(), Some(&GiftAction::Confirm(13)));
    show(13, GiftStep::Payment(StarPayment::Unconfirmed));
    robot.wait_for_motion();
    robot
        .find_by_text("Payment status unknown. Check your Stars history before trying again.")
        .assert_exists();
    assert!(!robot.find_by_tag("gift-confirm").exists());
    assert!(robot.find_by_tag("gift-close").click());
    robot.wait_for_motion();
    assert_eq!(calls.borrow().last(), Some(&GiftAction::Close(13)));
}

#[test]
fn a_managed_chat_can_pause_or_review_resume_and_exclusion_without_disconnecting_the_account() {
    use crangram_client::{BotChatAccess, BotChatAction as Action, BotChatStatus as Status};
    let mut snap = peer_profile();
    let profile = snap.chat_info.as_mut().expect("profile");
    profile.extended = ExtendedProfileView::default();
    profile.common_chats_count = None;
    let chat = profile.chat;
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |command| match command {
        ClientCommand::ChangeBotChat {
            chat,
            revision,
            action,
        } => {
            sink.borrow_mut().push((chat, revision, action));
        }
        ClientCommand::DisconnectBusinessBot { .. } => {
            panic!("cannot revoke the account connection here")
        }
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 700);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("bot-chat-access").exists());
    let mut show = |robot: &mut support::Robot, revision, status| {
        snap.chat_info.as_mut().expect("profile").extended.bot_chat = Some(BotChatAccess {
            revision,
            status,
            name: "Bookings".into(),
            can_reply: true,
        });
        updates.set(snap.clone());
        robot.wait_for_motion();
    };
    let tap = |robot: &mut support::Robot, tag: &str| {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    };
    show(&mut robot, 1, Status::Active);
    robot
        .find_by_text("Business bot · Bookings")
        .assert_exists();
    tap(&mut robot, "bot-chat-pause");
    show(&mut robot, 1, Status::Changing);
    assert!(!robot.find_by_tag("bot-chat-pause").exists());
    show(&mut robot, 2, Status::Paused);
    tap(&mut robot, "bot-chat-resume");
    tap(&mut robot, "bot-chat-cancel");
    assert_eq!(*calls.borrow(), [(chat, 1, Action::Pause)]);
    tap(&mut robot, "bot-chat-resume");
    tap(&mut robot, "bot-chat-confirm");
    show(&mut robot, 3, Status::Active);
    tap(&mut robot, "bot-chat-exclude");
    show(&mut robot, 4, Status::Active);
    assert!(!robot.find_by_tag("bot-chat-confirm").exists());
    tap(&mut robot, "bot-chat-exclude");
    tap(&mut robot, "bot-chat-confirm");
    show(&mut robot, 4, Status::RefreshRequired);
    assert!(!robot.find_by_tag("bot-chat-exclude").exists());
    robot.find_by_tag("bot-chat-refresh").assert_exists();
    assert_eq!(
        *calls.borrow(),
        [
            (chat, 1, Action::Pause),
            (chat, 2, Action::Resume),
            (chat, 4, Action::Exclude)
        ]
    );
}

#[test]
fn a_large_text_profile_refreshes_only_the_managed_chat_after_an_uncertain_change() {
    use crangram_client::{BotChatAccess, BotChatStatus};
    let mut snap = peer_profile();
    let profile = snap.chat_info.as_mut().expect("profile");
    let chat = profile.chat;
    profile.common_chats_count = None;
    profile.extended = ExtendedProfileView {
        bot_chat: Some(BotChatAccess {
            name: "Support for bookings and appointment reminders".into(),
            revision: 30,
            can_reply: false,
            status: BotChatStatus::RefreshRequired,
        }),
        ..Default::default()
    };
    let opened = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&opened);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::OpenChatInfo(id) => sink.borrow_mut().push(id),
        ClientCommand::ChangeBotChat { .. } | ClientCommand::DisconnectBusinessBot { .. } => {
            panic!("refresh must never replay a mutation")
        }
        _ => {}
    });
    robot.set_viewport(320, 568);
    robot.shell_mut().set_font_scale(1.3);
    robot.wait_for_motion();
    assert!(opened.borrow().is_empty());
    assert!(!robot.find_by_tag("bot-chat-resume").exists());
    assert!(!robot.find_by_tag("bot-chat-pause").exists());
    scroll_to(&mut robot, "bot-chat-refresh", 520.0);
    assert!(robot.find_by_tag("bot-chat-refresh").click());
    robot.wait_for_motion();
    assert_eq!(*opened.borrow(), [chat]);
}

#[test]
fn collectible_marketplace_signs_only_on_request_and_shows_the_final_price() {
    use std::sync::Arc;

    use crangram_client::{
        GiftAction, GiftDesign, GiftPrice, GiftShop, GiftStep, ResaleDraft, ResaleGift, ResalePage,
        ResaleReview,
    };
    let mut snap = peer_profile();
    let profile = snap.chat_info.as_mut().expect("profile");
    profile.extended = ExtendedProfileView {
        accepts_collectibles: true,
        ..Default::default()
    };
    profile.common_chats_count = None;
    let chat = profile.chat;
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::Gift(action) = cmd {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    scroll_to(&mut robot, "gift-market", 565.);
    assert!(robot.find_by_tag("gift-market").click());
    robot.wait_for_motion();
    assert_eq!(*calls.borrow(), [GiftAction::Market(chat)]);
    let design = GiftDesign {
        id: 12,
        title: "Tulip".into(),
        thumbnail: None,
        price: GiftPrice::Resale(75),
        upgrade: None,
        remaining: Some(3),
        check_access: false,
        premium: false,
    };
    let item = ResaleGift {
        id: 45,
        slug: "private-slug".into(),
        name: "Tulip #16".into(),
        stars: 80,
        premium: false,
    };
    let mut show = |session, step| {
        snap.chat_info.as_mut().expect("info").extended.gift_shop = Some(Arc::new(GiftShop {
            session,
            step,
            test: false,
            note_limit: Some(4),
            designs: Arc::new(vec![design.clone()]),
        }));
        updates.set(snap.clone());
    };
    show(1, GiftStep::Choose);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gift-design-12").click());
    robot.wait_for_motion();
    assert_eq!(calls.borrow().last(), Some(&GiftAction::Listings(1, 12)));
    show(
        2,
        GiftStep::Market(Arc::new(ResalePage {
            design: 12,
            items: vec![item.clone()],
            next: None,
        })),
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("resale-item-45").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gift-message").click());
    assert!(robot.shell_mut().on_paste("🎁hi"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("resale-sign").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("resale-review").click());
    robot.wait_for_motion();
    let draft = ResaleDraft {
        id: 45,
        message: "🎁hi".into(),
        signed: true,
    };
    assert_eq!(
        calls.borrow().last(),
        Some(&GiftAction::ReviewResale(2, draft.clone()))
    );
    assert!(
        !calls
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, GiftAction::Confirm(_)))
    );
    show(
        3,
        GiftStep::ConfirmResale(Arc::new(ResaleReview { item, draft })),
    );
    robot.wait_for_motion();
    robot
        .find_by_text("The gift will include your signature.")
        .assert_exists();
    robot.find_by_text("Buy for 80 Stars").assert_exists();
    robot.find_by_text("🎁hi").assert_exists();
    assert!(!robot.find_by_text("private-slug").exists());
    assert!(robot.find_by_tag("resale-confirm").click());
    robot.wait_for_motion();
    assert_eq!(calls.borrow().last(), Some(&GiftAction::Confirm(3)));
}

#[test]
fn a_collectible_transfer_shows_the_recipient_and_cost_before_confirmation() {
    use std::sync::Arc;

    use crangram_client::{GiftAction, GiftShop, GiftStep, StarPayment, TransferGift};
    let mut snap = peer_profile();
    let profile = snap.chat_info.as_mut().expect("profile");
    profile.extended = ExtendedProfileView {
        accepts_collectibles: true,
        ..Default::default()
    };
    profile.common_chats_count = None;
    let chat = profile.chat;
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |command| {
        if let ClientCommand::Gift(action) = command {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("send-gift").exists());
    assert!(robot.find_by_tag("transfer-gift").click());
    robot.wait_for_motion();
    assert_eq!(*calls.borrow(), [GiftAction::OpenTransfers(chat)]);
    let mut show = |session, step| {
        snap.chat_info.as_mut().expect("chat").extended.gift_shop = Some(Arc::new(GiftShop {
            session,
            step,
            test: false,
            note_limit: None,
            designs: Arc::default(),
        }));
        updates.set(snap.clone());
    };
    let gift = TransferGift {
        id: 45,
        message_id: 51,
        name: "Tulip #16".into(),
        fee: std::num::NonZeroU64::new(19),
    };
    show(
        11,
        GiftStep::Collectibles(Arc::new(vec![gift.clone()]), None),
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gift-transfer-select-45").click());
    robot.wait_for_motion();
    assert_eq!(
        calls.borrow().last(),
        Some(&GiftAction::ReviewTransfer(11, 45))
    );
    show(12, GiftStep::CheckingTransfer(Arc::new(gift.clone())));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("gift-transfer-confirm").exists());
    show(13, GiftStep::ConfirmTransfer(Arc::new(gift)));
    robot.wait_for_motion();
    robot
        .find_by_text("Transfer Tulip #16 to Alice (@alice)?")
        .assert_exists();
    robot.find_by_text("Transfer for 19 Stars").assert_exists();
    assert_eq!(calls.borrow().len(), 2);
    assert!(robot.find_by_tag("gift-transfer-confirm").click());
    robot.wait_for_motion();
    assert_eq!(
        calls.borrow().last(),
        Some(&GiftAction::ConfirmTransfer(13))
    );
    show(13, GiftStep::TransferResult(StarPayment::Unconfirmed));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("gift-transfer-confirm").exists());
    robot
        .find_by_text(
            "Check your gifts before trying again. Telegram did not confirm the transfer.",
        )
        .assert_exists();
}

#[test]
fn shared_collectible_artwork_keeps_the_chosen_edition_until_explicit_save() {
    use crangram_client::{CollectibleStatus, StatusChoices};
    let snap = settings_snapshot(SelfExtendedProfileState {
        loaded: true,
        status_choices: StatusChoices::Collectibles(
            [51, 52]
                .into_iter()
                .map(|id| CollectibleStatus {
                    id,
                    document_id: 911,
                    title: "Duck".into(),
                    slug: format!("Duck-{id}"),
                    revision: 9,
                })
                .collect(),
        ),
        ..Default::default()
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SetCollectibleStatus {
            id,
            revision,
            until,
        } = cmd
        {
            sink.borrow_mut().push((id, revision, until));
        }
        assert!(!matches!(
            cmd,
            ClientCommand::UpdateAccountEmojiStatus { .. }
        ));
    });
    open_extended_profile_from_settings(&mut robot);
    robot.set_viewport(320, 568);
    robot.shell_mut().set_font_scale(1.3);
    robot.wait_for_motion();
    let bounds = robot
        .find_by_tag("extended-profile-dialog")
        .bounds()
        .expect("dialog");
    let bottom = bounds.y + bounds.height - 16.0;
    scroll_to(&mut robot, "ext-status-gift-52", bottom);
    robot.find_by_text("Duck · Duck-52").assert_exists();
    assert!(robot.find_by_tag("ext-status-gift-52").click());
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
    scroll_to(&mut robot, "ext-emoji-status-save", bottom);
    assert!(robot.find_by_tag("ext-emoji-status-save").click());
    robot.wait_for_motion();
    assert_eq!(*commands.borrow(), [(52, 9, None)]);
}

type AuctionActions = Rc<RefCell<Vec<crangram_client::GiftAction>>>;
fn auction_view() -> (
    support::Robot,
    AuctionActions,
    impl FnMut(u64, crangram_client::GiftStep),
    std::sync::Arc<crangram_client::GiftAuction>,
) {
    use std::sync::Arc;

    use crangram_client::{
        AuctionRound, GiftAccess, GiftAuction, GiftDesign, GiftPrice, GiftShop, StandingBid,
    };
    let mut snap = peer_profile();
    let profile = snap.chat_info.as_mut().expect("profile");
    let chat = profile.chat;
    profile.extended = ExtendedProfileView {
        gift_access: Some(GiftAccess::All),
        ..Default::default()
    };
    profile.common_chats_count = None;
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |command| {
        if let ClientCommand::Gift(action) = command {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 568);
    robot.shell_mut().set_font_scale(1.3);
    let show = move |session, step| {
        snap.chat_info.as_mut().expect("profile").extended.gift_shop = Some(Arc::new(GiftShop {
            session,
            step,
            test: false,
            note_limit: Some(4),
            designs: Arc::new(vec![GiftDesign {
                id: 42,
                title: "Daisy".into(),
                price: GiftPrice::Auction,
                thumbnail: None,
                upgrade: None,
                remaining: None,
                premium: false,
                check_access: false,
            }]),
        }));
        updates.set(snap.clone());
    };
    let auction = Arc::new(GiftAuction {
        gift_id: 42,
        version: Some(8),
        round: AuctionRound::Open {
            number: 2,
            total: 8,
            until: i32::MAX,
            left: 14,
            minimum: 30,
        },
        standing: Some(StandingBid {
            amount: 40,
            minimum: 60,
            recipient: chat,
        }),
        returned: false,
        acquired: 1,
        expires: i64::from(i32::MAX),
    });
    (robot, calls, show, auction)
}

#[test]
fn an_auction_raise_shows_the_total_and_the_smaller_debit_before_consent() {
    use std::sync::Arc;

    use crangram_client::{AuctionBid, BidReview, GiftAction, GiftStep};
    let (mut robot, calls, mut show, auction) = auction_view();
    show(1, GiftStep::Choose);
    robot.wait_for_motion();
    robot.find_by_text("Daisy · Auction").assert_exists();
    assert!(robot.find_by_tag("gift-design-42").click());
    robot.wait_for_motion();
    assert_eq!(*calls.borrow(), [GiftAction::Auction(1, 42)]);
    show(2, GiftStep::Auction(Arc::clone(&auction)));
    robot.wait_for_motion();
    robot.find_by_text("Round 2 of 8 · 14 left").assert_exists();
    robot.find_by_text("Minimum bid: 60 Stars").assert_exists();
    assert!(!robot.find_by_tag("gift-private").exists());
    assert!(!robot.find_by_tag("gift-message").exists());
    assert!(!robot.find_by_tag("auction-confirm").exists());
    let bounds = robot.find_by_tag("gift-order").bounds().expect("sheet");
    let bottom = bounds.y + bounds.height - 18.0;
    scroll_to(&mut robot, "auction-amount", bottom);
    assert!(robot.find_by_tag("auction-amount").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("75"));
    robot.wait_for_motion();
    scroll_to(&mut robot, "auction-review", bottom);
    assert!(robot.find_by_tag("auction-review").click());
    robot.wait_for_motion();
    let bid = AuctionBid {
        amount: 75,
        message: String::new(),
        hide_name: false,
    };
    assert_eq!(
        calls.borrow().last(),
        Some(&GiftAction::ReviewBid(2, bid.clone()))
    );
    let review = Arc::new(BidReview {
        auction,
        bid,
        charge: 35,
    });
    show(3, GiftStep::CheckingBid(Arc::clone(&review)));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("auction-confirm").exists());
    show(4, GiftStep::ConfirmBid(review));
    robot.wait_for_motion();
    robot.find_by_text("Total bid: 75 Stars").assert_exists();
    robot.find_by_text("Add 35 Stars").assert_exists();
    assert_eq!(calls.borrow().len(), 2);
    scroll_to(&mut robot, "auction-confirm", bottom);
    assert!(robot.find_by_tag("auction-confirm").click());
    robot.wait_for_motion();
    assert_eq!(calls.borrow().last(), Some(&GiftAction::Confirm(4)));
}
#[test]
fn awards_have_a_retry_and_a_return_to_the_same_auction() {
    use std::sync::Arc;

    use crangram_client::{AuctionWin, AuctionWins, GiftAction, GiftStep};
    let (mut robot, calls, mut show, auction) = auction_view();
    show(5, GiftStep::Auction(auction));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("auction-wins-open").click());
    robot.wait_for_motion();
    assert_eq!(*calls.borrow(), [GiftAction::Wins(5)]);
    show(6, GiftStep::Wins(42, AuctionWins::Loading));
    robot.wait_for_motion();
    robot.find_by_text("Daisy · Gifts won").assert_exists();
    assert!(!robot.find_by_tag("auction-amount").exists());
    assert!(!robot.find_by_tag("auction-wins-retry").exists());
    show(6, GiftStep::Wins(42, AuctionWins::Failed));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("auction-wins-retry").click());
    robot.wait_for_motion();
    assert_eq!(calls.borrow().last(), Some(&GiftAction::Wins(6)));
    let win = AuctionWin {
        recipient: "Nora".into(),
        amount: 75,
        round: 3,
        position: 2,
        number: Some(17),
        date: 42,
        message: Some("Congrats".into()),
        hidden: true,
    };
    show(
        7,
        GiftStep::Wins(42, AuctionWins::Ready(Arc::new(vec![win]))),
    );
    robot.wait_for_motion();
    for text in [
        "#17 · Nora",
        "Round 3 · Place 2 · 75 Stars",
        "Congrats",
        "Your name is hidden on the profile.",
    ] {
        robot.find_by_text(text).assert_exists();
    }
    assert!(robot.find_by_tag("auction-wins-back").click());
    robot.wait_for_motion();
    assert_eq!(calls.borrow().last(), Some(&GiftAction::Auction(7, 42)));
}
