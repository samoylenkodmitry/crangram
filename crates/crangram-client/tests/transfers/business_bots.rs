//! Exercise permission review and revocation with a simulated business account.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{BusinessBotsStatus as Status, ClientCommand};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::account, types},
};

use super::support::{
    Reply, SignedIn,
    user::{UserRole, user_peer},
};

const BOT: i64 = 401;

fn list(inverted: bool) -> Reply {
    let mut bot = user_peer(BOT, 197, UserRole::Contact);
    if let enums::User::User(b) = &mut bot {
        b.bot = true;
        b.bot_info_version = Some(1);
        b.first_name = Some("Bookings".into());
        b.username = Some("booking_bot".into());
    }
    Reply::Result(
        types::account::ConnectedBots {
            users: vec![bot, user_peer(304, 191, UserRole::Contact)],
            connected_bots: vec![types::ConnectedBot {
                bot_id: BOT,
                device: None,
                location: None,
                date: None,
                recipients: types::BusinessBotRecipients {
                    contacts: false,
                    non_contacts: false,
                    existing_chats: false,
                    new_chats: true,
                    exclude_selected: inverted,
                    users: None,
                    exclude_users: Some(vec![304]),
                },
                rights: types::BusinessBotRights {
                    reply: true,
                    read_messages: true,
                    delete_sent_messages: false,
                    delete_received_messages: false,
                    edit_name: false,
                    edit_bio: false,
                    edit_profile_photo: false,
                    edit_username: false,
                    view_gifts: false,
                    sell_gifts: false,
                    change_gift_settings: false,
                    transfer_and_upgrade_gifts: false,
                    transfer_stars: true,
                    manage_stories: false,
                },
            }],
        }
        .to_bytes(),
    )
}

fn state(app: &SignedIn) -> &crangram_client::BusinessBots {
    &app.client
        .snapshot_ref()
        .self_extended_profile
        .business_bots
}

fn load(app: &mut SignedIn) -> u64 {
    let previous = state(app).revision;
    app.client.dispatch(ClientCommand::LoadBusinessBots);
    assert!(app.tick_until(|c| {
        let page = &c.snapshot_ref().self_extended_profile.business_bots;
        page.status == Status::Ready && page.revision != previous
    }));
    state(app).revision
}

fn revoke(app: &mut SignedIn, revision: u64) {
    app.client
        .dispatch(ClientCommand::DisconnectBusinessBot { bot: BOT, revision });
    app.client.tick();
}

