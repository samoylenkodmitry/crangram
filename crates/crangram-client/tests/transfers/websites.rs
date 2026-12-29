//! Telegram Login through a fake data center. No device session is revoked.
use crangram_client::{ClientCommand, WebsiteId, WebsiteRevocation, WebsiteStatus};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        functions::{account, auth},
        types,
    },
};

use super::{
    member_directory::user,
    support::{Reply, SignedIn, calls},
};

fn list() -> Reply {
    let site = |hash, date_active| types::WebAuthorization {
        hash,
        bot_id: 70,
        domain: "calendar.example".into(),
        browser: "Browser".into(),
        platform: "Mobile".into(),
        date_created: 1,
        date_active,
        ip: "192.0.2.9".into(),
        region: "Example".into(),
    };
    Reply::Result(
        types::account::WebAuthorizations {
            authorizations: vec![site(11, 2), site(12, 3)],
            users: vec![user(70)],
        }
        .to_bytes(),
    )
}

fn send(app: &mut SignedIn, command: ClientCommand) {
    app.client.dispatch(command);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().websites.status.busy()));
}

fn revoke(id: i64) -> ClientCommand {
    ClientCommand::RevokeWebsite(WebsiteRevocation::One(WebsiteId(id)))
}

#[test]
fn two_logins_on_one_domain_are_independent_and_never_terminate_a_device() {
    let mut removes = 0;
    let mut all = 0;
    let mut app = SignedIn::new(move |query| {
        assert!(!calls::<auth::ResetAuthorizations>(query));
        assert!(!calls::<account::ResetAuthorization>(query));
        if calls::<account::GetWebAuthorizations>(query) {
            return list();
        }
        if let Ok(req) = account::ResetWebAuthorization::from_bytes(query) {
            assert_eq!(req.hash, 12);
            removes += 1;
            assert!(removes <= 2);
            return Reply::Result((removes == 2).to_bytes());
        }
        if calls::<account::ResetWebAuthorizations>(query) {
            all += 1;
            return if all == 1 {
                Reply::Error(400, "REQUEST_FAILED".into())
            } else {
                Reply::Result(true.to_bytes())
            };
        }
        Reply::Silence
    });
    send(&mut app, ClientCommand::LoadWebsites);
    let initial = std::sync::Arc::clone(&app.client.snapshot_ref().websites);
    assert_eq!(initial.status, WebsiteStatus::Ready);
    assert_eq!(initial.sites.len(), 2);
    assert_eq!(initial.sites[0].id, WebsiteId(12));
    assert_eq!(initial.sites[0].bot.as_deref(), Some("Editor"));
    send(&mut app, revoke(9));
    app.client.dispatch(revoke(12));
    send(&mut app, revoke(12));
    assert_eq!(app.client.snapshot_ref().websites.sites, initial.sites);
    assert_eq!(
        app.client.snapshot_ref().websites.status,
        WebsiteStatus::RevokeFailed
    );
    send(&mut app, revoke(12));
    send(&mut app, revoke(12));
    assert_eq!(
        app.client.snapshot_ref().websites.sites,
        &initial.sites[1..]
    );
    send(
        &mut app,
        ClientCommand::RevokeWebsite(WebsiteRevocation::All),
    );
    assert_eq!(app.client.snapshot_ref().websites.sites.len(), 1);
    assert_eq!(
        app.client.snapshot_ref().websites.status,
        WebsiteStatus::RevokeFailed
    );
    send(
        &mut app,
        ClientCommand::RevokeWebsite(WebsiteRevocation::All),
    );
    assert!(app.client.snapshot_ref().websites.sites.is_empty());
    assert_eq!(
        app.client.snapshot_ref().websites.status,
        WebsiteStatus::Ready
    );
}

#[test]
fn refresh_failure_preserves_last_confirmed_websites_and_logout_removes_them() {
    let mut loads = 0;
    let mut app = SignedIn::new(move |query| {
        if calls::<account::GetWebAuthorizations>(query) {
            loads += 1;
            return if loads == 2 {
                Reply::Error(500, "UNAVAILABLE".into())
            } else {
                list()
            };
        }
        Reply::Silence
    });
    send(&mut app, ClientCommand::LoadWebsites);
    send(&mut app, ClientCommand::LoadWebsites);
    assert_eq!(
        app.client.snapshot_ref().websites.status,
        WebsiteStatus::LoadFailed
    );
    assert_eq!(app.client.snapshot_ref().websites.sites.len(), 2);
    send(&mut app, ClientCommand::LoadWebsites);
    assert_eq!(
        app.client.snapshot_ref().websites.status,
        WebsiteStatus::Ready
    );
    app.client.dispatch(revoke(11));
    send(&mut app, ClientCommand::LogOut);
    assert!(app.client.snapshot_ref().websites.sites.is_empty());
    assert_eq!(
        app.client.snapshot_ref().websites.status,
        WebsiteStatus::Idle
    );
}
