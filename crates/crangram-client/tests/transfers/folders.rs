//! Exercises creating, editing, deleting, and reordering chat folders,
//! inclusion/exclusion/pinned peer rules, missing-peer safety, server peer preservation,
//! server rejection safety, and live updates (`D01`).

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, FolderRule};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn};

fn dialog_filter_tl(
    id: i32,
    title: &str,
    groups: bool,
    include_peers: Vec<enums::InputPeer>,
) -> enums::DialogFilter {
    enums::DialogFilter::DialogFilter(Box::new(types::DialogFilter {
        contacts: !groups,
        non_contacts: false,
        groups,
        broadcasts: false,
        bots: false,
        exclude_muted: false,
        exclude_read: false,
        exclude_archived: true,
        title_noanimate: false,
        id,
        title: types::TextWithEntities {
            text: title.to_owned(),
            entities: Vec::new(),
        },
        emoticon: None,
        color: None,
        pinned_peers: Vec::new(),
        include_peers,
        exclude_peers: Vec::new(),
    }))
}

#[test]
fn folders_create_edit_reorder_delete_and_sync_live_updates() {
    let updated_filters = Arc::new(Mutex::new(Vec::<(i32, Option<enums::DialogFilter>)>::new()));
    let upd_dc = Arc::clone(&updated_filters);
    let reorder_calls = Arc::new(Mutex::new(Vec::<Vec<i32>>::new()));
    let ord_dc = Arc::clone(&reorder_calls);
    let fail_reorder = Arc::new(Mutex::new(true));
    let fail_ord_dc = Arc::clone(&fail_reorder);
    let remote_order_pending = Arc::new(Mutex::new(false));
    let rem_dc = Arc::clone(&remote_order_pending);

    // Peer 555 is ONLY present inside Telegram's DialogFilter (not in loaded users/chats):
    // renaming folder 2 must preserve its InputPeer (access_hash 99_555) rather than dropping it.
    let unloaded_peer = enums::InputPeer::User(types::InputPeerUser {
        user_id: 555,
        access_hash: 99_555,
    });
    let unloaded_peer_dc = unloaded_peer.clone();
    let known_chat_peer = enums::InputPeer::User(types::InputPeerUser {
        user_id: 77,
        access_hash: 77_001,
    });
    let known_chat_peer_dc = known_chat_peer.clone();

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetDialogFilters::from_bytes(body).is_ok() {
            return Reply::Result(
                types::messages::DialogFilters {
                    tags_enabled: false,
                    filters: vec![
                        enums::DialogFilter::Default(types::DialogFilterDefault),
                        dialog_filter_tl(
                            2,
                            "Work",
                            true,
                            vec![unloaded_peer_dc.clone(), known_chat_peer_dc.clone()],
                        ),
                    ],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::UpdateDialogFilter::from_bytes(body) {
            upd_dc.lock().expect("lock").push((req.id, req.filter));
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::UpdateDialogFiltersOrder::from_bytes(body) {
            ord_dc.lock().expect("lock").push(req.order);
            let mut fail = fail_ord_dc.lock().expect("lock");
            if *fail {
                *fail = false;
                return Reply::Error(400, "FILTER_ID_INVALID".to_owned());
            }
            return Reply::Result(true.to_bytes());
        }
        if functions::messages::SendMessage::from_bytes(body).is_ok()
            && *rem_dc.lock().expect("lock")
        {
            *rem_dc.lock().expect("lock") = false;
            return Reply::Update(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![
                        enums::Update::DialogFilter(types::UpdateDialogFilter {
                            id: 5,
                            filter: Some(dialog_filter_tl(5, "News", false, Vec::new())),
                        }),
                        enums::Update::DialogFilterOrder(types::UpdateDialogFilterOrder {
                            order: vec![5, 3, 2],
                        }),
                    ],
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_700_000_500,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().folder_rules.len() == 1));
    assert_eq!(app.client.snapshot().folder_rules[0].id, 2);
    assert_eq!(app.client.snapshot().folder_rules[0].title, "Work");
    assert_eq!(
        app.client.snapshot().folder_rules[0].include_peers,
        vec![ChatId::User(555), CHAT]
    );

    // 1. Validation rejects empty title without sending an RPC.
    app.client.dispatch(ClientCommand::SaveFolder(FolderRule {
        id: 0,
        title: "   ".into(),
        contacts: true,
        ..FolderRule::default()
    }));
    app.client.tick();
    assert!(updated_filters.lock().expect("lock").is_empty());
    assert!(app.client.snapshot().folder_editor.error.is_some());

    // 2. Unknown peer with no cached access_hash blocks the write cleanly (zero RPC sent).
    app.client.dispatch(ClientCommand::SaveFolder(FolderRule {
        id: 0,
        title: "MissingPeer".into(),
        contacts: true,
        include_peers: vec![ChatId::User(999_999)],
        ..FolderRule::default()
    }));
    app.client.tick();
    assert!(updated_filters.lock().expect("lock").is_empty());
    assert!(
        app.client
            .snapshot()
            .folder_editor
            .error
            .as_deref()
            .is_some_and(|e| e.contains("not loaded yet"))
    );

    // 3. Renaming existing folder 2 preserves the unloaded peer's InputPeer via folder_peer_cache.
    let original = Arc::new(app.client.snapshot().folder_rules.remove(0));
    let mut renamed = original.as_ref().clone();
    renamed.title = "Office".into();
    app.client.dispatch(ClientCommand::EditFolder {
        original: Arc::clone(&original),
        rule: renamed,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .folder_rules
            .first()
            .is_some_and(|f| f.title == "Office")
    }));
    {
        let sent = updated_filters.lock().expect("lock");
        let (sent_id, sent_filter) = sent.last().expect("rename RPC sent");
        assert_eq!(*sent_id, 2);
        match sent_filter.as_ref().expect("filter payload") {
            enums::DialogFilter::DialogFilter(f) => {
                assert_eq!(f.include_peers, vec![unloaded_peer, known_chat_peer]);
            }
            other => panic!("expected DialogFilter, got {other:?}"),
        }
    }

    // A second editor still holds the original name. Its stale request must not overwrite Office.
    let receipt = app
        .client
        .snapshot_ref()
        .folder_editor
        .saved
        .expect("confirmed edit");
    assert_eq!(receipt.id, 2);
    let mut stale = original.as_ref().clone();
    stale.exclude_read = true;
    app.client.dispatch(ClientCommand::EditFolder {
        original,
        rule: stale,
    });
    app.client.tick();
    let snap = app.client.snapshot_ref();
    assert!(
        snap.folder_editor
            .error
            .as_deref()
            .is_some_and(|err| err.contains("changed"))
    );
    assert!(!snap.folder_editor.busy);
    assert_eq!(snap.folder_editor.saved, Some(receipt));
    assert_eq!(snap.folder_rules[0].title, "Office");
    assert_eq!(updated_filters.lock().expect("lock").len(), 1);

    // 4. Creating a new folder allocates id=3 and normalizes disjoint pinned/include/exclude peers.
    app.client.dispatch(ClientCommand::SaveFolder(FolderRule {
        id: 0,
        title: " Friends ".into(),
        contacts: true,
        exclude_muted: true,
        pinned_peers: vec![CHAT],
        include_peers: vec![CHAT, ChatId::User(555)],
        exclude_peers: vec![CHAT],
        ..FolderRule::default()
    }));
    assert!(app.tick_until(|c| c.snapshot().folder_rules.len() == 2));
    let created = &app.client.snapshot().folder_rules[1];
    assert_eq!(created.id, 3);
    assert_eq!(created.title, "Friends");
    assert_eq!(created.pinned_peers, vec![CHAT]);
    assert_eq!(created.include_peers, vec![ChatId::User(555)]);
    assert!(created.exclude_peers.is_empty());

    // 5. Reorder error keeps [2, 3] intact; retry commits [3, 2].
    app.client
        .dispatch(ClientCommand::ReorderFolders(vec![3, 2]));
    assert!(app.tick_until(|c| {
        let e = &c.snapshot().folder_editor;
        !e.busy && e.error.is_some()
    }));
    let ids_before: Vec<i32> = app
        .client
        .snapshot()
        .folder_rules
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(ids_before, vec![2, 3]);

    app.client
        .dispatch(ClientCommand::ReorderFolders(vec![3, 2]));
    assert!(app.tick_until(|c| {
        c.snapshot()
            .folder_rules
            .iter()
            .map(|f| f.id)
            .collect::<Vec<_>>()
            == vec![3, 2]
    }));
    assert_eq!(reorder_calls.lock().expect("lock").len(), 2);

    // 6. Live UpdateDialogFilter + UpdateDialogFilterOrder syncs remote changes immediately.
    *remote_order_pending.lock().expect("lock") = true;
    app.client.dispatch(ClientCommand::SendText {
        chat: CHAT,
        text: "trigger folder updates".into(),
        entities: Vec::new(),
        reply_to_id: None,
        preview: crangram_client::LinkPreview::Automatic,
        quote: None,
        delivery_mode: crangram_client::SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .folder_rules
            .iter()
            .map(|f| f.id)
            .collect::<Vec<_>>()
            == vec![5, 3, 2]
    }));

    // 7. Deleting active folder resets active_folder_id back to 0 (All Chats).
    app.client.dispatch(ClientCommand::SelectFolder(3));
    app.client.tick();
    assert_eq!(app.client.snapshot().active_folder_id, 3);

    app.client.dispatch(ClientCommand::DeleteFolder(3));
    assert!(app.tick_until(|c| {
        c.snapshot().active_folder_id == 0
            && c.snapshot()
                .folder_rules
                .iter()
                .map(|f| f.id)
                .collect::<Vec<_>>()
                == vec![5, 2]
    }));
}

#[test]
fn saving_regular_and_shared_folders_keeps_their_server_appearance() {
    let title = types::TextWithEntities {
        text: "⭐ Work".to_owned(),
        entities: vec![enums::MessageEntity::CustomEmoji(
            types::MessageEntityCustomEmoji {
                offset: 0,
                length: 1,
                document_id: 801,
            },
        )],
    };
    let mut plain = dialog_filter_tl(2, "Work", true, vec![]);
    if let enums::DialogFilter::DialogFilter(rule) = &mut plain {
        rule.title = title.clone();
        rule.title_noanimate = true;
        rule.emoticon = Some("☕".into());
        rule.color = Some(0);
    }
    let shared = enums::DialogFilter::Chatlist(Box::new(types::DialogFilterChatlist {
        has_my_invites: true,
        title_noanimate: true,
        id: 3,
        title,
        emoticon: Some("🚀".into()),
        color: Some(-1),
        pinned_peers: vec![],
        include_peers: vec![enums::InputPeer::User(types::InputPeerUser {
            user_id: 77,
            access_hash: 77_001,
        })],
    }));
    let filters = types::messages::DialogFilters {
        tags_enabled: true,
        filters: vec![plain, shared],
    };
    let mut expected = Vec::new();
    for filter in &filters.filters {
        let mut edited = filter.clone();
        match &mut edited {
            enums::DialogFilter::DialogFilter(rule) => rule.exclude_read = true,
            enums::DialogFilter::Chatlist(rule) => rule.title.text.push('s'),
            _ => panic!("custom folder"),
        }
        expected.push(edited.to_bytes());
    }
    let writes = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&writes);
    let mut app = SignedIn::new(move |query| {
        if functions::messages::GetDialogFilters::from_bytes(query).is_ok() {
            return Reply::Result(filters.to_bytes());
        }
        if let Ok(req) = functions::messages::UpdateDialogFilter::from_bytes(query) {
            sent.lock()
                .expect("writes")
                .push(req.filter.expect("edit").to_bytes());
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().folder_rules.len() == 2));
    let initial = app.client.snapshot();
    assert!(initial.folder_editor.tags_enabled);
    assert_eq!(
        initial.folder_rules[0].appearance.tag(),
        Some(crangram_client::FolderTagColor::Red)
    );
    assert_eq!(
        initial.folder_rules[1].appearance.tag(),
        Some(crangram_client::FolderTagColor::Hidden)
    );
    for (index, mut rule) in initial.folder_rules.into_iter().enumerate() {
        if rule.is_chatlist {
            rule.title.push('s');
        } else {
            rule.exclude_read = true;
        }
        app.client.dispatch(ClientCommand::SaveFolder(rule));
        assert!(app.tick_until(|c| {
            let editor = &c.snapshot_ref().folder_editor;
            assert_eq!(editor.error, None);
            writes.lock().expect("writes").len() > index && !editor.busy
        }));
    }
    assert_eq!(*writes.lock().expect("writes"), expected);
    let tabs = &app.client.snapshot_ref().folders;
    assert!(tabs.iter().any(|t| t.title == "☕ ⭐ Work"));
    assert!(tabs.iter().any(|t| t.title == "🚀 ⭐ Works"));
}

#[test]
fn all_chats_keeps_its_server_position_across_a_recount_and_a_rejected_move() {
    let mut decline = true;
    let mut app = SignedIn::new(move |data| {
        if functions::messages::GetDialogs::from_bytes(data).is_ok() {
            return super::support::user::account(true);
        }
        if functions::messages::GetDialogFilters::from_bytes(data).is_ok() {
            return Reply::Result(
                types::messages::DialogFilters {
                    tags_enabled: false,
                    filters: vec![
                        dialog_filter_tl(2, "Work", true, vec![]),
                        enums::DialogFilter::Default(types::DialogFilterDefault),
                    ],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::UpdateDialogFiltersOrder::from_bytes(data) {
            assert_eq!(
                req.order,
                vec![0, 2],
                "the local Archive must stay out of the request"
            );
            return Reply::Result((!std::mem::take(&mut decline)).to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.folders.iter().map(|tab| tab.id).eq([2, 0])
            && snap.profile.as_ref().is_some_and(|p| p.premium)
    }));
    assert_eq!(app.client.snapshot_ref().active_folder_id, 2);
    app.client.dispatch(ClientCommand::SelectFolder(2));
    for rejected in [true, false] {
        app.client
            .dispatch(ClientCommand::ReorderFolders(vec![0, 1, 2, 0]));
        let expected = if rejected { [2, 0] } else { [0, 2] };
        assert!(app.tick_until(|c| {
            let snap = c.snapshot_ref();
            !snap.folder_editor.busy
                && snap.folder_editor.error.is_some() == rejected
                && snap.folders.iter().map(|tab| tab.id).eq(expected)
        }));
        assert_eq!(app.client.snapshot_ref().active_folder_id, 2);
    }
}

#[test]
fn folder_capacity_uses_the_signed_in_plan_before_submitting_a_change() {
    for premium in [false, true] {
        let mut app = SignedIn::new(move |data| {
            if functions::messages::GetDialogs::from_bytes(data).is_ok() {
                return super::support::user::account(premium);
            }
            if functions::help::GetAppConfig::from_bytes(data).is_ok() {
                return super::account_limits::config(&[
                    ("dialog_filters_limit_default", 1.0),
                    ("dialog_filters_limit_premium", 2.0),
                    ("dialogs_folder_pinned_limit_default", 1.0),
                    ("dialogs_folder_pinned_limit_premium", 3.0),
                ]);
            }
            if functions::messages::GetDialogFilters::from_bytes(data).is_ok() {
                return Reply::Result(
                    types::messages::DialogFilters {
                        tags_enabled: false,
                        filters: vec![dialog_filter_tl(2, "Work", true, vec![])],
                    }
                    .to_bytes(),
                );
            }
            if functions::messages::UpdateDialogFilter::from_bytes(data).is_ok() {
                assert!(premium, "a full folder list must not send a create request");
                return Reply::Result(true.to_bytes());
            }
            Reply::Silence
        });
        assert!(app.tick_until(|c| {
            let snap = c.snapshot_ref();
            snap.folder_rules.len() == 1
                && snap
                    .profile
                    .as_ref()
                    .is_some_and(|p| p.username.is_some() || p.premium)
        }));
        app.client.dispatch(ClientCommand::LoadAccountLimits);
        assert!(app.tick_until(
            |c| c.snapshot_ref().folder_editor.limits.pins == Some(if premium { 3 } else { 1 })
        ));
        app.client.dispatch(ClientCommand::SaveFolder(FolderRule {
            title: "Team".to_owned(),
            groups: true,
            ..Default::default()
        }));
        assert!(app.tick_until(|c| {
            let snap = c.snapshot_ref();
            if premium {
                snap.folder_rules.len() == 2
            } else {
                snap.folder_editor
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("folder limit"))
            }
        }));
    }
}

#[test]
fn folder_tag_edits_require_premium_and_server_confirmation() {
    use crangram_client::FolderTagColor;
    use functions::messages::{
        GetDialogFilters, GetDialogs, ToggleDialogFilterTags, UpdateDialogFilter,
    };
    for premium in [false, true] {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&sent);
        let mut reject = true;
        let mut reject_hide = true;
        let mut app = SignedIn::new(move |query| {
            if GetDialogs::from_bytes(query).is_ok() {
                return super::support::user::account(premium);
            }
            if GetDialogFilters::from_bytes(query).is_ok() {
                return Reply::Result(
                    types::messages::DialogFilters {
                        tags_enabled: false,
                        filters: vec![dialog_filter_tl(2, "Work", true, vec![])],
                    }
                    .to_bytes(),
                );
            }
            if let Ok(toggle) = ToggleDialogFilterTags::from_bytes(query) {
                assert!(premium);
                if std::mem::take(&mut reject) {
                    return Reply::Error(403, "PREMIUM_ACCOUNT_REQUIRED".into());
                }
                let accepted = toggle.enabled || !std::mem::take(&mut reject_hide);
                return Reply::Result(accepted.to_bytes());
            }
            if let Ok(change) = UpdateDialogFilter::from_bytes(query) {
                assert!(premium);
                let Some(enums::DialogFilter::DialogFilter(rule)) = change.filter else {
                    panic!("regular")
                };
                log.lock().expect("tag log").push(rule.color);
                return Reply::Result(true.to_bytes());
            }
            Reply::Silence
        });
        assert!(app.tick_until(|client| {
            client.snapshot_ref().folder_rules.len() == 1
                && client
                    .snapshot_ref()
                    .profile
                    .as_ref()
                    .is_some_and(|p| p.premium == premium)
        }));
        let mut edit = app.client.snapshot().folder_rules.remove(0);
        edit.appearance.select_tag(FolderTagColor::Red);
        app.client.dispatch(ClientCommand::SaveFolder(edit));
        app.client.tick();
        assert!(app.client.snapshot_ref().folder_editor.error.is_some());
        assert!(sent.lock().expect("tag log").is_empty());
        app.client.dispatch(ClientCommand::SetFolderTags(
            crangram_client::FolderTagVisibility::Show,
        ));
        app.client.tick();
        assert!(app.tick_until(|client| {
            let state = &client.snapshot_ref().folder_editor;
            !state.busy && state.error.is_some() && !state.tags_enabled
        }));
        if !premium {
            continue;
        }
        app.client.dispatch(ClientCommand::SetFolderTags(
            crangram_client::FolderTagVisibility::Show,
        ));
        assert!(app.tick_until(|c| c.snapshot_ref().folder_editor.tags_enabled));
        for color in [
            FolderTagColor::Red,
            FolderTagColor::Pink,
            FolderTagColor::Hidden,
        ] {
            let mut edit = app.client.snapshot().folder_rules.remove(0);
            edit.appearance.select_tag(color);
            app.client.dispatch(ClientCommand::SaveFolder(edit));
            assert!(app.tick_until(|client| {
                let s = client.snapshot_ref();
                s.folder_editor.tags_enabled
                    && !s.folder_editor.busy
                    && s.folder_rules[0].appearance.tag() == Some(color)
            }));
        }
        assert_eq!(*sent.lock().expect("tag log"), [Some(0), Some(6), Some(-1)]);
        app.client.dispatch(ClientCommand::SetFolderTags(
            crangram_client::FolderTagVisibility::Hide,
        ));
        app.client.tick();
        assert!(app.tick_until(|c| !c.snapshot_ref().folder_editor.busy
            && c.snapshot_ref().folder_editor.error.is_some()));
        assert!(
            app.client.snapshot_ref().folder_editor.tags_enabled,
            "a BoolFalse response must keep the last confirmed value"
        );
        app.client.dispatch(ClientCommand::SetFolderTags(
            crangram_client::FolderTagVisibility::Hide,
        ));
        assert!(app.tick_until(|c| {
            let state = &c.snapshot_ref().folder_editor;
            !state.tags_enabled && !state.busy && state.error.is_none()
        }));
    }
}
