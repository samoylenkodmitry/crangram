//! The topic index need not have arrived before a link opens.
use crangram_client::{ChatId, ClientCommand, TelegramDeepLink, TopicHistory};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::{
    dialogs::{forum_dialogs, forum_peer},
    forum::FORUM,
    support::{Reply, SignedIn},
};

fn creation(id: i32) -> Vec<u8> {
    types::messages::Messages {
        messages: vec![enums::Message::Service(Box::new(types::MessageService {
            out: false,
            mentioned: false,
            media_unread: false,
            reactions_are_possible: false,
            silent: false,
            post: false,
            legacy: false,
            id,
            from_id: None,
            peer_id: forum_peer(),
            saved_peer_id: None,
            reply_to: None,
            date: 1,
            action: enums::MessageAction::TopicCreate(types::MessageActionTopicCreate {
                title_missing: false,
                title: "Training".into(),
                icon_color: 0,
                icon_emoji_id: None,
            }),
            reactions: None,
            ttl_period: None,
        }))],
        topics: vec![],
        chats: vec![],
        users: vec![],
    }
    .to_bytes()
}

fn cold_forum() -> SignedIn {
    let mut app = SignedIn::new(|query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut page = forum_dialogs();
            if let enums::Dialog::Dialog(dialog) = &mut page.dialogs[0] {
                dialog.folder_id = None;
            }
            return Reply::Result(page.to_bytes());
        }
        if let Ok(req) = functions::messages::GetHistory::from_bytes(query)
            && req.offset_id > 0
        {
            return Reply::Result(creation(88));
        }
        if let Ok(req) = functions::messages::GetReplies::from_bytes(query)
            && req.msg_id == 17
        {
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![super::forum::message(82, 1000, "Target", Some(17))],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .any(|row| row.id == ChatId::Channel(FORUM))
    );
    app
}

#[test]
fn private_topic_links_open_general_and_the_creation_message_before_pagination() {
    for id in [TopicHistory::GENERAL, 88] {
        let mut app = cold_forum();
        let chat = ChatId::Channel(FORUM);
        let link = TelegramDeepLink::forum_topic_url(chat, None, id).expect("forum address");
        app.client.dispatch(ClientCommand::OpenTelegramLink(link));
        app.client.tick();
        assert_eq!(app.client.snapshot().active_forum_topic_id, Some(id));
        assert_eq!(app.client.snapshot().active_chat, Some(chat));
        assert_eq!(app.client.snapshot().jump_target_message_id, None);
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat,
            topic_id: None,
        });
        app.client.tick();
        assert_eq!(app.client.snapshot().active_forum_topic_id, None);
    }
}

#[test]
fn nearby_creation_in_the_same_history_page_does_not_redirect_a_post() {
    let mut app = cold_forum();
    app.client.dispatch(ClientCommand::OpenTelegramLink(format!(
        "https://t.me/c/{FORUM}/89"
    )));
    app.client.tick();
    assert_eq!(
        app.client.snapshot().status_banner.as_deref(),
        Some("Message unavailable in this chat")
    );
    assert_eq!(app.client.snapshot().active_forum_topic_id, None);
}

#[test]
fn invalid_or_nonforum_addresses_cannot_be_shared() {
    for (chat, name, id) in [
        (ChatId::Group(12), None, 42),
        (ChatId::Channel(10), Some("bad/name"), 1),
        (ChatId::Channel(10), None, 0),
        (ChatId::Channel(0), None, 1),
    ] {
        assert_eq!(TelegramDeepLink::forum_topic_url(chat, name, id), None);
    }
}

#[test]
fn timed_topic_link_waits_for_the_matching_post_and_expires_with_the_jump() {
    use std::time::Duration;
    let chat = ChatId::Channel(FORUM);
    let mut app = cold_forum();
    let raw = format!("https://t.me/c/{FORUM}/17/82?t=1:23");
    app.client.dispatch(ClientCommand::OpenTelegramLink(raw));
    assert_eq!(app.client.snapshot().jump_media_time, None);
    assert!(app.tick_until(|c| c.snapshot_ref().jump_target_message_id == Some(82)));
    let at = Some(Duration::from_secs(83));
    assert_eq!(app.client.snapshot().jump_media_time, at);
    app.client.dispatch(ClientCommand::AcknowledgeJump {
        chat,
        message_id: 81,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot().jump_media_time, at);
    app.client.dispatch(ClientCommand::AcknowledgeJump {
        chat,
        message_id: 82,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot().jump_media_time, None);
    app.client.dispatch(ClientCommand::JumpToMessage {
        chat,
        message_id: 82,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot().jump_target_message_id, Some(82));
    assert_eq!(app.client.snapshot().jump_media_time, None);
}

#[test]
fn leaving_the_chat_cancels_a_timed_post_before_the_history_arrives() {
    let raw = format!("tg://privatepost?channel={FORUM}&thread=17&post=82&t=1m23s");
    let mut cancelled = cold_forum();
    cancelled
        .client
        .dispatch(ClientCommand::OpenTelegramLink(raw));
    cancelled.client.dispatch(ClientCommand::OpenChat(None));
    cancelled.client.tick();
    assert_eq!(cancelled.client.snapshot().jump_media_time, None);
    assert_eq!(cancelled.client.snapshot().active_chat, None);
}
