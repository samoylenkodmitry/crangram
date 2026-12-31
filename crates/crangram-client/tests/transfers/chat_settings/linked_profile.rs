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

/// A preview may contain just a photo-only peer or refer to a missing channel.
#[test]
fn limited_profiles_show_local_data_without_invalid_channel_requests() {
    use crangram_client::SharedMediaTab;
    use crangram_tl::api::functions::messages::Search;

    let unknown = ChatId::Channel(703);
    let mut app = SignedIn::new(|query| {
        if GetDialogs::from_bytes(query).is_ok_and(|req| req.folder_id != Some(1)) {
            let mut page = types::messages::Dialogs::from_bytes(&dialogs()).expect("dialogs");
            if let enums::Chat::Channel(group) = &mut page.chats[1] {
                group.min = true;
            }
            return Reply::Result(page.to_bytes());
        }
        if let Ok(req) = GetFullChannel::from_bytes(query)
            && let enums::InputChannel::InputChannel(peer) = req.channel
        {
            assert_eq!(peer.channel_id, NEWS, "invalid profile request");
            assert_eq!(peer.access_hash, NEWS * 100);
            return Reply::Result(detail(NEWS, None).to_bytes());
        }
        if let Ok(req) = Search::from_bytes(query)
            && let enums::InputPeer::Channel(peer) = req.peer
        {
            assert_eq!(peer.channel_id, NEWS, "invalid shared media request");
            assert_eq!(peer.access_hash, NEWS * 100);
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    for chat in [GROUP_CHAT, unknown] {
        app.client.dispatch(ClientCommand::OpenChatInfo(chat));
        app.client.tick();
        let info = app
            .client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .expect("profile");
        assert_eq!(info.chat, chat);
        assert!(info.extended.local_preview);
        assert!(
            !info.loading && !info.shared_loading,
            "missing channel access left a spinner"
        );
        if chat == GROUP_CHAT {
            assert_eq!(info.title, "Readers");
        }
        app.client.dispatch(ClientCommand::LoadSharedMedia {
            chat,
            tab: SharedMediaTab::Files,
        });
        app.client.tick();
        let info = app.client.snapshot_ref().chat_info.as_ref().expect("files");
        assert_eq!(info.active_tab, SharedMediaTab::Files);
        assert!(!info.shared_loading);
    }
    app.client.dispatch(ClientCommand::OpenChatInfo(NEWS_CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|info| info.chat == NEWS_CHAT && !info.loading)
    }));
}

#[test]
fn a_new_channel_record_restores_the_visible_profile_and_selected_tab() {
    use crangram_client::SharedMediaTab;
    use crangram_tl::api::functions::messages::Search;

    let chat = ChatId::Channel(703);
    let mut app = SignedIn::new(|query| {
        if GetDialogs::from_bytes(query).is_ok_and(|req| req.folder_id != Some(1)) {
            return Reply::Result(dialogs());
        }
        if let Ok(req) = GetFullChannel::from_bytes(query)
            && let enums::InputChannel::InputChannel(peer) = req.channel
        {
            assert_eq!(peer.channel_id, 703);
            assert_eq!(peer.access_hash, 70300);
            return Reply::Result(detail(703, Some(NEWS)).to_bytes());
        }
        if let Ok(req) = Search::from_bytes(query)
            && let enums::InputPeer::Channel(peer) = req.peer
        {
            assert_eq!(peer.channel_id, 703);
            assert_eq!(peer.access_hash, 70300);
            assert!(matches!(
                req.filter,
                enums::MessagesFilter::InputMessagesFilterDocument(_)
            ));
            return Reply::Result(super::super::support::history(&[]));
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    app.client.dispatch(ClientCommand::OpenChatInfo(chat));
    app.client.dispatch(ClientCommand::LoadSharedMedia {
        chat,
        tab: SharedMediaTab::Files,
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .expect("limited")
            .extended
            .local_preview
    );
    app.deliver(
        enums::Updates::Updates(Box::new(types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![sample_channel(703, 70300, "Readers", false, true, None)],
            date: 1_700_000_500,
            seq: 1,
        }))
        .to_bytes(),
    );
    assert!(
        app.tick_until(
            |c| c.snapshot_ref().chat_info.as_ref().is_some_and(|info| !info
                .extended
                .local_preview
                && !info.loading
                && !info.shared_loading)
        )
    );
    let info = app
        .client
        .snapshot_ref()
        .chat_info
        .as_ref()
        .expect("loaded");
    assert_eq!(info.chat, chat);
    assert_eq!(info.title, "Readers");
    assert_eq!(info.linked_chat_id, Some(NEWS_CHAT));
    assert_eq!(info.active_tab, SharedMediaTab::Files);
}

#[test]
fn a_missing_discussion_channel_fails_locally_without_a_raw_rpc_error() {
    use crangram_client::{DiscussionAction, DiscussionStatus, DiscussionTarget};

    let mut app = SignedIn::new(|query| {
        if GetDialogs::from_bytes(query).is_ok_and(|req| req.folder_id != Some(1)) {
            return Reply::Result(dialogs());
        }
        assert!(
            GetFullChannel::from_bytes(query).is_err(),
            "a missing peer reached Telegram"
        );
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    let target = DiscussionTarget {
        channel_id: 703,
        post_id: None,
    };
    let chat = ChatId::Channel(target.channel_id);
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    for topic_id in [None, Some(1), Some(34), None] {
        app.client
            .dispatch(ClientCommand::SelectForumTopic { chat, topic_id });
        app.client.dispatch(ClientCommand::RetryHistory);
        app.client.tick();
        let snapshot = app.client.snapshot_ref();
        assert_eq!(snapshot.active_forum_topic_id, topic_id);
        assert!(!snapshot.history_loading);
        assert_eq!(
            snapshot.history_error.as_deref(),
            Some("Channel unavailable")
        );
        app.client.dispatch(ClientCommand::DismissHistoryError);
        app.client.tick();
        assert!(app.client.snapshot_ref().history_error.is_none());
    }
    app.client
        .dispatch(ClientCommand::Discussion(target, DiscussionAction::Open));
    app.client.tick();
    let snapshot = app.client.snapshot_ref();
    assert_eq!(
        snapshot.discussion.as_ref().expect("discussion").status,
        DiscussionStatus::Failed("Channel unavailable".into())
    );
    assert!(snapshot.status_banner.is_none());
}

#[test]
fn a_channel_requests_public_gifts_only_with_its_own_peer() {
    use crangram_tl::api::functions::payments::{GetSavedStarGifts, GetStarGiftCollections};
    let mut app = SignedIn::new(|query| {
        if GetDialogs::from_bytes(query).is_ok_and(|req| req.folder_id != Some(1)) {
            return Reply::Result(dialogs());
        }
        if GetFullChannel::from_bytes(query).is_ok() {
            let mut result = detail(NEWS, None);
            if let enums::ChatFull::ChannelFull(full) = &mut result.full_chat {
                full.stargifts_count = Some(1);
            }
            return Reply::Result(result.to_bytes());
        }
        if let Ok(req) = GetStarGiftCollections::from_bytes(query) {
            assert!(
                matches!(req.peer,enums::InputPeer::Channel(p) if p.channel_id==NEWS && p.access_hash==70200)
            );
            return Reply::Result(
                types::payments::StarGiftCollections {
                    collections: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetSavedStarGifts::from_bytes(query) {
            assert!(
                matches!(req.peer,enums::InputPeer::Channel(p) if p.channel_id==NEWS && p.access_hash==70200)
            );
            assert!(req.exclude_unsaved);
            return Reply::Result(
                types::payments::SavedStarGifts {
                    count: 0,
                    chat_notifications_enabled: None,
                    gifts: vec![],
                    next_offset: None,
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    app.client.dispatch(ClientCommand::OpenChatInfo(NEWS_CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.gifts.is_some())
    }));
    for chat in [GROUP_CHAT, NEWS_CHAT] {
        app.client.dispatch(ClientCommand::LoadProfileGifts {
            chat,
            collection: None,
            page: crangram_client::StarsPage::Latest,
        });
    }
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .and_then(|i| i.extended.gifts.as_ref())
            .is_some_and(|g| {
                g.collection_phase == crangram_client::SearchPhase::Ready
                    && g.page.as_ref().is_some_and(|page| {
                        page.phase == crangram_client::SearchPhase::Ready && page.entries.is_empty()
                    })
            })
    }));
}
