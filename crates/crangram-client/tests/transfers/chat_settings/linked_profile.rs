//! A linked supergroup is shown as a group, even though its transport peer is a channel.
use super::{
    ChatId, ClientCommand, GetDialogs, GetFullChannel, Reply, SignedIn, TlDeserialize, TlSerialize,
    enums, sample_channel, sample_channel_full_reply, types,
};

pub(super) const NEWS: i64 = 702;
pub(super) const COMMENTS: i64 = 701;
pub(super) const NEWS_CHAT: ChatId = ChatId::Channel(NEWS);
pub(super) const GROUP_CHAT: ChatId = ChatId::Channel(COMMENTS);

pub(super) fn dialogs() -> Vec<u8> {
    let mut page = super::super::dialogs::forum_dialogs();
    page.messages.clear();
    page.chats = vec![
        sample_channel(NEWS, 70200, "News", true, false, None),
        sample_channel(COMMENTS, 70100, "Readers", false, true, None),
    ];
    page.dialogs = [NEWS, COMMENTS]
        .into_iter()
        .map(|channel_id| {
            let mut row = page.dialogs[0].clone();
            if let enums::Dialog::Dialog(d) = &mut row {
                d.peer = enums::Peer::Channel(types::PeerChannel { channel_id });
                d.folder_id = None;
            }
            row
        })
        .collect();
    enums::messages::Dialogs::Dialogs(Box::new(page)).to_bytes()
}

pub(super) fn detail(id: i64, linked: Option<i64>) -> types::messages::ChatFull {
    let channel = id == NEWS;
    let data = sample_channel_full_reply(
        id,
        id * 100,
        if channel { "News" } else { "Readers" },
        "",
        channel,
        !channel,
        false,
    );
    let mut result = types::messages::ChatFull::from_bytes(&data).expect("channel detail");
    if let enums::ChatFull::ChannelFull(full) = &mut result.full_chat {
        full.linked_chat_id = linked;
    }
    result
}

#[test]
fn a_linked_supergroup_shows_members_and_a_linked_channel() {
    let mut app = SignedIn::new(|query| {
        if GetDialogs::from_bytes(query).is_ok_and(|req| req.folder_id != Some(1)) {
            return Reply::Result(dialogs());
        }
        if GetFullChannel::from_bytes(query).is_ok() {
            return Reply::Result(detail(COMMENTS, Some(NEWS)).to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    app.client
        .dispatch(ClientCommand::OpenChat(Some(GROUP_CHAT)));
    app.client.dispatch(ClientCommand::OpenChatInfo(GROUP_CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| !i.loading)
    }));
    let snapshot = app.client.snapshot_ref();
    let info = snapshot.chat_info.as_ref().expect("supergroup");
    assert!(
        !info.is_channel,
        "supergroup members were labelled subscribers"
    );
    assert_eq!(info.linked_chat_id, Some(NEWS_CHAT));
    assert_eq!(info.linked_chat_title.as_deref(), Some("News"));
    assert!(
        !snapshot.has_discussion,
        "a linked group must not open itself"
    );
}

#[test]
fn rejected_and_malformed_leave_replies_keep_the_group_and_its_membership() {
    use crangram_client::model::ChannelMembershipAction;
    use crangram_tl::api::functions::channels::LeaveChannel;

    let mut reject = true;
    let mut app = SignedIn::new(move |query| {
        if GetDialogs::from_bytes(query).is_ok_and(|req| req.folder_id != Some(1)) {
            return Reply::Result(dialogs());
        }
        if GetFullChannel::from_bytes(query).is_ok() {
            return Reply::Result(detail(COMMENTS, Some(NEWS)).to_bytes());
        }
        if LeaveChannel::from_bytes(query).is_ok() {
            return if std::mem::take(&mut reject) {
                Reply::Error(400, "USER_CREATOR".into())
            } else {
                Reply::Result(true.to_bytes())
            };
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    app.client
        .dispatch(ClientCommand::OpenChat(Some(GROUP_CHAT)));
    app.client.dispatch(ClientCommand::OpenChatInfo(GROUP_CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|info| !info.loading && info.is_member)
    }));
    for expected in ["Transfer ownership", "did not confirm"] {
        app.client.dispatch(ClientCommand::UpdateChannelMembership {
            chat: GROUP_CHAT,
            action: ChannelMembershipAction::Leave,
        });
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|message| message.contains(expected))
        }));
        let snapshot = app.client.snapshot_ref();
        assert_eq!(snapshot.active_chat, Some(GROUP_CHAT));
        assert!(
            snapshot
                .dialogs
                .iter()
                .any(|dialog| dialog.id == GROUP_CHAT)
        );
        assert!(snapshot.chat_info.as_ref().expect("profile").is_member);
    }
}
