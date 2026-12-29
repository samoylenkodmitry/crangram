//! Public sign-in commands against the in-memory data center.
use crangram_client::{AuthStage, ClientCommand};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use crate::support::{Reply, SignedIn};

fn sent() -> Reply {
    Reply::Result(
        types::auth::SentCode {
            r#type: enums::auth::SentCodeType::App(types::auth::SentCodeTypeApp { length: 5 }),
            phone_code_hash: "offline-reference".into(),
            next_type: None,
            timeout: None,
        }
        .to_bytes(),
    )
}

fn signup_required() -> Reply {
    Reply::Result(
        types::auth::AuthorizationSignUpRequired {
            terms_of_service: Some(types::help::TermsOfService {
                id: types::DataJson {
                    data: "terms-revision".into(),
                },
                text: "Please read these terms.".into(),
                entities: vec![],
                popup: true,
                min_age_confirm: Some(16),
            }),
        }
        .to_bytes(),
    )
}

fn start(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::SubmitPhone {
        phone: "offline-user".into(),
    });
    assert!(app.tick_until(|c| matches!(c.snapshot().auth, AuthStage::EnterCode { .. })));
    app.client.dispatch(ClientCommand::SubmitCode {
        code: "fixture".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot().auth_busy));
}

#[test]
fn a_verified_new_user_can_cancel_without_creating_an_account() {
    let mut app = SignedIn::onboarding(|data| {
        if functions::auth::SendCode::from_bytes(data).is_ok() {
            return sent();
        }
        if functions::auth::SignIn::from_bytes(data).is_ok() {
            return signup_required();
        }
        assert!(functions::auth::SignUp::from_bytes(data).is_err());
        Reply::Silence
    });
    start(&mut app);
    assert!(
        app.client.snapshot().auth_error.is_none(),
        "registration is a normal next step"
    );
    app.client.dispatch(ClientCommand::CancelSignIn);
    app.client.tick();
    assert!(matches!(
        app.client.snapshot().auth,
        AuthStage::EnterPhone { .. }
    ));
}

fn register(
    terms: Option<std::sync::Arc<crangram_client::RegistrationTerms>>,
    name: &str,
    notify: bool,
) -> ClientCommand {
    ClientCommand::RegisterAccount {
        first_name: name.into(),
        last_name: "  Doe ".into(),
        notify_contacts: if notify {
            crangram_client::JoinNotification::Notify
        } else {
            crangram_client::JoinNotification::Silent
        },
        accepted_terms: terms,
    }
}

fn registered() -> Reply {
    Reply::Result(
        types::auth::Authorization {
            setup_password_required: false,
            otherwise_relogin_days: None,
            tmp_sessions: None,
            future_auth_token: None,
            user: super::member_directory::user(71),
        }
        .to_bytes(),
    )
}

#[test]
fn registration_checks_terms_and_names_and_submits_the_verified_challenge_once() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let count = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&count);
    let mut app = SignedIn::onboarding(move |data| {
        if functions::auth::SendCode::from_bytes(data).is_ok() {
            return sent();
        }
        if functions::auth::SignIn::from_bytes(data).is_ok() {
            return signup_required();
        }
        if let Ok(req) = functions::auth::SignUp::from_bytes(data) {
            assert_eq!(req.phone_number, "offline-user");
            assert_eq!(req.phone_code_hash, "offline-reference");
            assert_eq!(req.first_name, "Pat");
            assert_eq!(req.last_name, "Doe");
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                assert!(req.no_joined_notifications);
                return Reply::Error(400, "FIRSTNAME_INVALID".into());
            }
            assert!(!req.no_joined_notifications);
            return registered();
        }
        Reply::Silence
    });
    start(&mut app);
    let AuthStage::Register { terms: Some(terms) } = app.client.snapshot().auth else {
        panic!("registration")
    };
    assert!(terms.popup);
    assert_eq!(terms.min_age, Some(16));
    assert_eq!(terms.text, "Please read these terms.");
    let mut replaced = Arc::clone(&terms);
    Arc::make_mut(&mut replaced).id = "old-revision".into();
    for cmd in [
        register(None, "Pat", false),
        register(Some(replaced), "Pat", false),
        register(Some(Arc::clone(&terms)), " ", false),
    ] {
        app.client.dispatch(cmd);
        app.client.tick();
        assert!(app.client.snapshot_ref().auth_error.is_some());
    }
    assert_eq!(count.load(Ordering::SeqCst), 0);
    for _ in 0..2 {
        app.client
            .dispatch(register(Some(Arc::clone(&terms)), " Pat ", false));
    }
    assert!(app.tick_until(
        |c| c.snapshot_ref().auth_error.as_deref() == Some("Enter a valid first name.")
    ));
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::Register { .. }
    ));
    assert_eq!(count.load(Ordering::SeqCst), 1);
    app.client.dispatch(register(Some(terms), "Pat", true));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().auth, AuthStage::Authorized)));
    assert_eq!(count.load(Ordering::SeqCst), 2);
}

#[test]
fn registration_without_terms_handles_an_expired_verification() {
    let mut app = SignedIn::onboarding(|data| {
        if functions::auth::SendCode::from_bytes(data).is_ok() {
            return sent();
        }
        if functions::auth::SignIn::from_bytes(data).is_ok() {
            return Reply::Result(
                types::auth::AuthorizationSignUpRequired {
                    terms_of_service: None,
                }
                .to_bytes(),
            );
        }
        if functions::auth::SignUp::from_bytes(data).is_ok() {
            return Reply::Error(400, "PHONE_CODE_EXPIRED".into());
        }
        Reply::Silence
    });
    start(&mut app);
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::Register { terms: None }
    ));
    app.client.dispatch(register(None, "Pat", false));
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().auth, AuthStage::EnterPhone { .. })));
    assert!(
        app.client
            .snapshot_ref()
            .auth_error
            .as_ref()
            .is_some_and(|s| s.contains("expired"))
    );
}
