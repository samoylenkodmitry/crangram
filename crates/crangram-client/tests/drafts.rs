//! Exercises Telegram addressing and draft storage without a session or network.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

use crangram_client::{ChatId, client::DraftTarget, storage};
use crangram_tl::api::{enums, types};
use cranpose_services::{
    BlobStore, BlobStoreError, clear_platform_blob_store, set_platform_blob_store,
};

const FORUM: ChatId = ChatId::Channel(700);

fn peer() -> enums::InputPeer {
    enums::InputPeer::Channel(types::InputPeerChannel {
        channel_id: 700,
        access_hash: 0,
    })
}

#[test]
fn saves_and_clears_use_the_topic_root_only_in_topics() {
    for text in ["draft\n  ", ""] {
        let topic = DraftTarget {
            chat: FORUM,
            topic_id: Some(42),
        };
        let request = topic
            .cloud_request(peer(), text.into())
            .expect("topic update");
        assert_eq!(request.message, text);
        let Some(enums::InputReplyTo::Message(header)) = request.reply_to else {
            panic!("missing topic header");
        };
        assert_eq!(header.reply_to_msg_id, 42);
        assert_eq!(header.top_msg_id, Some(42));
        let parent = DraftTarget {
            chat: FORUM,
            topic_id: None,
        };
        let request = parent
            .cloud_request(peer(), text.into())
            .expect("chat update");
        assert!(request.reply_to.is_none());
        assert_eq!(request.message, text);
    }
}

#[test]
fn secret_chats_and_invalid_topics_never_produce_a_cloud_request() {
    for (chat, topic_id) in [
        (ChatId::Secret(8), None),
        (ChatId::Group(7), Some(42)),
        (FORUM, Some(0)),
        (FORUM, Some(-1)),
    ] {
        let target = DraftTarget { chat, topic_id };
        assert!(target.cloud_request(peer(), "local".into()).is_none());
    }
}

#[derive(Default)]
struct DraftStore(Mutex<BTreeMap<String, Vec<u8>>>);

impl BlobStore for DraftStore {
    fn read(&self, namespace: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        assert_eq!(namespace, storage::STORE_NAMESPACE);
        Ok(self.0.lock().expect("read").get(key).cloned())
    }

    fn write(&self, namespace: &str, key: &str, data: &[u8]) -> Result<(), BlobStoreError> {
        assert_eq!(namespace, storage::STORE_NAMESPACE);
        self.0
            .lock()
            .expect("write")
            .insert(key.into(), data.into());
        Ok(())
    }

    fn remove(&self, namespace: &str, key: &str) -> Result<(), BlobStoreError> {
        assert_eq!(namespace, storage::STORE_NAMESPACE);
        self.0.lock().expect("remove").remove(key);
        Ok(())
    }

    fn list_keys(&self, namespace: &str) -> Result<Vec<String>, BlobStoreError> {
        assert_eq!(namespace, storage::STORE_NAMESPACE);
        Ok(self.0.lock().expect("list").keys().cloned().collect())
    }
}

#[test]
fn topic_storage_preserves_legacy_drafts_whitespace_and_sibling_topics_until_logout() {
    let store = Arc::new(DraftStore::default());
    let forum = FORUM.stable_key();
    let other = ChatId::Channel(701).stable_key();
    let mut legacy = b"CGDR\x01\x01\0\0\0".to_vec();
    legacy.extend_from_slice(&forum.to_le_bytes());
    legacy.extend_from_slice(b"\x05\0\0\0hello");
    store
        .write(storage::STORE_NAMESPACE, storage::DRAFTS_KEY, &legacy)
        .expect("seed CGDR v1");
    set_platform_blob_store(store);
    let parent = HashMap::from([(forum, String::from("hello"))]);
    assert_eq!(storage::load_drafts().expect("old chat"), parent);
    assert!(
        storage::load_topic_drafts()
            .expect("first upgrade")
            .is_empty()
    );
    let mut topics = storage::TopicDrafts::from([
        ((forum, 42), " one\t".into()),
        ((forum, 61), " 🦀\n  ".into()),
        ((other, 42), "\n  ".into()),
    ]);
    storage::save_topic_drafts(&topics).expect("save topics");
    storage::save_drafts(&parent).expect("save parent");
    assert_eq!(storage::load_topic_drafts().expect("reload"), topics);
    topics.remove(&(forum, 42));
    storage::save_topic_drafts(&topics).expect("clear one");
    assert_eq!(storage::load_drafts().expect("parent"), parent);
    assert_eq!(storage::load_topic_drafts().expect("siblings"), topics);
    storage::clear_drafts().expect("logout");
    assert!(storage::load_drafts().expect("logged out").is_empty());
    assert!(storage::load_topic_drafts().expect("logged out").is_empty());
    clear_platform_blob_store();
}

#[test]
fn general_keeps_a_local_topic_draft_without_replying_to_message_one() {
    let general = DraftTarget {
        chat: FORUM,
        topic_id: Some(1),
    };
    assert!(matches!(
        general.command("text".into()),
        crangram_client::ClientCommand::SaveTopicDraft { topic_id: 1, .. }
    ));
    let draft = general.cloud_request(peer(), "text".into()).expect("draft");
    assert!(draft.reply_to.is_none());
}

#[test]
fn the_composer_and_uploads_agree_on_direct_posts_and_nested_replies() {
    for (topic_id, parent, destination, root) in [
        (Some(1), None, None, None),
        (Some(1), Some(83), Some(83), None),
        (Some(42), None, Some(42), None),
        (Some(42), Some(42), Some(42), None),
        (Some(42), Some(83), Some(83), Some(42)),
        (None, Some(83), Some(83), None),
        (None, None, None, None),
    ] {
        let target = DraftTarget {
            chat: FORUM,
            topic_id,
        };
        assert_eq!(target.upload_reply_ids(parent), (destination, root));
        match (target.reply_header(parent), destination) {
            (Some(enums::InputReplyTo::Message(header)), Some(id)) => {
                assert_eq!(i64::from(header.reply_to_msg_id), id);
                assert_eq!(header.top_msg_id, root);
            }
            (None, None) => {}
            _ => panic!("unexpected reply destination"),
        }
    }
}
