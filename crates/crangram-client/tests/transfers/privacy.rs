//! Account privacy rules and per-peer exceptions (`A06`) verified through public commands
//! against an in-memory MTProto data center.

use std::sync::{Arc, Mutex};

use crangram_client::{ClientCommand, PrivacyAudience, PrivacyRuleUpdate, PrivacySettingKind};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::account::{GetPrivacy, SetPrivacy},
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, first_name: &str, access_hash: i64) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: false,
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
        premium: false,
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
        first_name: Some(first_name.into()),
        last_name: None,
        username: None,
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

fn category(key: enums::InputPrivacyKey) -> PrivacySettingKind {
    match key {
        enums::InputPrivacyKey::PhoneNumber(_) => PrivacySettingKind::PhoneNumber,
        enums::InputPrivacyKey::AddedByPhone(_) => PrivacySettingKind::PhoneDiscovery,
        enums::InputPrivacyKey::StatusTimestamp(_) => PrivacySettingKind::LastSeen,
        enums::InputPrivacyKey::PhoneCall(_) => PrivacySettingKind::Calls,
        enums::InputPrivacyKey::ChatInvite(_) => PrivacySettingKind::Invites,
        enums::InputPrivacyKey::ProfilePhoto(_) => PrivacySettingKind::ProfilePhotos,
        enums::InputPrivacyKey::Forwards(_) => PrivacySettingKind::Forwards,
        enums::InputPrivacyKey::VoiceMessages(_) => PrivacySettingKind::VoiceMessages,
        enums::InputPrivacyKey::PhoneP2P(_) => PrivacySettingKind::CallPeerToPeer,
        enums::InputPrivacyKey::About(_) => PrivacySettingKind::Bio,
        enums::InputPrivacyKey::Birthday(_) => PrivacySettingKind::Birthday,
        enums::InputPrivacyKey::SavedMusic(_) => PrivacySettingKind::ProfileMusic,
        enums::InputPrivacyKey::StarGiftsAutoSave(_) => PrivacySettingKind::GiftDisplay,
        enums::InputPrivacyKey::NoPaidMessages(_) => PrivacySettingKind::FreeMessages,
    }
}

