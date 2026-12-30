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
    use crangram_tl::api::enums;

    let mut app = SignedIn::new(|query| {
        assert!(!calls::<account::ChangeAuthorizationSettings>(query));

        if calls::<account::GetAuthorizations>(query) {
            return list(true);
        }
        Reply::Silence
    });
    app.deliver(
        types::UpdateShort {
            update: enums::Update::NewAuthorization(Box::new(types::UpdateNewAuthorization {
                unconfirmed: true,
                hash: OTHER,
                date: Some(2),
                device: Some("Desk".into()),
                location: Some("Test".into()),
            })),
            date: 2,
        }
        .to_bytes(),
    );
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

#[test]
fn accept_login_token_approves_qr_session_and_rejects_invalid_or_expired_tokens() {
    use std::sync::{Arc, Mutex};

    use crangram_client::parse_login_qr_token;
    use crangram_tl::api::functions::auth::AcceptLoginToken;

    use super::support::blobs::lock;

    // 1. Parser validates URL-safe base64url tokens and rejects unrelated or malformed URIs.
    let expected_token: Vec<u8> = (0u8..24).collect();
    let qr_uri = "tg://login?token=AAECAwQFBgcICQoLDA0ODxAREhMUFRYX";
    assert_eq!(parse_login_qr_token(qr_uri), Some(expected_token.clone()));
    assert_eq!(parse_login_qr_token("https://t.me/not_a_login"), None);
    assert_eq!(parse_login_qr_token("tg://login?token=!!"), None);
    assert_eq!(parse_login_qr_token("tg://login?token=AA"), None);

    let seen_tokens = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let tokens_dc = Arc::clone(&seen_tokens);
    let mut app = loaded(false, move |query| {
        if let Ok(req) = AcceptLoginToken::from_bytes(query) {
            let call_idx = {
                let mut seen = lock(&tokens_dc);
                seen.push(req.token);
                seen.len()
            };
            if call_idx == 1 {
                return Reply::Result(
                    types::Authorization {
                        current: false,
                        official_app: false,
                        password_pending: false,
                        encrypted_requests_disabled: false,
                        call_requests_disabled: false,
                        unconfirmed: false,
                        sim_bind_primary: false,
                        hash: 77_001,
                        device_model: "Linux Workstation".into(),
                        platform: "Linux".into(),
                        system_version: "Arch".into(),
                        api_id: 1,
                        app_name: "CranGram".into(),
                        app_version: "0.1.20".into(),
                        date_created: 1_700_000_500,
                        date_active: 1_700_000_500,
                        ip: "10.0.0.9".into(),
                        country: "Serbia".into(),
                        region: String::new(),
                    }
                    .to_bytes(),
                );
            }
            return Reply::Error(400, "AUTH_TOKEN_EXPIRED".into());
        }
        Reply::Silence
    });

    // 2. Invalid QR URI fails locally with zero RPCs.
    app.client.dispatch(ClientCommand::AcceptLoginToken(
        "https://example.com".into(),
    ));
    app.client.tick();
    assert!(lock(&seen_tokens).is_empty());
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.contains("Not a valid Telegram login QR code"))
    );

    // 3. Valid QR URI sends auth.acceptLoginToken and appends the approved device to active_sessions.
    app.client
        .dispatch(ClientCommand::AcceptLoginToken(qr_uri.into()));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_sessions
            .iter()
            .any(|s| s.hash == 77_001 && s.device_model == "Linux Workstation")
    }));
    assert_eq!(lock(&seen_tokens).as_slice(), [expected_token.as_slice()]);
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.contains("Linux Workstation"))
    );

    // 4. Expired token error from Telegram surfaces status banner without corrupting sessions.
    app.client
        .dispatch(ClientCommand::AcceptLoginToken(qr_uri.into()));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains("expired"))
    }));
    assert_eq!(app.client.snapshot_ref().active_sessions.len(), 3);
}
