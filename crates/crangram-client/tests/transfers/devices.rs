//! Active devices at an in-memory data center.
use crangram_client::{ClientCommand, DeviceSetting};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{functions::account, types},
};

use super::support::{Reply, SignedIn, calls};

const OTHER: i64 = 51;

fn list(unconfirmed: bool) -> Reply {
    let device = |current: bool| types::Authorization {
        current,
        official_app: false,
        password_pending: false,
        encrypted_requests_disabled: true,
        call_requests_disabled: false,
        unconfirmed: unconfirmed && !current,
        sim_bind_primary: false,
        hash: if current { 0 } else { OTHER },
        device_model: "Desk".into(),
        platform: "Desktop".into(),
        system_version: String::new(),
        api_id: 1,
        app_name: "Test".into(),
        app_version: String::new(),
        date_created: 1,
        date_active: 2,
        ip: String::new(),
        country: String::new(),
        region: String::new(),
    };
    Reply::Result(
        types::account::Authorizations {
            authorization_ttl_days: 90,
            authorizations: vec![device(true), device(false)],
        }
        .to_bytes(),
    )
}

fn loaded(unconfirmed: bool, answer: impl Fn(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if calls::<account::GetAuthorizations>(query) {
            return list(unconfirmed);
        }
        answer(query)
    });
    app.client.dispatch(ClientCommand::LoadActiveSessions);
    assert!(app.tick_until(|c| c.snapshot_ref().active_sessions.len() == 2));
    app
}

#[test]
fn a_rejected_termination_keeps_the_other_device_in_the_list() {
    let mut app = loaded(false, |query| {
        if calls::<account::ResetAuthorization>(query) {
            return Reply::Error(406, "FRESH_RESET_AUTHORISATION_FORBIDDEN".into());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::TerminateSession(OTHER));
    assert!(app.tick_until(|c| c.snapshot_ref().status_banner.is_some()));
    assert_eq!(app.client.snapshot_ref().active_sessions.len(), 2);
    assert!(!app.client.snapshot_ref().sessions_loading);
}

#[test]
fn review_and_permissions_change_only_the_explicit_field_after_acknowledgement() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let changes = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&changes);
    let mut app = loaded(true, move |query| {
        if let Ok(req) = account::ChangeAuthorizationSettings::from_bytes(query) {
            assert_eq!(req.hash, OTHER);
            let sequence = seen.fetch_add(1, Ordering::SeqCst);
            let sent = (
                req.confirmed,
                req.call_requests_disabled,
                req.encrypted_requests_disabled,
            );
            assert_eq!(
                sent,
                [
                    (true, None, None),
                    (false, Some(true), None),
                    (false, None, Some(false)),
                    (false, None, Some(false)),
                ][sequence]
            );
            return Reply::Result((sequence != 2).to_bytes());
        }
        Reply::Silence
    });
    let change = |hash, setting| ClientCommand::ChangeDevice { hash, setting };
    let apply = |app: &mut SignedIn, setting| {
        app.client.dispatch(change(OTHER, setting));
        app.client.tick();
        assert!(app.tick_until(|c| !c.snapshot_ref().sessions_loading));
        app.client.snapshot_ref().active_sessions[1].clone()
    };
    app.client.dispatch(change(0, DeviceSetting::Calls(false)));
    app.client
        .dispatch(change(OTHER + 1, DeviceSetting::ConfirmLogin));
    app.client
        .dispatch(change(OTHER, DeviceSetting::SecretChats(true)));
    app.client.tick();
    assert_eq!(changes.load(Ordering::SeqCst), 0);
    assert!(app.client.snapshot_ref().active_sessions[1].unconfirmed);
    assert!(!apply(&mut app, DeviceSetting::ConfirmLogin).unconfirmed);
    app.client
        .dispatch(change(OTHER, DeviceSetting::ConfirmLogin));
    let device = apply(&mut app, DeviceSetting::Calls(false));
    assert!(!device.accepts_calls);
    assert!(!device.accepts_secret_chats);
    assert!(!apply(&mut app, DeviceSetting::SecretChats(true)).accepts_secret_chats);
    assert!(apply(&mut app, DeviceSetting::SecretChats(true)).accepts_secret_chats);
    assert_eq!(changes.load(Ordering::SeqCst), 4);
}

#[test]
fn only_confirmed_remote_revocations_remove_rows() {
    let mut app = loaded(false, |query| {
        if calls::<crangram_tl::api::functions::auth::ResetAuthorizations>(query) {
            return Reply::Result(false.to_bytes());
        }
        if let Ok(req) = account::ResetAuthorization::from_bytes(query) {
            assert_eq!(req.hash, OTHER);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::TerminateOtherSessions);
    assert!(app.tick_until(|c| c.snapshot_ref().status_banner.is_some()));
    assert_eq!(app.client.snapshot_ref().active_sessions.len(), 2);
    app.client.dispatch(ClientCommand::TerminateSession(0));
    app.client.dispatch(ClientCommand::TerminateSession(OTHER));
    assert!(app.tick_until(|c| c.snapshot_ref().active_sessions.len() == 1));
    assert!(app.client.snapshot_ref().active_sessions[0].current);
}

#[test]
fn new_login_updates_prompt_review_without_approving_any_device() {
    use crangram_tl::api::{enums, functions::messages::ToggleDialogPin};

    let mut app = SignedIn::new(|query| {
        assert!(!calls::<account::ChangeAuthorizationSettings>(query));
        if calls::<ToggleDialogPin>(query) {
            return Reply::Update(
                types::UpdateShort {
                    update: enums::Update::NewAuthorization(Box::new(
                        types::UpdateNewAuthorization {
                            unconfirmed: true,
                            hash: OTHER,
                            date: Some(2),
                            device: Some("Desk".into()),
                            location: Some("Test".into()),
                        },
                    )),
                    date: 2,
                }
                .to_bytes(),
            );
        }
        if calls::<account::GetAuthorizations>(query) {
            return list(true);
        }
        Reply::Silence
    });
    super::dialogs::deliver(&mut app);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_sessions
            .iter()
            .any(|d| d.unconfirmed && d.hash == OTHER)
    }));
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|label| label.contains("Review a new login"))
    );
}
