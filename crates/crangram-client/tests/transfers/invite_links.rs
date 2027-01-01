//! Group/channel invite link management and pending join request review (`G06`) verified
//! through public client commands against an in-memory MTProto data center.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, CreateInviteLinkSpec, EditInviteLinkSpec, JoinRequestDecision,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{
            DeleteExportedChatInvite, EditExportedChatInvite, ExportChatInvite,
            GetChatInviteImporters, GetExportedChatInvites, HideAllChatJoinRequests,
            HideChatJoinRequest,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, first_name: &str, access_hash: i64) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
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
        id,
        access_hash: Some(access_hash),
        first_name: Some(first_name.into()),
        last_name: None,
        username: None,
        phone: None,
        photo: None,
        status: None,
        bot_info_version: None,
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

fn exported(
    link: &str,
    title: Option<&str>,
    revoked: bool,
    permanent: bool,
    request_needed: bool,
    usage_limit: Option<i32>,
    expire_date: Option<i32>,
) -> enums::ExportedChatInvite {
    enums::ExportedChatInvite::ChatInviteExported(Box::new(types::ChatInviteExported {
        revoked,
        permanent,
        request_needed,
        link: link.into(),
        admin_id: 1,
        date: 1_700_000_000,
        start_date: None,
        expire_date,
        usage_limit,
        usage: Some(0),
        requested: Some(if request_needed { 2 } else { 0 }),
        subscription_expired: None,
        title: title.map(str::to_owned),
        subscription_pricing: None,
    }))
}