#[test]
fn privacy_loads_all_categories_preserves_cached_peers_rejects_unknown_and_syncs_updates() {
    let loaded_keys = Arc::new(Mutex::new(Vec::<PrivacySettingKind>::new()));
    let saved_rules = Arc::new(Mutex::new(Vec::<(PrivacySettingKind, Vec<String>)>::new()));

    let loaded_dc = Arc::clone(&loaded_keys);
    let saved_dc = Arc::clone(&saved_rules);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetPrivacy::from_bytes(data) {
            let kind = category(req.key);
            lock(&loaded_dc).push(kind);
            let (rules, users) = if kind == PrivacySettingKind::PhoneNumber {
                (
                    vec![
                        enums::PrivacyRule::PrivacyValueAllowUsers(types::PrivacyValueAllowUsers {
                            users: vec![901],
                        }),
                        enums::PrivacyRule::PrivacyValueAllowPremium(
                            types::PrivacyValueAllowPremium,
                        ),
                        enums::PrivacyRule::PrivacyValueDisallowAll(types::PrivacyValueDisallowAll),
                    ],
                    vec![sample_user(901, "TrustedFriend", 99_901)],
                )
            } else {
                (
                    vec![enums::PrivacyRule::PrivacyValueAllowContacts(
                        types::PrivacyValueAllowContacts,
                    )],
                    vec![],
                )
            };
            return Reply::Result(
                types::account::PrivacyRules {
                    rules,
                    chats: vec![],
                    users,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = SetPrivacy::from_bytes(data) {
            let kind = category(req.key);
            let tags: Vec<String> = req
                .rules
                .iter()
                .map(|r| match r {
                    enums::InputPrivacyRule::InputPrivacyValueAllowAll(_) => "allow_all".into(),
                    enums::InputPrivacyRule::InputPrivacyValueAllowContacts(_) => {
                        "allow_contacts".into()
                    }
                    enums::InputPrivacyRule::InputPrivacyValueDisallowAll(_) => {
                        "disallow_all".into()
                    }
                    enums::InputPrivacyRule::InputPrivacyValueAllowUsers(u) => {
                        let hashes: Vec<i64> = u
                            .users
                            .iter()
                            .filter_map(|iu| match iu {
                                enums::InputUser::InputUser(inner) => Some(inner.access_hash),
                                _ => None,
                            })
                            .collect();
                        format!("allow_users:{hashes:?}")
                    }
                    enums::InputPrivacyRule::InputPrivacyValueAllowChatParticipants(c) => {
                        format!("allow_chats:{:?}", c.chats)
                    }
                    enums::InputPrivacyRule::InputPrivacyValueDisallowChatParticipants(c) => {
                        format!("disallow_chats:{:?}", c.chats)
                    }
                    enums::InputPrivacyRule::InputPrivacyValueAllowPremium(_) => {
                        "allow_premium".into()
                    }
                    _ => "other".into(),
                })
                .collect();
            lock(&saved_dc).push((kind, tags));
            if kind == PrivacySettingKind::FreeMessages {
                return Reply::Result(
                    types::account::PrivacyRules {
                        rules: vec![
                            enums::PrivacyRule::PrivacyValueAllowContacts(
                                types::PrivacyValueAllowContacts,
                            ),
                            enums::PrivacyRule::PrivacyValueAllowUsers(
                                types::PrivacyValueAllowUsers { users: vec![901] },
                            ),
                            enums::PrivacyRule::PrivacyValueAllowChatParticipants(
                                types::PrivacyValueAllowChatParticipants { chats: vec![555] },
                            ),
                        ],
                        chats: vec![],
                        users: vec![],
                    }
                    .to_bytes(),
                );
            }
            let reply_rules = types::account::PrivacyRules {
                rules: vec![
                    enums::PrivacyRule::PrivacyValueAllowUsers(types::PrivacyValueAllowUsers {
                        users: vec![901],
                    }),
                    enums::PrivacyRule::PrivacyValueDisallowChatParticipants(
                        types::PrivacyValueDisallowChatParticipants { chats: vec![555] },
                    ),
                    enums::PrivacyRule::PrivacyValueAllowPremium(types::PrivacyValueAllowPremium),
                    enums::PrivacyRule::PrivacyValueAllowContacts(types::PrivacyValueAllowContacts),
                ],
                chats: vec![],
                users: vec![sample_user(901, "TrustedFriend", 99_901)],
            };
            return Reply::Result(reply_rules.to_bytes());
        }
        Reply::Silence
    });

    // 1. Load all categories.
    app.client.dispatch(ClientCommand::LoadPrivacySettings);
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().privacy_settings;
        !s.loading && s.entries.iter().all(|(_, v)| v.loaded)
    }));
    assert_eq!(lock(&loaded_keys).len(), PrivacySettingKind::ALL.len());
    let phone = Arc::new(
        app.client
            .snapshot_ref()
            .privacy_settings
            .rule(PrivacySettingKind::PhoneNumber)
            .expect("phone rule")
            .clone(),
    );
    assert_eq!(phone.audience, PrivacyAudience::Nobody);
    assert_eq!(phone.always_allow_users.len(), 1);
    assert_eq!(phone.always_allow_users[0].name, "TrustedFriend");
    assert!(phone.allow_premium);

    // 2. Saving with an unknown/unloaded user ID must be blocked with zero RPC (never drop or fabricate hash 0).
    app.client
        .dispatch(ClientCommand::SetPrivacySetting(PrivacyRuleUpdate {
            original: Arc::clone(&phone),
            kind: PrivacySettingKind::PhoneNumber,
            audience: PrivacyAudience::MyContacts,
            always_allow_users: vec![888_888],
            never_allow_users: vec![],
            always_allow_chats: vec![],
            never_allow_chats: vec![],
        }));
    app.client.tick();
    assert!(lock(&saved_rules).is_empty());
    assert!(app.client.snapshot_ref().privacy_settings.error.is_some());

    // 3. Saving with cached user 901 + chat exception 555 succeeds, preserves access_hash 99_901 AND allow_premium!
    app.client
        .dispatch(ClientCommand::SetPrivacySetting(PrivacyRuleUpdate {
            original: Arc::clone(&phone),
            kind: PrivacySettingKind::PhoneNumber,
            audience: PrivacyAudience::MyContacts,
            always_allow_users: vec![901],
            never_allow_users: vec![],
            always_allow_chats: vec![],
            never_allow_chats: vec![555],
        }));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().privacy_settings.saving));
    let saved = lock(&saved_rules);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].0, PrivacySettingKind::PhoneNumber);
    assert!(saved[0].1.contains(&"allow_users:[99901]".to_owned()));
    assert!(saved[0].1.contains(&"disallow_chats:[555]".to_owned()));
    assert!(saved[0].1.contains(&"allow_premium".to_owned()));
    assert!(saved[0].1.contains(&"allow_contacts".to_owned()));
    drop(saved);

    let updated = app
        .client
        .snapshot_ref()
        .privacy_settings
        .rule(PrivacySettingKind::PhoneNumber)
        .expect("updated phone rule")
        .clone();
    assert_eq!(updated.audience, PrivacyAudience::MyContacts);
    assert_eq!(updated.never_allow_chats.len(), 1);
    assert_eq!(updated.never_allow_chats[0].id, 555);

    // A delayed tap from the first editor must not undo the new exceptions.
    app.client
        .dispatch(ClientCommand::SetPrivacySetting(PrivacyRuleUpdate {
            original: phone,
            kind: PrivacySettingKind::PhoneNumber,
            audience: PrivacyAudience::Everybody,
            always_allow_users: vec![],
            never_allow_users: vec![],
            always_allow_chats: vec![],
            never_allow_chats: vec![],
        }));
    app.client.tick();
    assert_eq!(lock(&saved_rules).len(), 1);
    assert!(app.client.snapshot_ref().privacy_settings.error.is_some());

    for kind in PrivacySettingKind::ALL {
        if matches!(
            kind,
            PrivacySettingKind::PhoneNumber | PrivacySettingKind::PhoneDiscovery
        ) {
            continue;
        }
        let original = app
            .client
            .snapshot_ref()
            .privacy_settings
            .rule(kind)
            .expect("loaded rule");
        let exempt = kind == PrivacySettingKind::FreeMessages;
        app.client
            .dispatch(ClientCommand::SetPrivacySetting(PrivacyRuleUpdate {
                original: Arc::new(original.clone()),
                kind,
                audience: PrivacyAudience::MyContacts,
                always_allow_users: vec![901],
                never_allow_users: vec![],
                always_allow_chats: if exempt { vec![555] } else { vec![] },
                never_allow_chats: if exempt { vec![] } else { vec![555] },
            }));
        app.client.tick();
        assert!(app.tick_until(|c| !c.snapshot_ref().privacy_settings.saving));
        let submitted = lock(&saved_rules);
        let (sent_kind, rules) = submitted.last().expect("saved category");
        assert_eq!(*sent_kind, kind);
        if exempt {
            assert_eq!(
                rules,
                &["allow_contacts", "allow_users:[99901]", "allow_chats:[555]"]
            );
            let saved = app
                .client
                .snapshot_ref()
                .privacy_settings
                .rule(kind)
                .expect("fee exceptions");
            assert_eq!(saved.always_allow_chats[0].id, 555);
            assert_eq!(saved.always_allow_users[0].id, 901);
            continue;
        }
        assert_eq!(
            rules,
            &[
                "allow_users:[99901]",
                "disallow_chats:[555]",
                "allow_contacts"
            ]
        );
        let updated = app
            .client
            .snapshot_ref()
            .privacy_settings
            .rule(kind)
            .expect("updated rule");
        assert_eq!(updated.always_allow_users[0].id, 901);
        assert_eq!(updated.never_allow_chats[0].id, 555);
    }
    // Phone discovery has its own two-choice test. It permits no exceptions.
    assert_eq!(lock(&saved_rules).len(), PrivacySettingKind::ALL.len() - 1);
}

