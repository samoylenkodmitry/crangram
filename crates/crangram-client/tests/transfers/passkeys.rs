//! End-to-end client tests for Telegram Passkey registration, listing, deletion,
//! and pre-auth Passkey sign-in with cross-DC migration and 2FA fallback (`A04`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    AuthStage, ClientCommand, ConnectionStatus, PasskeyLoginAssertion,
    PasskeyRegistrationCredential,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use crate::support::{Reply, SignedIn};

fn sample_passkey(id: &str, name: &str, date: i32, last_used: Option<i32>) -> types::Passkey {
    types::Passkey {
        id: id.into(),
        name: name.into(),
        date,
        software_emoji_id: Some(5_001_002),
        last_usage_date: last_used,
    }
}

#[test]
fn passkeys_list_register_and_delete_round_trip() {
    let seen_register_att = Arc::new(Mutex::new(Vec::<u8>::new()));
    let seen_deleted_id = Arc::new(Mutex::new(String::new()));
    let reg_slot = Arc::clone(&seen_register_att);
    let del_slot = Arc::clone(&seen_deleted_id);

    let mut app = SignedIn::new(move |data| {
        if functions::account::GetPasskeys::from_bytes(data).is_ok() {
            return Reply::Result(
                types::account::Passkeys {
                    passkeys: vec![sample_passkey(
                        "pk-existing",
                        "iCloud Keychain",
                        1_760_000_100,
                        Some(1_760_100_000),
                    )],
                }
                .to_bytes(),
            );
        }
        if functions::account::InitPasskeyRegistration::from_bytes(data).is_ok() {
            return Reply::Result(
                types::account::PasskeyRegistrationOptions {
                    options: types::DataJson {
                        data:
                            r#"{"publicKey":{"rp":{"id":"telegram.org"},"challenge":"reg-chal-1"}}"#
                                .into(),
                    },
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::account::RegisterPasskey::from_bytes(data) {
            if let enums::InputPasskeyResponse::Register(reg) = req.credential.response {
                *reg_slot.lock().expect("lock") = reg.attestation_data;
            }
            return Reply::Result(
                sample_passkey(&req.credential.id, "YubiKey 5C", 1_760_200_000, None).to_bytes(),
            );
        }
        if let Ok(req) = functions::account::DeletePasskey::from_bytes(data) {
            *del_slot.lock().expect("lock") = req.id;
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    app.client.dispatch(ClientCommand::LoadPasskeys);
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().passkeys.loaded));
    assert_eq!(app.client.snapshot().passkeys.passkeys.len(), 1);
    assert_eq!(
        app.client.snapshot().passkeys.passkeys[0].name,
        "iCloud Keychain"
    );

    app.client.dispatch(ClientCommand::InitPasskeyRegistration);
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().passkeys.pending_registration.is_some()));
    let challenge = app
        .client
        .snapshot()
        .passkeys
        .pending_registration
        .expect("challenge");
    assert_eq!(challenge.rp_id.as_deref(), Some("telegram.org"));
    assert!(challenge.challenge_present);

    let credential = PasskeyRegistrationCredential {
        id: "pk-yubi".into(),
        raw_id: "pk-yubi".into(),
        client_data_json: r#"{"type":"webauthn.create","challenge":"reg-chal-1"}"#.into(),
        attestation_data: b"secret-attestation-bytes".to_vec(),
    };
    let debug_str = format!("{credential:?}");
    assert!(!debug_str.contains("secret-attestation-bytes"));

    app.client
        .dispatch(ClientCommand::RegisterPasskey(credential));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().passkeys.passkeys.len() == 2));
    assert!(
        app.client
            .snapshot()
            .passkeys
            .pending_registration
            .is_none()
    );
    assert_eq!(
        seen_register_att.lock().expect("lock").as_slice(),
        b"secret-attestation-bytes"
    );

    app.client.dispatch(ClientCommand::DeletePasskey {
        id: "pk-yubi".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().passkeys.passkeys.len() == 1));
    assert_eq!(seen_deleted_id.lock().expect("lock").as_str(), "pk-yubi");
    assert_eq!(app.client.snapshot().passkeys.passkeys[0].id, "pk-existing");
}

