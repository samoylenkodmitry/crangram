//! Shared dialogs for client tests against the in-memory data center.
use crangram_client::ClientCommand;
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, types},
};

use super::{
    forum::{self, FORUM},
    support::{CHAT, SignedIn},
};
pub(super) fn deliver(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::PinDialog {
        chat: CHAT,
        pinned: true,
    });
    app.client.tick();
}

pub(super) fn settings(mute_until: i32) -> types::PeerNotifySettings {
    types::PeerNotifySettings {
        mute_until: Some(mute_until),
        show_previews: None,
        silent: None,
        ios_sound: None,
        android_sound: None,
        other_sound: None,
        stories_muted: None,
        stories_hide_sender: None,
        stories_ios_sound: None,
        stories_android_sound: None,
        stories_other_sound: None,
    }
}

pub(super) fn forum_peer() -> enums::Peer {
    enums::Peer::Channel(types::PeerChannel { channel_id: FORUM })
}

pub(super) fn forum_dialogs() -> types::messages::Dialogs {
    let mut wire = TlWriter::new();
    wire.write_u32(types::Channel::CONSTRUCTOR_ID);
    // A forum supergroup with an access hash.
    wire.write_u32((1 << 30) | (1 << 8) | (1 << 13));
    wire.write_u32(0);
    wire.write_i64(FORUM);
    wire.write_i64(123);
    wire.write_str("Forum");
    types::ChatPhotoEmpty.serialize_boxed(&mut wire);
    wire.write_i32(1);
    let dialog = types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: forum_peer(),
        top_message: 40,
        read_inbox_max_id: 39,
        read_outbox_max_id: 39,
        unread_count: 1,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
        unread_poll_votes_count: 0,
        notify_settings: settings(0),
        pts: None,
        draft: None,
        folder_id: Some(1),
        ttl_period: None,
    };
    types::messages::Dialogs {
        topics: None,
        dialogs: vec![enums::Dialog::Dialog(Box::new(dialog))],
        messages: vec![forum::message(40, 40, "History", Some(9))],
        users: vec![],
        chats: vec![enums::Chat::from_bytes(wire.as_slice()).expect("forum")],
    }
}