#[test]
fn invite_links_crud_validation_replacement_and_join_request_approval() {
    let created_specs = Arc::new(Mutex::new(Vec::<(bool, Option<i32>, Option<i32>)>::new()));
    let decided_users = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let deleted_links = Arc::new(Mutex::new(Vec::<String>::new()));
    let bulk_decisions = Arc::new(Mutex::new(Vec::<bool>::new()));
    let fail_next_decision = Arc::new(Mutex::new(true));

    let create_dc = Arc::clone(&created_specs);
    let decide_dc = Arc::clone(&decided_users);
    let delete_dc = Arc::clone(&deleted_links);
    let bulk_dc = Arc::clone(&bulk_decisions);
    let fail_dc = Arc::clone(&fail_next_decision);

    let group = ChatId::Group(404);
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetExportedChatInvites::from_bytes(data) {
            let invites = if req.revoked {
                vec![exported(
                    "https://t.me/+oldrevoked",
                    Some("Old"),
                    true,
                    false,
                    false,
                    None,
                    None,
                )]
            } else {
                vec![exported(
                    "https://t.me/+primary",
                    None,
                    false,
                    true,
                    false,
                    None,
                    None,
                )]
            };
            return Reply::Result(
                types::messages::ExportedChatInvites {
                    count: 1,
                    invites,
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if GetChatInviteImporters::from_bytes(data).is_ok() {
            return Reply::Result(
                types::messages::ChatInviteImporters {
                    count: 2,
                    importers: vec![
                        types::ChatInviteImporter {
                            requested: true,
                            via_chatlist: false,
                            user_id: 801,
                            date: 1_700_000_100,
                            about: Some("Rust dev".into()),
                            approved_by: None,
                        },
                        types::ChatInviteImporter {
                            requested: true,
                            via_chatlist: false,
                            user_id: 802,
                            date: 1_700_000_200,
                            about: None,
                            approved_by: None,
                        },
                    ],
                    users: vec![
                        sample_user(801, "Ada", 88_001),
                        sample_user(802, "Grace", 88_002),
                    ],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = ExportChatInvite::from_bytes(data) {
            lock(&create_dc).push((req.request_needed, req.usage_limit, req.expire_date));
            return Reply::Result(
                exported(
                    "https://t.me/+teaminvite",
                    req.title.as_deref(),
                    false,
                    false,
                    req.request_needed,
                    req.usage_limit,
                    req.expire_date,
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = EditExportedChatInvite::from_bytes(data) {
            if req.revoked && req.link == "https://t.me/+primary" {
                return Reply::Result(
                    enums::messages::ExportedChatInvite::Replaced(
                        types::messages::ExportedChatInviteReplaced {
                            invite: exported(
                                "https://t.me/+primary",
                                None,
                                true,
                                true,
                                false,
                                None,
                                None,
                            ),
                            new_invite: exported(
                                "https://t.me/+primary_v2",
                                None,
                                false,
                                true,
                                false,
                                None,
                                None,
                            ),
                            users: vec![],
                        },
                    )
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::messages::ExportedChatInvite::ExportedChatInvite(
                    types::messages::ExportedChatInvite {
                        invite: exported(
                            &req.link,
                            req.title.as_deref(),
                            req.revoked,
                            false,
                            req.request_needed.unwrap_or(false),
                            req.usage_limit,
                            req.expire_date,
                        ),
                        users: vec![],
                    },
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = DeleteExportedChatInvite::from_bytes(data) {
            lock(&delete_dc).push(req.link);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = HideChatJoinRequest::from_bytes(data) {
            let uid = match req.user_id {
                enums::InputUser::InputUser(u) => {
                    assert_ne!(u.access_hash, 0, "requester access_hash must be resolved");
                    u.user_id
                }
                _ => 0,
            };
            lock(&decide_dc).push((uid, req.approved));
            let mut should_fail = lock(&fail_dc);
            if *should_fail {
                *should_fail = false;
                return Reply::Error(400, "USER_ALREADY_PARTICIPANT".into());
            }
            return Reply::Result(enums::Updates::TooLong(types::UpdatesTooLong).to_bytes());
        }
        if let Ok(req) = HideAllChatJoinRequests::from_bytes(data) {
            lock(&bulk_dc).push(req.approved);
            return Reply::Result(enums::Updates::TooLong(types::UpdatesTooLong).to_bytes());
        }
        Reply::Silence
    });

    // 1. Load active links, revoked links, and pending join requests.
    app.client.dispatch(ClientCommand::LoadChatInvites(group));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().chat_invites.as_ref().is_some_and(|s| {
            !s.loading && !s.active_links.is_empty() && s.pending_requests.len() == 2
        })
    }));

    // 2. Reject invalid combination (request_needed + usage_limit) client-side with zero RPC.
    app.client
        .dispatch(ClientCommand::CreateInviteLink(CreateInviteLinkSpec {
            chat: group,
            title: Some("Bad".into()),
            expire_date: None,
            usage_limit: Some(5),
            request_needed: true,
        }));
    app.client.tick();
    assert!(lock(&created_specs).is_empty());
    assert!(
        app.client
            .snapshot_ref()
            .chat_invites
            .as_ref()
            .and_then(|s| s.error.as_ref())
            .is_some()
    );

    // 3. Create valid limited + expiring invite link.
    app.client
        .dispatch(ClientCommand::CreateInviteLink(CreateInviteLinkSpec {
            chat: group,
            title: Some("Launch Team".into()),
            expire_date: Some(1_700_086_400),
            usage_limit: Some(10),
            request_needed: false,
        }));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().chat_invites.as_ref().is_some_and(|s| {
            !s.busy
                && s.active_links
                    .iter()
                    .any(|l| l.link == "https://t.me/+teaminvite")
        })
    }));

    // 4. Revoking primary permanent link handles ExportedChatInviteReplaced cleanly.
    app.client
        .dispatch(ClientCommand::EditInviteLink(EditInviteLinkSpec {
            chat: group,
            link: "https://t.me/+primary".into(),
            title: None,
            expire_date: None,
            usage_limit: None,
            request_needed: false,
            revoke: true,
        }));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().chat_invites.as_ref().is_some_and(|s| {
            !s.busy
                && s.active_links
                    .iter()
                    .any(|l| l.link == "https://t.me/+primary_v2")
                && s.revoked_links
                    .iter()
                    .any(|l| l.link == "https://t.me/+primary")
        })
    }));

    // 5. Deleting a revoked link removes it after server confirmation.
    app.client.dispatch(ClientCommand::DeleteRevokedInviteLink {
        chat: group,
        link: "https://t.me/+oldrevoked".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().chat_invites.as_ref().is_some_and(|s| {
            !s.busy
                && !s
                    .revoked_links
                    .iter()
                    .any(|l| l.link == "https://t.me/+oldrevoked")
        })
    }));
    assert_eq!(
        *lock(&deleted_links),
        vec!["https://t.me/+oldrevoked".to_owned()]
    );

    // 6. Failed approval keeps requester in pending list; retry succeeds and decrements total.
    app.client.dispatch(ClientCommand::DecideJoinRequest {
        chat: group,
        user_id: 801,
        decision: JoinRequestDecision::Approve,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_invites
            .as_ref()
            .is_some_and(|s| !s.busy && s.error.is_some())
    }));
    assert_eq!(
        app.client
            .snapshot_ref()
            .chat_invites
            .as_ref()
            .expect("invites")
            .pending_requests
            .len(),
        2
    );

    app.client.dispatch(ClientCommand::DecideJoinRequest {
        chat: group,
        user_id: 801,
        decision: JoinRequestDecision::Approve,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_invites
            .as_ref()
            .is_some_and(|s| !s.busy && s.pending_requests.len() == 1)
    }));

    // 7. Decline all remaining requests via hideAllChatJoinRequests.
    let review = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("remaining")
        .request_review();
    app.client.dispatch(ClientCommand::DecideAllJoinRequests {
        review,
        chat: group,
        link: None,
        decision: JoinRequestDecision::Decline,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_invites
            .as_ref()
            .is_some_and(|s| !s.busy && s.pending_requests.is_empty())
    }));
    assert_eq!(*lock(&bulk_decisions), vec![false]);
}

