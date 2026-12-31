//! The chat of the account with itself keeps its sign through live updates and searches.

use crangram_client::{ChatId, ClientCommand, DialogSummary};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages::GetDialogs, types},
};

use super::{
    dialogs::settings,
    support::{
        ACCOUNT, Reply, SignedIn,
        user::{UserRole, user_peer},
    },
};

const SAVED: ChatId = ChatId::User(ACCOUNT);

fn saved_dialog() -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: enums::Peer::User(types::PeerUser { user_id: ACCOUNT }),
        top_message: 1,
        read_inbox_max_id: 1,
        read_outbox_max_id: 1,
        unread_count: 0,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
        unread_poll_votes_count: 0,
        notify_settings: settings(0),
        pts: None,
        draft: None,
        folder_id: Some(0),
        ttl_period: None,
    }))
}

fn signed_in(dialogs: Vec<enums::Dialog>) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if GetDialogs::from_bytes(query).is_ok_and(|request| request.folder_id != Some(1)) {
            return Reply::Result(
                types::messages::Dialogs {
                    dialogs: dialogs.clone(),
                    messages: vec![],
                    topics: None,
                    chats: vec![],
                    users: vec![user_peer(ACCOUNT, 111, UserRole::FreeAccount)],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().connection.can_submit_message()));
    app
}

fn saved(app: &SignedIn) -> Option<&DialogSummary> {
    let dialogs = &app.client.snapshot_ref().dialogs;
    dialogs.iter().find(|dialog| dialog.id == SAVED)
}

fn go_online(app: &mut SignedIn) {
    let update = types::UpdateUserStatus {
        user_id: ACCOUNT,
        status: enums::UserStatus::Online(types::UserStatusOnline { expires: i32::MAX }),
    };
    app.deliver(
        types::UpdateShort {
            update: enums::Update::UserStatus(update),
            date: cranpose_services::unix_time_secs() as i32,
        }
        .to_bytes(),
    );
}

#[test]
fn the_saved_chat_keeps_its_sign_after_a_status_update_and_in_recent_searches() {
    let mut app = signed_in(vec![saved_dialog()]);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == SAVED)));
    assert!(saved(&app).is_some_and(DialogSummary::is_saved_messages));

    go_online(&mut app);
    app.client.tick();
    assert!(saved(&app).is_some_and(DialogSummary::is_saved_messages));

    app.client.dispatch(ClientCommand::OpenSearchChat(SAVED));
    app.client.tick();
    let recent = &app.client.snapshot_ref().recent_searches;
    assert!(recent[0].is_saved);
    assert_eq!(recent[0].detail, None);
}

#[test]
fn a_first_message_to_oneself_opens_the_saved_chat() {
    let mut app = signed_in(vec![]);
    app.deliver(
        types::UpdateShortMessage {
            out: true,
            mentioned: false,
            media_unread: false,
            silent: false,
            id: 9,
            user_id: ACCOUNT,
            message: "Packing list".to_owned(),
            pts: 1,
            pts_count: 1,
            date: cranpose_services::unix_time_secs() as i32,
            fwd_from: None,
            via_bot_id: None,
            reply_to: None,
            entities: None,
            ttl_period: None,
        }
        .to_bytes(),
    );
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == SAVED)));
    let chat = saved(&app).expect("the saved chat");
    assert_eq!(chat.title, "Saved Messages");
    assert!(chat.is_saved_messages());
}