#[test]
fn permissions_and_exclusions_refresh_before_a_connection_can_be_removed_once() {
    let sent = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&sent);
    let mut reads = 0;
    let mut app = SignedIn::new(move |wire| {
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            reads += 1;
            if reads <= 2 {
                return list(reads == 2);
            }
            return Reply::Result(
                types::account::ConnectedBots {
                    users: vec![],
                    connected_bots: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(change) = account::UpdateConnectedBot::from_bytes(wire) {
            assert_eq!(reads, 2);
            assert!(change.deleted && change.rights.is_none());
            assert!(
                matches!(change.bot,enums::InputUser::InputUser(b) if b.user_id==BOT && b.access_hash==197)
            );
            assert!(change.recipients.users.is_none() && !change.recipients.exclude_selected);
            count.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(
                types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 0,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let old = load(&mut app);
    let row = &state(&app).entries[0];
    assert_eq!(row.name, "Bookings (@booking_bot)");
    assert!(row.can_disconnect);
    assert_eq!(row.audience, "new chats except Bob (@bob)");
    assert_eq!(row.permissions.len(), 3);
    assert!(row.permissions.contains(&"Transfer or spend your Stars"));
    let revision = load(&mut app);
    assert_eq!(
        state(&app).entries[0].audience,
        "All private chats except new chats, Bob (@bob)"
    );
    revoke(&mut app, old);
    assert_eq!(state(&app).status, Status::Ready);
    revoke(&mut app, revision);
    revoke(&mut app, revision);
    assert!(app.tick_until(|c| {
        let page = &c.snapshot_ref().self_extended_profile.business_bots;
        page.status == Status::Ready && page.entries.is_empty()
    }));
    assert_eq!(sent.load(Ordering::SeqCst), 1);
}

#[test]
fn an_unconfirmed_disconnect_requires_an_explicit_refresh() {
    let mut app = SignedIn::new(|wire| {
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            return list(false);
        }
        if account::UpdateConnectedBot::from_bytes(wire).is_ok() {
            return Reply::Error(400, "BOT_INVALID".into());
        }
        Reply::Silence
    });
    let revision = load(&mut app);
    revoke(&mut app, revision);
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.business_bots.status == Status::RefreshRequired
    ));
    revoke(&mut app, revision);
    assert_eq!(state(&app).status, Status::RefreshRequired);
    assert_eq!(state(&app).entries.len(), 1);
    assert_ne!(load(&mut app), revision);
}

fn lookup(eligible: bool) -> Reply {
    let mut bot = user_peer(BOT, 197, UserRole::Contact);
    if let enums::User::User(b) = &mut bot {
        b.bot = true;
        b.bot_business = eligible;
        b.bot_info_version = Some(1);
        b.first_name = Some("Bookings".into());
        b.username = Some("booking_bot".into());
    }
    Reply::Result(
        types::contacts::ResolvedPeer {
            peer: enums::Peer::User(types::PeerUser { user_id: BOT }),
            users: vec![bot, user_peer(304, 191, UserRole::Contact)],
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn empty_connections() -> Reply {
    Reply::Result(
        types::account::ConnectedBots {
            connected_bots: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

#[test]
fn a_lookup_checks_the_bot_then_one_grant_uses_only_the_approved_permissions() {
    use crangram_client::{
        BusinessAudience, BusinessBotGrant, BusinessBotPermission as Permission,
    };
    use crangram_tl::api::functions::contacts;
    let sent = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&sent);
    let mut app = SignedIn::new(move |wire| {
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            return if count.load(Ordering::SeqCst) == 0 {
                empty_connections()
            } else {
                list(false)
            };
        }
        if let Ok(find) = contacts::ResolveUsername::from_bytes(wire) {
            assert_eq!(find.username, "booking_bot");
            return lookup(true);
        }
        if let Ok(request) = account::UpdateConnectedBot::from_bytes(wire) {
            assert!(!request.deleted);
            assert!(
                matches!(request.bot,enums::InputUser::InputUser(u) if u.user_id==BOT && u.access_hash==197)
            );
            let target = request.recipients;
            assert!(target.contacts && target.exclude_selected);
            assert!(!target.non_contacts && !target.new_chats && !target.existing_chats);
            assert!(
                matches!(target.users.as_deref(),Some([enums::InputUser::InputUser(u)]) if u.user_id==304 && u.access_hash==191)
            );
            assert!(target.exclude_users.is_none());
            let rights = request.rights.expect("explicit rights");
            assert!(rights.reply && rights.read_messages);
            assert!(!rights.transfer_stars && !rights.view_gifts && !rights.manage_stories);
            assert!(
                !rights.delete_sent_messages
                    && !rights.delete_received_messages
                    && !rights.edit_bio
                    && !rights.edit_name
            );
            assert!(
                !rights.edit_username
                    && !rights.edit_profile_photo
                    && !rights.sell_gifts
                    && !rights.change_gift_settings
                    && !rights.transfer_and_upgrade_gifts
            );
            count.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(
                types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 0,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let revision = load(&mut app);
    app.client.dispatch(ClientCommand::FindBusinessBot {
        username: " @booking_bot ".into(),
        revision,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .self_extended_profile
            .business_bots
            .candidate
            .is_some()
    }));
    let bots = state(&app);
    let candidate = bots.candidate.as_ref().expect("bot");
    assert_eq!(candidate.name, "Bookings (@booking_bot)");
    let grant = BusinessBotGrant {
        revision: bots.revision,
        bot: BOT,
        audience: BusinessAudience {
            contacts: true,
            exclude_selected: true,
            users: vec![304],
            ..Default::default()
        },
        permissions: [Permission::Reply, Permission::ReadMessages].into(),
    };
    for invalid in [
        BusinessBotGrant {
            revision,
            ..grant.clone()
        },
        BusinessBotGrant {
            bot: 304,
            ..grant.clone()
        },
        BusinessBotGrant {
            audience: BusinessAudience::default(),
            ..grant.clone()
        },
    ] {
        app.client
            .dispatch(ClientCommand::ConnectBusinessBot(invalid));
        app.client.tick();
        assert_eq!(state(&app).status, Status::Ready);
    }
    assert_eq!(sent.load(Ordering::SeqCst), 0);
    app.client
        .dispatch(ClientCommand::ConnectBusinessBot(grant.clone()));
    app.client
        .dispatch(ClientCommand::ConnectBusinessBot(grant));
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .self_extended_profile
            .business_bots
            .entries
            .is_empty()
    }));
    assert!(state(&app).candidate.is_none());
    assert_eq!(sent.load(Ordering::SeqCst), 1);
}

#[test]
fn a_regular_bot_cannot_be_connected_and_a_refresh_invalidates_an_eligible_candidate() {
    use crangram_tl::api::functions::contacts;
    let mut app = SignedIn::new(|wire| {
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            return empty_connections();
        }
        if let Ok(find) = contacts::ResolveUsername::from_bytes(wire) {
            return lookup(find.username == "booking_bot");
        }
        assert!(account::UpdateConnectedBot::from_bytes(wire).is_err());
        Reply::Silence
    });
    let revision = load(&mut app);
    app.client.dispatch(ClientCommand::FindBusinessBot {
        username: "other".into(),
        revision,
    });
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.business_bots.status == Status::Unavailable
    ));
    assert!(state(&app).candidate.is_none());
    app.client.dispatch(ClientCommand::FindBusinessBot {
        username: "booking_bot".into(),
        revision,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .self_extended_profile
            .business_bots
            .candidate
            .is_some()
    }));
    load(&mut app);
    assert!(state(&app).candidate.is_none());
}

#[test]
fn an_existing_business_connection_cannot_be_replaced_by_a_fresh_lookup() {
    use crangram_tl::api::functions::contacts;
    let mut app = SignedIn::new(|wire| {
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            return list(false);
        }
        assert!(contacts::ResolveUsername::from_bytes(wire).is_err());
        assert!(account::UpdateConnectedBot::from_bytes(wire).is_err());
        Reply::Silence
    });
    let revision = load(&mut app);
    app.client.dispatch(ClientCommand::FindBusinessBot {
        username: "another_bot".into(),
        revision,
    });
    app.client.tick();
    assert_eq!(state(&app).status, Status::Ready);
    assert_eq!(state(&app).entries[0].id, BOT);
    assert!(state(&app).candidate.is_none());
}

#[test]
fn the_user_returned_for_the_requested_name_must_be_the_eligible_bot() {
    use crangram_tl::api::functions::contacts;
    let mut app = SignedIn::new(|wire| {
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            return empty_connections();
        }
        if contacts::ResolveUsername::from_bytes(wire).is_ok() {
            let Reply::Result(body) = lookup(true) else {
                panic!("lookup")
            };
            let mut result = types::contacts::ResolvedPeer::from_bytes(&body).expect("peer");
            result.peer = enums::Peer::User(types::PeerUser { user_id: 304 });
            return Reply::Result(result.to_bytes());
        }
        assert!(account::UpdateConnectedBot::from_bytes(wire).is_err());
        Reply::Silence
    });
    let revision = load(&mut app);
    app.client.dispatch(ClientCommand::FindBusinessBot {
        username: "customer".into(),
        revision,
    });
    assert!(app.tick_until(
        |c| c.snapshot_ref().self_extended_profile.business_bots.status == Status::Unavailable
    ));
    assert!(state(&app).candidate.is_none());
}

