use crangram_tl::{
    TlSerialize,
    api::{enums, types},
};

use super::{ACCOUNT, Reply};

pub(crate) fn account(premium: bool) -> Reply {
    Reply::Result(
        types::messages::Dialogs {
            dialogs: vec![],
            messages: vec![],
            chats: vec![],
            topics: None,
            users: vec![user_peer(
                ACCOUNT,
                111,
                if premium {
                    UserRole::PremiumAccount
                } else {
                    UserRole::FreeAccount
                },
            )],
        }
        .to_bytes(),
    )
}

pub(crate) enum UserRole {
    Contact,
    FreeAccount,
    PremiumAccount,
}

pub(crate) fn user_peer(id: i64, access_hash: i64, role: UserRole) -> enums::User {
    let is_self = !matches!(role, UserRole::Contact);
    let premium = matches!(role, UserRole::PremiumAccount);
    enums::User::User(Box::new(types::User {
        self_: is_self,
        contact: !is_self,
        mutual_contact: !is_self,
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
        premium,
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
        first_name: Some(if is_self { "Me".into() } else { "Bob".into() }),
        last_name: None,
        username: Some(if is_self { "me".into() } else { "bob".into() }),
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
