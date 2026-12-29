//! Exercises creating, editing, deleting, and reordering chat folders,
//! inclusion/exclusion/pinned peer rules, server rejection safety, and live updates (`D01`).

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, FolderRule};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn};

fn dialog_filter_tl(id: i32, title: &str, groups: bool) -> enums::DialogFilter {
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
        include_peers: Vec::new(),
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

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetDialogFilters::from_bytes(body).is_ok() {
            return Reply::Result(
                types::messages::DialogFilters {
                    tags_enabled: false,
                    filters: vec![
                        enums::DialogFilter::Default(types::DialogFilterDefault),
                        dialog_filter_tl(2, "Work", true),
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
                            filter: Some(dialog_filter_tl(5, "News", false)),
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

    // 1. Validation rejects empty title or empty inclusion without sending an RPC.
    app.client.dispatch(ClientCommand::SaveFolder(FolderRule {
        id: 0,
        title: "   ".into(),
        contacts: true,
        ..FolderRule::default()
    }));
    app.client.tick();
    assert!(updated_filters.lock().expect("lock").is_empty());
    assert!(app.client.snapshot().folder_manager.error.is_some());

    // 2. Creating a new folder allocates id=3, normalizes disjoint pinned/include/exclude peers.
    app.client.dispatch(ClientCommand::SaveFolder(FolderRule {
        id: 0,
        title: " Friends ".into(),
        contacts: true,
        exclude_muted: true,
        pinned_peers: vec![CHAT],
        include_peers: vec![CHAT, ChatId::User(88)],
        exclude_peers: vec![CHAT, ChatId::User(99)],
        ..FolderRule::default()
    }));
    assert!(app.tick_until(|c| c.snapshot().folder_rules.len() == 2));
    let created = &app.client.snapshot().folder_rules[1];
    assert_eq!(created.id, 3);
    assert_eq!(created.title, "Friends");
    assert_eq!(created.pinned_peers, vec![CHAT]);
    assert_eq!(created.include_peers, vec![ChatId::User(88)]);
    assert_eq!(created.exclude_peers, vec![ChatId::User(99)]);

    // 3. Reorder error keeps [2, 3] intact; retry commits [3, 2].
    app.client
        .dispatch(ClientCommand::ReorderFolders(vec![3, 2]));
    assert!(app.tick_until(|c| {
        let m = &c.snapshot().folder_manager;
        !m.busy && m.error.is_some()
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

    // 4. Live UpdateDialogFilter + UpdateDialogFilterOrder syncs remote changes immediately.
    *remote_order_pending.lock().expect("lock") = true;
    app.client.dispatch(ClientCommand::SendText {
        chat: CHAT,
        text: "trigger folder updates".into(),
        entities: Vec::new(),
        reply_to_id: None,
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

    // 5. Deleting active folder resets active_folder_id back to 0 (All Chats).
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