#[test]
fn invite_links_cursor_pagination_loads_second_pages_with_exact_cursors() {
    let invite_reqs = Arc::new(Mutex::new(Vec::<(bool, Option<i32>, Option<String>)>::new()));
    let importer_reqs = Arc::new(Mutex::new(Vec::<(i32, Option<(i64, i64)>)>::new()));

    let inv_dc = Arc::clone(&invite_reqs);
    let imp_dc = Arc::clone(&importer_reqs);

    let group = ChatId::Group(950);
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetExportedChatInvites::from_bytes(data) {
            lock(&inv_dc).push((req.revoked, req.offset_date, req.offset_link.clone()));
            if !req.revoked {
                let invites = if req.offset_link.is_none() {
                    vec![exported(
                        "https://t.me/+page1_active",
                        Some("Page 1"),
                        false,
                        true,
                        false,
                        None,
                        None,
                    )]
                } else {
                    vec![exported(
                        "https://t.me/+page2_active",
                        Some("Page 2"),
                        false,
                        false,
                        false,
                        None,
                        None,
                    )]
                };
                return Reply::Result(
                    types::messages::ExportedChatInvites {
                        count: 2,
                        invites,
                        users: vec![],
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::ExportedChatInvites {
                    count: 0,
                    invites: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetChatInviteImporters::from_bytes(data) {
            let offset_pair = match req.offset_user {
                enums::InputUser::InputUser(u) => Some((u.user_id, u.access_hash)),
                _ => None,
            };
            lock(&imp_dc).push((req.offset_date, offset_pair));
            if req.offset_date == 0 {
                return Reply::Result(
                    types::messages::ChatInviteImporters {
                        count: 2,
                        importers: vec![types::ChatInviteImporter {
                            requested: true,
                            via_chatlist: false,
                            user_id: 901,
                            date: 1_700_000_111,
                            about: Some("First requester".into()),
                            approved_by: None,
                        }],
                        users: vec![sample_user(901, "PageOneUser", 901_777)],
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::ChatInviteImporters {
                    count: 2,
                    importers: vec![types::ChatInviteImporter {
                        requested: true,
                        via_chatlist: false,
                        user_id: 902,
                        date: 1_700_000_222,
                        about: Some("Second requester".into()),
                        approved_by: None,
                    }],
                    users: vec![sample_user(902, "PageTwoUser", 902_888)],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    app.client.dispatch(ClientCommand::LoadChatInvites(group));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().chat_invites.as_ref().is_some_and(|s| {
            !s.loading && s.active_links.len() == 1 && s.pending_requests.len() == 1
        })
    }));
    let snap_p1 = app.client.snapshot_ref().chat_invites.clone().expect("p1");
    assert!(snap_p1.has_more_active);
    assert!(!snap_p1.has_more_revoked);
    assert!(snap_p1.has_more_requests);

    // Load page 2 of active links using cursor (date, link) from page 1.
    app.client.dispatch(ClientCommand::LoadMoreInviteLinks {
        chat: group,
        revoked: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_invites
            .as_ref()
            .is_some_and(|s| !s.loading_more && s.active_links.len() == 2)
    }));
    let snap_p2_links = app.client.snapshot_ref().chat_invites.clone().expect("p2");
    assert!(!snap_p2_links.has_more_active);

    // Load page 2 of pending join requests using cursor (date, cached InputUser) from page 1.
    app.client
        .dispatch(ClientCommand::LoadMoreJoinRequests { chat: group });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_invites
            .as_ref()
            .is_some_and(|s| !s.loading_more && s.pending_requests.len() == 2)
    }));
    let snap_p2_reqs = app
        .client
        .snapshot_ref()
        .chat_invites
        .clone()
        .expect("p2 reqs");
    assert!(!snap_p2_reqs.has_more_requests);

    assert!(lock(&invite_reqs).contains(&(
        false,
        Some(1_700_000_000),
        Some("https://t.me/+page1_active".to_owned()),
    )));
    assert_eq!(
        *lock(&importer_reqs),
        vec![(0, None), (1_700_000_111, Some((901, 901_777)))]
    );
}

fn requester_page(user_id: i64, date: i32, count: i32) -> Vec<u8> {
    types::messages::ChatInviteImporters {
        count,
        importers: vec![types::ChatInviteImporter {
            requested: true,
            via_chatlist: false,
            user_id,
            date,
            about: None,
            approved_by: None,
        }],
        users: vec![sample_user(user_id, "Requester", user_id * 10)],
    }
    .to_bytes()
}

#[test]
fn request_search_paginates_with_the_server_query_and_discards_superseded_replies() {
    let chat = ChatId::Group(951);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&calls);
    let mut app = SignedIn::new(move |data| {
        if GetExportedChatInvites::from_bytes(data).is_ok() {
            return Reply::Result(
                types::messages::ExportedChatInvites {
                    count: 0,
                    invites: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetChatInviteImporters::from_bytes(data) {
            assert!(req.requested && req.link.is_none());
            let cursor = match req.offset_user {
                enums::InputUser::InputUser(user) => Some((user.user_id, user.access_hash)),
                enums::InputUser::Empty(_) => None,
                _ => panic!("unexpected cursor"),
            };
            lock(&observed).push((req.q.clone(), req.offset_date, cursor));
            return match req.q.as_deref() {
                None => Reply::Result(requester_page(910, 10, 2)),
                Some("Ада") if cursor.is_none() => Reply::Result(requester_page(911, 11, 2)),
                Some("Ада") => Reply::Result(requester_page(912, 12, 2)),
                Some("old") => Reply::Hold,
                Some("next") => Reply::FlushOldestHeldResult(requester_page(913, 13, 2)),
                _ => panic!("unexpected search"),
            };
        }
        assert!(
            HideAllChatJoinRequests::from_bytes(data).is_err(),
            "bulk decision escaped the filter"
        );
        assert!(
            HideChatJoinRequest::from_bytes(data).is_err(),
            "decision for a stale row"
        );
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadChatInvites(chat));
    app.client.tick();
    let search = |query: &str| ClientCommand::SearchJoinRequests {
        chat,
        query: query.into(),
    };
    app.client.dispatch(search("old"));
    app.client.tick();
    app.client.dispatch(search(" Ада "));
    app.client.tick();
    app.client.dispatch(search("Ада"));
    app.client
        .dispatch(ClientCommand::LoadMoreJoinRequests { chat });
    app.client.tick();
    let state = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("filtered");
    assert_eq!(state.request_query, "Ада");
    assert_eq!(
        state
            .pending_requests
            .iter()
            .map(|row| row.user_id)
            .collect::<Vec<_>>(),
        [911, 912]
    );
    assert!(!state.has_more_requests && !state.loading && !state.loading_more);
    let review = state.request_review();
    app.client.dispatch(ClientCommand::DecideAllJoinRequests {
        review,
        chat,
        link: None,
        decision: JoinRequestDecision::Approve,
    });
    app.client.dispatch(ClientCommand::DecideJoinRequest {
        chat,
        user_id: 910,
        decision: JoinRequestDecision::Approve,
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::LoadChatInvites(chat));
    app.client.tick();
    let refreshed = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("refresh");
    assert_eq!(refreshed.request_query, "Ада");
    assert_eq!(refreshed.pending_requests.len(), 1);
    assert_eq!(refreshed.pending_requests[0].user_id, 911);
    assert!(refreshed.has_more_requests);

    app.client.dispatch(search("next"));
    app.client.tick();
    let state = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("new query");
    assert_eq!(state.request_query, "next");
    assert!(state.loading && state.pending_requests.is_empty());
    app.client.dispatch(search("  "));
    app.client.tick();
    let state = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("cleared");
    assert!(state.request_query.is_empty() && !state.loading);
    assert_eq!(state.pending_requests[0].user_id, 910);
    app.client.dispatch(ClientCommand::CloseChatInvites);
    app.client.dispatch(search("old"));
    app.client.tick();
    assert!(app.client.snapshot_ref().chat_invites.is_none());
    assert_eq!(
        *lock(&calls),
        [
            (None, 0, None),
            (Some("old".into()), 0, None),
            (Some("Ада".into()), 0, None),
            (Some("Ада".into()), 11, Some((911, 9110))),
            (Some("Ада".into()), 0, None),
            (Some("next".into()), 0, None),
            (None, 0, None),
        ]
    );
}

#[test]
fn invite_links_and_request_search_cross_a_full_page_without_duplicate_rows() {
    let chat = ChatId::Group(952);
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetExportedChatInvites::from_bytes(data) {
            assert_eq!(req.limit, 50);
            let kind = if req.revoked { "revoked" } else { "active" };
            let indexes = if let Some(cursor) = req.offset_link {
                assert_eq!(cursor, format!("https://t.me/+{kind}50"));
                assert_eq!(req.offset_date, Some(1_700_000_000));
                50..=51
            } else {
                assert_eq!(req.offset_date, None);
                1..=50
            };
            let invites = indexes
                .map(|i| {
                    exported(
                        &format!("https://t.me/+{kind}{i}"),
                        None,
                        req.revoked,
                        false,
                        false,
                        None,
                        None,
                    )
                })
                .collect();
            return Reply::Result(
                types::messages::ExportedChatInvites {
                    count: 51,
                    invites,
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetChatInviteImporters::from_bytes(data) {
            assert!(req.requested && req.link.is_none());
            assert_eq!(req.limit, 50);
            let first = match req.q.as_deref() {
                None => 10_000,
                Some("Ada") => 20_000,
                _ => panic!("wrong search"),
            };
            let indexes = match req.offset_user {
                enums::InputUser::Empty(_) => 1..=50,
                enums::InputUser::InputUser(u) => {
                    assert_eq!((u.user_id, u.access_hash), (first + 50, (first + 50) * 10));
                    assert_eq!(req.offset_date, 1_700_000_050);
                    50..=51
                }
                _ => panic!("wrong cursor"),
            };
            let (importers, users) = indexes
                .map(|i| {
                    let user_id = first + i64::from(i);
                    (
                        types::ChatInviteImporter {
                            requested: true,
                            via_chatlist: false,
                            user_id,
                            date: 1_700_000_000 + i,
                            about: None,
                            approved_by: None,
                        },
                        sample_user(user_id, "Ada", user_id * 10),
                    )
                })
                .unzip();
            return Reply::Result(
                types::messages::ChatInviteImporters {
                    count: 51,
                    importers,
                    users,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadChatInvites(chat));
    app.client.tick();
    let page = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("first page");
    assert!(page.has_more_active && page.has_more_revoked && page.has_more_requests);
    for revoked in [false, true] {
        app.client
            .dispatch(ClientCommand::LoadMoreInviteLinks { chat, revoked });
        app.client.tick();
    }
    for first in [10_000, 20_000] {
        if first == 20_000 {
            app.client.dispatch(ClientCommand::SearchJoinRequests {
                chat,
                query: "Ada".into(),
            });
            app.client.tick();
        }
        app.client
            .dispatch(ClientCommand::LoadMoreJoinRequests { chat });
        app.client.tick();
        let page = app
            .client
            .snapshot_ref()
            .chat_invites
            .as_ref()
            .expect("second page");
        assert!(!page.has_more_active && !page.has_more_revoked && !page.has_more_requests);
        assert_eq!(page.active_links.len(), 51);
        assert_eq!(page.revoked_links.len(), 51);
        assert_eq!(page.active_links[50].link, "https://t.me/+active51");
        assert_eq!(page.revoked_links[50].link, "https://t.me/+revoked51");
        assert_eq!(page.pending_requests.len(), 51);
        assert_eq!(page.pending_requests[50].user_id, first + 51);
    }
}

#[test]
fn reviewing_the_last_visible_match_fetches_the_remaining_requests_for_that_search() {
    let chat = ChatId::Group(953);
    let mut approved = false;
    let mut app = SignedIn::new(move |data| {
        if GetExportedChatInvites::from_bytes(data).is_ok() {
            return Reply::Result(
                types::messages::ExportedChatInvites {
                    count: 0,
                    invites: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetChatInviteImporters::from_bytes(data) {
            if req.q.is_none() {
                assert!(!approved, "refresh lost the search");
                return Reply::Result(requester_page(700, 40, 2));
            }
            assert_eq!(req.q.as_deref(), Some("Ada"));
            assert_eq!(req.offset_date, 0);
            if approved {
                return Reply::Result(requester_page(702, 42, 1));
            }
            return Reply::Result(requester_page(701, 41, 2));
        }
        if let Ok(req) = HideChatJoinRequest::from_bytes(data) {
            assert!(req.approved && !approved);
            approved = true;
            return Reply::Result(enums::Updates::TooLong(types::UpdatesTooLong).to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadChatInvites(chat));
    app.client.tick();
    app.client.dispatch(ClientCommand::SearchJoinRequests {
        chat,
        query: "Ada".into(),
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::DecideJoinRequest {
        chat,
        user_id: 701,
        decision: JoinRequestDecision::Approve,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_invites
            .as_ref()
            .is_some_and(|page| !page.loading && !page.busy)
    }));
    let page = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("remaining match");
    assert_eq!(page.request_query, "Ada");
    assert_eq!(page.pending_requests.first().map(|r| r.user_id), Some(702));
    assert_eq!(page.pending_requests_total, 1);
    assert!(!page.has_more_requests);
}

#[test]
fn invite_decisions_never_expand_to_the_group_or_clear_a_reopened_queue() {
    const LINK: &str = "https://t.me/+workshop";
    let chat = ChatId::Group(955);
    let mut held = false;
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetExportedChatInvites::from_bytes(data) {
            let invites = if req.revoked {
                vec![]
            } else {
                vec![exported(
                    LINK,
                    Some("Workshop"),
                    false,
                    false,
                    true,
                    None,
                    None,
                )]
            };
            return Reply::Result(
                types::messages::ExportedChatInvites {
                    count: invites.len() as i32,
                    invites,
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetChatInviteImporters::from_bytes(data) {
            assert!(req.requested && req.q.is_none());
            return match req.link.as_deref() {
                Some(LINK) if req.offset_date == 0 => Reply::Result(requester_page(921, 21, 2)),
                Some(LINK) => {
                    assert_eq!(req.offset_date, 21);
                    Reply::Result(requester_page(922, 22, 2))
                }
                None if held => {
                    held = false;
                    Reply::FlushOldestHeldResult(
                        enums::Updates::TooLong(types::UpdatesTooLong).to_bytes(),
                    )
                }
                None => Reply::Result(requester_page(923, 23, 1)),
                _ => panic!("unknown invite"),
            };
        }
        if let Ok(req) = HideAllChatJoinRequests::from_bytes(data) {
            assert_eq!(req.link.as_deref(), Some(LINK));
            assert!(!req.approved);
            held = true;
            return Reply::Hold;
        }
        if HideChatJoinRequest::from_bytes(data).is_ok() {
            return Reply::Error(400, "CHAT_ADMIN_REQUIRED".into());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadChatInvites(chat));
    app.client.tick();
    app.client.dispatch(ClientCommand::ReviewInviteRequests {
        chat,
        link: Some(LINK.into()),
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::SearchJoinRequests {
        chat,
        query: "late".into(),
    });
    app.client
        .dispatch(ClientCommand::LoadMoreJoinRequests { chat });
    app.client.tick();
    let rows = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("invite");
    assert_eq!(rows.request_link.as_deref(), Some(LINK));
    assert_eq!(rows.pending_requests.len(), 2);
    assert_eq!(rows.pending_requests[1].user_id, 922);
    assert!(!rows.has_more_requests);
    let old = rows.request_review();
    let decide = |link, review| ClientCommand::DecideAllJoinRequests {
        chat,
        link,
        review,
        decision: JoinRequestDecision::Decline,
    };
    app.client.dispatch(decide(None, old));
    app.client.dispatch(ClientCommand::ReviewInviteRequests {
        chat,
        link: Some(LINK.into()),
    });
    app.client.tick();
    app.client
        .dispatch(ClientCommand::LoadMoreJoinRequests { chat });
    app.client.tick();
    let current = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("refresh")
        .request_review();
    assert_eq!((old.loaded, old.total), (current.loaded, current.total));
    assert_ne!(old, current);
    app.client.dispatch(decide(Some(LINK.into()), old));
    assert!(
        !app.client
            .snapshot_ref()
            .chat_invites
            .as_ref()
            .expect("stale")
            .busy
    );
    app.client.dispatch(decide(Some(LINK.into()), current));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .chat_invites
            .as_ref()
            .expect("pending")
            .busy
    );
    app.client.dispatch(ClientCommand::CloseChatInvites);
    app.client.dispatch(ClientCommand::LoadChatInvites(chat));
    app.client.tick();
    let queue = app
        .client
        .snapshot_ref()
        .chat_invites
        .as_ref()
        .expect("reopened");
    assert!(queue.request_link.is_none());
    assert_eq!(queue.pending_requests[0].user_id, 923);
    app.client.dispatch(ClientCommand::DecideJoinRequest {
        chat,
        user_id: 923,
        decision: JoinRequestDecision::Approve,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().chat_invites.is_none());
}
