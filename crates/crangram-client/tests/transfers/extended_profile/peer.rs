//! Shared public profile fixture.
use super::{
    ChatId, ClientCommand, GetDialogs, GetFullUser, Reply, SignedIn, TlDeserialize, TlSerialize,
    enums, sample_dialog, sample_user, sample_user_full, types,
};

pub(super) const USER: i64 = 401;
pub(super) const CHAT: ChatId = ChatId::User(USER);

pub(super) fn profile_with(
    edit: impl Fn(&mut types::UserFull) + Send + 'static,
    mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static,
) -> SignedIn {
    let mut app = SignedIn::new(move |q| {
        if GetDialogs::from_bytes(q).is_ok_and(|req| req.folder_id != Some(1)) {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![sample_dialog(enums::Peer::User(types::PeerUser {
                        user_id: USER,
                    }))],
                    messages: vec![],
                    chats: vec![],
                    users: vec![sample_user(USER, 1001, "Alice", false, None, None)],
                    topics: None,
                }))
                .to_bytes(),
            );
        }
        if GetFullUser::from_bytes(q).is_ok() {
            let mut full = sample_user_full(USER, None, None, None, None, 0);
            edit(&mut full);
            return Reply::Result(
                types::users::UserFull {
                    full_user: full,
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        answer(q)
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|info| info.chat == CHAT && !info.loading)
    }));
    app
}
