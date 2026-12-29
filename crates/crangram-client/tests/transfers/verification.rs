//! Telegram delivery and email setup over the offline data center.
use crangram_client::{AuthStage, ClientCommand, CodeDelivery, ResendMethod, ResendOption};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, enums::auth::SentCodeType as Method, functions, types, types::auth},
};

use crate::support::{Reply, SignedIn};

fn challenge(method: Method, reference: &str, timeout: Option<i32>) -> auth::SentCode {
    auth::SentCode {
        r#type: method,
        phone_code_hash: reference.to_owned(),
        next_type: timeout.map(|_| enums::auth::CodeType::Sms(auth::CodeTypeSms)),
        timeout,
    }
}

fn send_phone(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::SubmitPhone {
        phone: "offline-user".into(),
    });
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().auth, AuthStage::EnterCode { .. })));
}

fn submit(app: &mut SignedIn, command: ClientCommand) {
    app.client.dispatch(command);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().auth_busy));
}

fn code(input: &str) -> ClientCommand {
    ClientCommand::SubmitCode { code: input.into() }
}

fn registration() -> Reply {
    Reply::Result(
        auth::AuthorizationSignUpRequired {
            terms_of_service: None,
        }
        .to_bytes(),
    )
}

#[test]
fn resend_requires_an_offer_and_the_server_deadline() {
    for timeout in [None, Some(3600)] {
        let mut app = SignedIn::onboarding(move |data| {
            if functions::auth::SendCode::from_bytes(data).is_ok() {
                return Reply::Result(
                    challenge(
                        Method::App(auth::SentCodeTypeApp { length: 5 }),
                        "first",
                        timeout,
                    )
                    .to_bytes(),
                );
            }
            assert!(functions::auth::ResendCode::from_bytes(data).is_err());
            if let Ok(sign_in) = functions::auth::SignIn::from_bytes(data) {
                assert_eq!(sign_in.phone_code_hash, "first");
                return registration();
            }
            Reply::Silence
        });
        send_phone(&mut app);
        let before = app.client.snapshot().auth;
        submit(&mut app, ClientCommand::ResendCode);
        assert_eq!(app.client.snapshot().auth, before);
        submit(&mut app, code("12345"));
        assert!(matches!(
            app.client.snapshot_ref().auth,
            AuthStage::Register { .. }
        ));
    }
}

#[test]
fn one_resend_replaces_the_challenge_and_permits_a_phrase() {
    let mut resent = false;
    let mut app = SignedIn::onboarding(move |data| {
        if functions::auth::SendCode::from_bytes(data).is_ok() {
            return Reply::Result(
                challenge(
                    Method::MissedCall(auth::SentCodeTypeMissedCall {
                        prefix: "prefix".into(),
                        length: 4,
                    }),
                    "first",
                    Some(0),
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::auth::ResendCode::from_bytes(data) {
            assert!(!resent);
            resent = true;
            assert_eq!(req.phone_code_hash, "first");
            assert_eq!(req.phone_number, "offline-user");
            return Reply::Result(
                challenge(
                    Method::SmsPhrase(auth::SentCodeTypeSmsPhrase {
                        beginning: Some("o".into()),
                    }),
                    "second",
                    None,
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::auth::SignIn::from_bytes(data) {
            assert_eq!(req.phone_code_hash, "second");
            assert_eq!(req.phone_code.as_deref(), Some("open sky"));
            assert!(req.email_verification.is_none());
            return registration();
        }
        Reply::Silence
    });
    send_phone(&mut app);
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::EnterCode {
            delivery: CodeDelivery::MissedCall(_, 4),
            resend: Some(ResendOption {
                method: ResendMethod::Sms,
                ..
            }),
            ..
        }
    ));
    app.client.dispatch(ClientCommand::ResendCode);
    submit(&mut app, ClientCommand::ResendCode);
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::EnterCode {
            delivery: CodeDelivery::Phrase(Some(_)),
            resend: None,
            revision: 1,
            ..
        }
    ));
    submit(&mut app, code("open sky"));
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::Register { .. }
    ));
}

fn check_purpose(purpose: &enums::EmailVerifyPurpose) {
    let enums::EmailVerifyPurpose::LoginSetup(setup) = purpose else {
        panic!("wrong purpose")
    };
    assert_eq!(setup.phone_number, "offline-user");
    assert_eq!(setup.phone_code_hash, "before-email");
}

fn setup(data: &[u8]) -> Reply {
    if functions::auth::SendCode::from_bytes(data).is_ok() {
        let method = Method::SetUpEmailRequired(auth::SentCodeTypeSetUpEmailRequired {
            apple_signin_allowed: false,
            google_signin_allowed: false,
        });
        return Reply::Result(challenge(method, "before-email", None).to_bytes());
    }
    if let Ok(req) = functions::account::SendVerifyEmailCode::from_bytes(data) {
        check_purpose(&req.purpose);
        assert_eq!(req.email, "example@example.invalid");
        return Reply::Result(
            types::account::SentEmailCode {
                email_pattern: "e***@example.invalid".into(),
                length: 6,
            }
            .to_bytes(),
        );
    }
    if let Ok(req) = functions::account::VerifyEmail::from_bytes(data) {
        check_purpose(&req.purpose);
        let enums::EmailVerification::Code(value) = req.verification else {
            panic!("missing confirmation")
        };
        if value.code != "654321" {
            return Reply::Error(400, "CODE_INVALID".into());
        }
        let method = Method::EmailCode(Box::new(auth::SentCodeTypeEmailCode {
            apple_signin_allowed: false,
            google_signin_allowed: false,
            email_pattern: "e***@example.invalid".into(),
            length: 5,
            reset_available_period: None,
            reset_pending_date: None,
        }));
        return Reply::Result(
            types::account::EmailVerifiedLogin {
                email: "example@example.invalid".into(),
                sent_code: enums::auth::SentCode::SentCode(Box::new(challenge(
                    method,
                    "after-email",
                    None,
                ))),
            }
            .to_bytes(),
        );
    }
    if let Ok(req) = functions::auth::SignIn::from_bytes(data) {
        assert_eq!(req.phone_code_hash, "after-email");
        assert!(req.phone_code.is_none());
        let Some(enums::EmailVerification::Code(value)) = req.email_verification else {
            panic!("missing email code")
        };
        assert_eq!(value.code, "12345");
        return registration();
    }
    Reply::Silence
}

#[test]
fn email_setup_handles_correction_an_invalid_code_and_the_next_login_prompt() {
    let mut app = SignedIn::onboarding(setup);
    send_phone(&mut app);
    let email = || ClientCommand::SubmitLoginEmail {
        email: " example@example.invalid ".into(),
    };
    submit(&mut app, email());
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::EnterCode {
            delivery: CodeDelivery::ConfirmEmail(_, 6),
            ..
        }
    ));
    submit(&mut app, ClientCommand::ChangeLoginEmail);
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::EnterCode {
            delivery: CodeDelivery::SetUpEmail,
            ..
        }
    ));
    submit(&mut app, email());
    submit(&mut app, code("000000"));
    assert_eq!(
        app.client.snapshot_ref().auth_error.as_deref(),
        Some("Invalid verification code")
    );
    submit(&mut app, code("654321"));
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::EnterCode {
            delivery: CodeDelivery::Email(_, 5),
            ..
        }
    ));
    submit(&mut app, code("12345"));
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::Register { .. }
    ));
}