#[test]
fn privacy_cannot_overwrite_an_unloaded_category() {
    let mut app = SignedIn::new(|query| {
        assert!(
            SetPrivacy::from_bytes(query).is_err(),
            "unloaded privacy writes must never reach Telegram"
        );
        Reply::Silence
    });
    app.client
        .dispatch(ClientCommand::SetPrivacySetting(PrivacyRuleUpdate {
            original: Arc::default(),
            kind: PrivacySettingKind::PhoneNumber,
            audience: PrivacyAudience::Everybody,
            always_allow_users: vec![],
            never_allow_users: vec![],
            always_allow_chats: vec![],
            never_allow_chats: vec![],
        }));
    app.client.tick();
    let state = &app.client.snapshot_ref().privacy_settings;
    assert!(state.error.is_some());
    assert!(!state.saving);
}

#[test]
fn phone_discovery_updates_only_the_add_by_phone_rule() {
    let key = enums::PrivacyKey::AddedByPhone(types::PrivacyKeyAddedByPhone);
    let kind = PrivacySettingKind::from_tl(&key).expect("phone discovery");
    let writes = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&writes);
    let mut app = SignedIn::new(move |body| {
        let response = |rule| {
            Reply::Result(
                types::account::PrivacyRules {
                    rules: vec![rule],
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            )
        };
        if let Ok(req) = GetPrivacy::from_bytes(body) {
            return match req.key {
                enums::InputPrivacyKey::PhoneNumber(_) => response(
                    enums::PrivacyRule::PrivacyValueDisallowAll(types::PrivacyValueDisallowAll),
                ),
                _ => response(enums::PrivacyRule::PrivacyValueAllowAll(
                    types::PrivacyValueAllowAll,
                )),
            };
        }
        if let Ok(req) = SetPrivacy::from_bytes(body) {
            lock(&log).push(req);
            return response(enums::PrivacyRule::PrivacyValueAllowContacts(
                types::PrivacyValueAllowContacts,
            ));
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadPrivacySettings);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .privacy_settings
            .rule(kind)
            .is_some_and(|r| r.loaded)
    }));
    let state = &app.client.snapshot_ref().privacy_settings;
    let original = state.rule(kind).expect("discovery rule");
    assert_eq!(original.audience, PrivacyAudience::Everybody);
    let mut edit = PrivacyRuleUpdate {
        kind,
        original: Arc::new(original.clone()),
        audience: PrivacyAudience::Nobody,
        always_allow_users: vec![],
        never_allow_users: vec![],
        always_allow_chats: vec![],
        never_allow_chats: vec![],
    };
    app.client
        .dispatch(ClientCommand::SetPrivacySetting(edit.clone()));
    app.client.tick();
    assert!(app.client.snapshot_ref().privacy_settings.error.is_some());
    assert!(lock(&writes).is_empty());
    edit.audience = PrivacyAudience::MyContacts;
    app.client.dispatch(ClientCommand::SetPrivacySetting(edit));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .privacy_settings
            .rule(kind)
            .is_some_and(|r| r.audience == PrivacyAudience::MyContacts)
    }));
    let saved = lock(&writes);
    assert_eq!(saved.len(), 1);
    assert!(matches!(
        saved[0].key,
        enums::InputPrivacyKey::AddedByPhone(_)
    ));
    assert!(matches!(
        saved[0].rules.as_slice(),
        [enums::InputPrivacyRule::InputPrivacyValueAllowContacts(_)]
    ));
    assert_eq!(
        app.client
            .snapshot_ref()
            .privacy_settings
            .rule(PrivacySettingKind::PhoneNumber)
            .expect("number visibility")
            .audience,
        PrivacyAudience::Nobody
    );
}