#[test]
fn editing_a_business_bot_preserves_exclusions_and_updates_only_the_current_connection() {
    use crangram_client::BusinessBotPermission as Right;
    let writes = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&writes);
    let mut app = SignedIn::new(move |wire| {
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            return list(false);
        }
        if let Ok(change) = account::UpdateConnectedBot::from_bytes(wire) {
            assert_eq!(count.fetch_add(1, Ordering::SeqCst), 0);
            assert!(!change.deleted);
            assert!(
                matches!(change.bot,enums::InputUser::InputUser(b) if b.user_id==BOT && b.access_hash==197)
            );
            let rights = change.rights.expect("reviewed permissions");
            assert!(
                rights.reply
                    && rights.read_messages
                    && !rights.transfer_stars
                    && !rights.delete_received_messages
            );
            let audience = change.recipients;
            assert!(audience.new_chats && audience.contacts && !audience.exclude_selected);
            assert!(
                matches!(audience.exclude_users.as_deref(),Some([enums::InputUser::InputUser(u)]) if u.user_id==304 && u.access_hash==191)
            );
            return Reply::Result(
                types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 0,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let old = load(&mut app);
    let revision = load(&mut app);
    let row = &state(&app).entries[0];
    assert_eq!(row.exceptions, vec![(304, "Bob (@bob)".into())]);
    let mut grant = row.grant.clone();
    app.client
        .dispatch(ClientCommand::UpdateBusinessBot(grant.clone()));
    assert!(grant.permissions.remove(&Right::TransferStars));
    grant.audience.contacts = true;
    app.client.dispatch(ClientCommand::UpdateBusinessBot(
        crangram_client::BusinessBotGrant {
            revision: old,
            ..grant.clone()
        },
    ));
    app.client.dispatch(ClientCommand::UpdateBusinessBot(
        crangram_client::BusinessBotGrant {
            bot: 304,
            ..grant.clone()
        },
    ));
    app.client
        .dispatch(ClientCommand::ConnectBusinessBot(grant.clone()));
    app.client.tick();
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    app.client
        .dispatch(ClientCommand::UpdateBusinessBot(grant.clone()));
    app.client.dispatch(ClientCommand::UpdateBusinessBot(grant));
    assert!(app.tick_until(|c| {
        let page = &c.snapshot_ref().self_extended_profile.business_bots;
        page.status == Status::Ready && page.revision != revision
    }));
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    // The authoritative response still has the old permissions.
    assert!(
        state(&app).entries[0]
            .grant
            .permissions
            .contains(&Right::TransferStars)
    );
}

#[test]
fn editing_access_never_omits_an_excluded_chat_that_cannot_be_resolved() {
    let mut app = SignedIn::new(|wire| {
        if account::GetConnectedBots::from_bytes(wire).is_ok() {
            let Reply::Result(bytes) = list(false) else {
                unreachable!()
            };
            let mut page = types::account::ConnectedBots::from_bytes(&bytes).expect("list");
            page.users.truncate(1);
            return Reply::Result(page.to_bytes());
        }
        assert!(account::UpdateConnectedBot::from_bytes(wire).is_err());
        Reply::Silence
    });
    load(&mut app);
    let mut grant = state(&app).entries[0].grant.clone();
    grant.permissions.clear();
    app.client.dispatch(ClientCommand::UpdateBusinessBot(grant));
    app.client.tick();
    assert_eq!(state(&app).status, Status::RefreshRequired);
    assert!(!state(&app).entries[0].grant.permissions.is_empty());
}