#[test]
fn passkey_login_completes_authorization_with_migration_origin_flags() {
    let seen_migration = Arc::new(Mutex::new(None::<(Option<i32>, Option<i64>)>));
    let mig_slot = Arc::clone(&seen_migration);

    let mut app = SignedIn::onboarding(move |data| {
        if functions::auth::InitPasskeyLogin::from_bytes(data).is_ok() {
            return Reply::Result(
                types::auth::PasskeyLoginOptions {
                    options: types::DataJson {
                        data: r#"{"publicKey":{"rpId":"telegram.org","challenge":"login-chal-9"}}"#
                            .into(),
                    },
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::auth::FinishPasskeyLogin::from_bytes(data) {
            *mig_slot.lock().expect("lock") = Some((req.from_dc_id, req.from_auth_key_id));
            return Reply::Result(
                enums::auth::Authorization::Authorization(Box::new(types::auth::Authorization {
                    setup_password_required: false,
                    otherwise_relogin_days: None,
                    tmp_sessions: None,
                    future_auth_token: None,
                    user: super::member_directory::user(909_090),
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    app.client.dispatch(ClientCommand::InitPasskeyLogin);
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().passkeys.pending_login.is_some()));
    let login_chal = app
        .client
        .snapshot()
        .passkeys
        .pending_login
        .expect("login challenge");
    assert_eq!(login_chal.rp_id.as_deref(), Some("telegram.org"));

    let assertion = PasskeyLoginAssertion {
        id: "pk-login-1".into(),
        raw_id: "pk-login-1".into(),
        client_data_json: r#"{"type":"webauthn.get","challenge":"login-chal-9"}"#.into(),
        authenticator_data: b"auth-data-bytes".to_vec(),
        signature: b"secret-assertion-sig".to_vec(),
        user_handle: "4:909090".into(),
        migration_origin: Some((2, 987_654_321)),
    };
    let debug_str = format!("{assertion:?}");
    assert!(!debug_str.contains("secret-assertion-sig"));

    app.client
        .dispatch(ClientCommand::FinishPasskeyLogin(assertion));
    app.client.tick();
    assert!(app.tick_until(|c| matches!(c.snapshot().auth, AuthStage::Authorized)));
    assert!(app.client.snapshot().passkeys.pending_login.is_none());
    let (dc_id, key_id) = seen_migration
        .lock()
        .expect("lock")
        .expect("finish passkey login recorded");
    assert_eq!(dc_id, Some(2));
    assert_eq!(key_id, Some(987_654_321));
}

#[test]
fn passkey_login_migrates_home_dc_on_user_migrate_error() {
    let mut app = SignedIn::onboarding(move |data| {
        if functions::auth::FinishPasskeyLogin::from_bytes(data).is_ok() {
            return Reply::Error(303, "USER_MIGRATE_4".into());
        }
        Reply::Silence
    });

    app.client
        .dispatch(ClientCommand::FinishPasskeyLogin(PasskeyLoginAssertion {
            id: "pk-mig".into(),
            raw_id: "pk-mig".into(),
            client_data_json: r#"{"type":"webauthn.get","challenge":"mig-1"}"#.into(),
            authenticator_data: b"auth-data".to_vec(),
            signature: b"sig-bytes".to_vec(),
            user_handle: "4:42".into(),
            migration_origin: None,
        }));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().active_dc_id == 4));
    let snap = app.client.snapshot();
    assert_eq!(snap.connection, ConnectionStatus::Connecting);
    assert!(snap.auth_busy);
    assert!(snap.passkeys.busy);
}
