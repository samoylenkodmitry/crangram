//! Two-step verification password CRUD, recovery email management, and forgotten password
//! recovery during sign-in (`A03`) exercised through public `TelegramClient` commands.

use std::sync::{Arc, Mutex};

use crangram_client::{
    AuthStage, ClientCommand, TwoStepPasswordDraft, validate_new_password, validate_recovery_email,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            account::{
                CancelPasswordEmail, ConfirmPasswordEmail, GetPassword, ResendPasswordEmail,
                UpdatePasswordSettings,
            },
            auth::{RecoverPassword, RequestPasswordRecovery, SendCode, SignIn},
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

const TELEGRAM_SAFE_PRIME: [u8; 256] = [
    0xC7, 0x1C, 0xAE, 0xB9, 0xC6, 0xB1, 0xC9, 0x04, 0x8E, 0x6C, 0x52, 0x2F, 0x70, 0xF1, 0x3F, 0x73,
    0x98, 0x0D, 0x40, 0x23, 0x8E, 0x3E, 0x21, 0xC1, 0x49, 0x34, 0xD0, 0x37, 0x56, 0x3D, 0x93, 0x0F,
    0x48, 0x19, 0x8A, 0x0A, 0xA7, 0xC1, 0x40, 0x58, 0x22, 0x94, 0x93, 0xD2, 0x25, 0x30, 0xF4, 0xDB,
    0xFA, 0x33, 0x6F, 0x6E, 0x0A, 0xC9, 0x25, 0x13, 0x95, 0x43, 0xAE, 0xD4, 0x4C, 0xCE, 0x7C, 0x37,
    0x20, 0xFD, 0x51, 0xF6, 0x94, 0x58, 0x70, 0x5A, 0xC6, 0x8C, 0xD4, 0xFE, 0x6B, 0x6B, 0x13, 0xAB,
    0xDC, 0x97, 0x46, 0x51, 0x29, 0x69, 0x32, 0x84, 0x54, 0xF1, 0x8F, 0xAF, 0x8C, 0x59, 0x5F, 0x64,
    0x24, 0x77, 0xFE, 0x96, 0xBB, 0x2A, 0x94, 0x1D, 0x5B, 0xCD, 0x1D, 0x4A, 0xC8, 0xCC, 0x49, 0x88,
    0x07, 0x08, 0xFA, 0x9B, 0x37, 0x8E, 0x3C, 0x4F, 0x3A, 0x90, 0x60, 0xBE, 0xE6, 0x7C, 0xF9, 0xA4,
    0xA4, 0xA6, 0x95, 0x81, 0x10, 0x51, 0x90, 0x7E, 0x16, 0x27, 0x53, 0xB5, 0x6B, 0x0F, 0x6B, 0x41,
    0x0D, 0xBA, 0x74, 0xD8, 0xA8, 0x4B, 0x2A, 0x14, 0xB3, 0x14, 0x4E, 0x0E, 0xF1, 0x28, 0x47, 0x54,
    0xFD, 0x17, 0xED, 0x95, 0x0D, 0x59, 0x65, 0xB4, 0xB9, 0xDD, 0x46, 0x58, 0x2D, 0xB1, 0x17, 0x8D,
    0x16, 0x9C, 0x6B, 0xC4, 0x65, 0xB0, 0xD6, 0xFF, 0x9C, 0xA3, 0x92, 0x8F, 0xEF, 0x5B, 0x9A, 0xE4,
    0xE4, 0x18, 0xFC, 0x15, 0xE8, 0x3E, 0xBE, 0xA0, 0xF8, 0x7F, 0xA9, 0xFF, 0x5E, 0xED, 0x70, 0x05,
    0x0D, 0xED, 0x28, 0x49, 0xF4, 0x7B, 0xF9, 0x59, 0xD9, 0x56, 0x85, 0x0C, 0xE9, 0x29, 0x85, 0x1F,
    0x0D, 0x81, 0x15, 0xF6, 0x35, 0xB1, 0x05, 0xEE, 0x2E, 0x4E, 0x15, 0xD0, 0x4B, 0x24, 0x54, 0xBF,
    0x6F, 0x4F, 0xAD, 0xF0, 0x34, 0xB1, 0x04, 0x03, 0x11, 0x9C, 0xD8, 0xE3, 0xB9, 0x2F, 0xCC, 0x5B,
];

fn sample_kdf() -> enums::PasswordKdfAlgo {
    enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(Box::new(
        types::PasswordKdfAlgoSha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow {
            salt1: vec![1, 2, 3, 4, 5, 6, 7, 8],
            salt2: vec![9, 10, 11, 12, 13, 14, 15, 16],
            g: 3,
            p: TELEGRAM_SAFE_PRIME.to_vec(),
        },
    ))
}

fn sample_srp_b() -> Vec<u8> {
    let mut b = vec![0u8; 256];
    b[255] = 7;
    b
}

fn password_payload(
    has_password: bool,
    has_recovery: bool,
    hint: Option<&str>,
    unconfirmed_email: Option<&str>,
) -> types::account::Password {
    types::account::Password {
        has_recovery,
        has_secure_values: false,
        has_password,
        current_algo: has_password.then(sample_kdf),
        srp_b: has_password.then(sample_srp_b),
        srp_id: has_password.then_some(777),
        hint: hint.map(str::to_owned),
        email_unconfirmed_pattern: unconfirmed_email.map(str::to_owned),
        new_algo: sample_kdf(),
        new_secure_algo: enums::SecurePasswordKdfAlgo::Unknown(types::SecurePasswordKdfAlgoUnknown),
        secure_random: vec![0xaa; 32],
        pending_reset_date: None,
        login_email_pattern: None,
    }
}

fn sample_auth_user() -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: true,
        contact: false,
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
        id: 5,
        access_hash: Some(500),
        first_name: Some("Recovered".into()),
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

#[test]
fn two_step_settings_create_change_email_confirm_resend_cancel_and_disable() {
    assert!(validate_new_password("", "hint").is_err());
    assert!(validate_new_password("secret", "secret").is_err());
    assert!(validate_new_password("secret", "pet").is_ok());
    assert!(validate_recovery_email("not-an-email").is_err());
    assert_eq!(
        validate_recovery_email(" user@example.com "),
        Ok("user@example.com".into())
    );

    let server_has_pw = Arc::new(Mutex::new(false));
    let server_has_rec = Arc::new(Mutex::new(false));
    let server_hint = Arc::new(Mutex::new(None::<String>));
    let server_unconfirmed = Arc::new(Mutex::new(None::<String>));
    let updates = Arc::new(Mutex::new(Vec::<UpdatePasswordSettings>::new()));
    let confirmed_codes = Arc::new(Mutex::new(Vec::<String>::new()));
    let resent_count = Arc::new(Mutex::new(0u32));
    let cancelled_count = Arc::new(Mutex::new(0u32));

    let pw_srv = Arc::clone(&server_has_pw);
    let rec_srv = Arc::clone(&server_has_rec);
    let hint_srv = Arc::clone(&server_hint);
    let unc_srv = Arc::clone(&server_unconfirmed);
    let upd_srv = Arc::clone(&updates);
    let conf_srv = Arc::clone(&confirmed_codes);
    let res_srv = Arc::clone(&resent_count);
    let can_srv = Arc::clone(&cancelled_count);

    let mut app = SignedIn::new(move |query| {
        if GetPassword::from_bytes(query).is_ok() {
            let payload = password_payload(
                *lock(&pw_srv),
                *lock(&rec_srv),
                lock(&hint_srv).as_deref(),
                lock(&unc_srv).as_deref(),
            );
            return Reply::Result(payload.to_bytes());
        }

        if let Ok(req) = UpdatePasswordSettings::from_bytes(query) {
            if req
                .new_settings
                .new_password_hash
                .as_ref()
                .is_some_and(Vec::is_empty)
            {
                *lock(&pw_srv) = false;
                *lock(&rec_srv) = false;
                *lock(&hint_srv) = None;
                *lock(&unc_srv) = None;
            } else {
                if req.new_settings.new_password_hash.is_some() {
                    *lock(&pw_srv) = true;
                }
                if let Some(h) = req.new_settings.hint.as_ref() {
                    *lock(&hint_srv) = Some(h.clone());
                }
                if let Some(e) = req.new_settings.email.as_ref() {
                    *lock(&unc_srv) = Some(e.clone());
                }
            }
            lock(&upd_srv).push(req);
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = ConfirmPasswordEmail::from_bytes(query) {
            lock(&conf_srv).push(req.code);
            *lock(&rec_srv) = true;
            *lock(&unc_srv) = None;
            return Reply::Result(true.to_bytes());
        }

        if ResendPasswordEmail::from_bytes(query).is_ok() {
            *lock(&res_srv) += 1;
            return Reply::Result(true.to_bytes());
        }

        if CancelPasswordEmail::from_bytes(query).is_ok() {
            *lock(&can_srv) += 1;
            *lock(&unc_srv) = None;
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    // 1. Unloaded mutation guard rejects writes with 0 RPCs before LoadTwoStepSettings.
    app.client
        .dispatch(ClientCommand::SaveTwoStepPassword(TwoStepPasswordDraft {
            current_password: None,
            new_password: "initial-secret".into(),
            hint: "my pet".into(),
            recovery_email: Some("me@example.com".into()),
        }));
    app.client.tick();
    assert!(lock(&updates).is_empty());
    assert!(app.client.snapshot_ref().two_step.error.is_some());

    // 2. Load initial status (has_password = false).
    app.client.dispatch(ClientCommand::LoadTwoStepSettings);
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().two_step.loaded));
    assert!(!app.client.snapshot_ref().two_step.has_password);

    // 3. Create password with recovery email -> sends Empty current check + 256-byte verifier hash + extended salt1.
    app.client
        .dispatch(ClientCommand::SaveTwoStepPassword(TwoStepPasswordDraft {
            current_password: None,
            new_password: "initial-secret".into(),
            hint: "my pet".into(),
            recovery_email: Some("me@example.com".into()),
        }));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().two_step.busy));
    assert!(app.client.snapshot_ref().two_step.has_password);
    assert_eq!(app.client.snapshot_ref().two_step.hint, "my pet");
    assert_eq!(
        app.client
            .snapshot_ref()
            .two_step
            .email_unconfirmed_pattern
            .as_deref(),
        Some("me@example.com")
    );
    {
        let sent = lock(&updates);
        assert_eq!(sent.len(), 1);
        assert!(matches!(
            sent[0].password,
            enums::InputCheckPasswordSrp::InputCheckPasswordEmpty(_)
        ));
        assert_eq!(
            sent[0]
                .new_settings
                .new_password_hash
                .as_ref()
                .map(Vec::len),
            Some(256)
        );
        if let Some(enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(
            algo,
        )) = sent[0].new_settings.new_algo.as_ref()
        {
            assert_eq!(algo.salt1.len(), 8 + 32);
        } else {
            panic!("expected SRP KDF algo");
        }
    }

    // 4. Resend and confirm pending recovery email.
    app.client.dispatch(ClientCommand::ResendTwoStepEmail);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().two_step.busy));
    assert_eq!(*lock(&resent_count), 1);

    app.client.dispatch(ClientCommand::ConfirmTwoStepEmail {
        code: "987654".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().two_step.busy));
    assert_eq!(lock(&confirmed_codes).as_slice(), &["987654".to_owned()]);
    assert!(app.client.snapshot_ref().two_step.has_recovery);
    assert!(
        app.client
            .snapshot_ref()
            .two_step
            .email_unconfirmed_pattern
            .is_none()
    );

    // 5. Update recovery email only (leaves new_algo/new_password_hash None) + cancel pending email.
    app.client
        .dispatch(ClientCommand::UpdateTwoStepRecoveryEmail {
            current_password: Some("initial-secret".into()),
            email: "backup@example.com".into(),
        });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().two_step.busy));
    {
        let sent = lock(&updates);
        assert_eq!(sent.len(), 2);
        assert!(matches!(
            sent[1].password,
            enums::InputCheckPasswordSrp::InputCheckPasswordSrp(_)
        ));
        assert!(sent[1].new_settings.new_algo.is_none());
        assert!(sent[1].new_settings.new_password_hash.is_none());
        assert_eq!(
            sent[1].new_settings.email.as_deref(),
            Some("backup@example.com")
        );
    }

    app.client.dispatch(ClientCommand::CancelTwoStepEmail);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().two_step.busy));
    assert_eq!(*lock(&cancelled_count), 1);
    assert!(
        app.client
            .snapshot_ref()
            .two_step
            .email_unconfirmed_pattern
            .is_none()
    );

    // 6. Change password -> sends real SRP proof + new 256-byte verifier hash.
    app.client
        .dispatch(ClientCommand::SaveTwoStepPassword(TwoStepPasswordDraft {
            current_password: Some("initial-secret".into()),
            new_password: "rotated-secret".into(),
            hint: "new hint".into(),
            recovery_email: None,
        }));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().two_step.busy));
    assert_eq!(app.client.snapshot_ref().two_step.hint, "new hint");
    {
        let sent = lock(&updates);
        assert_eq!(sent.len(), 3);
        assert!(matches!(
            sent[2].password,
            enums::InputCheckPasswordSrp::InputCheckPasswordSrp(_)
        ));
        assert_eq!(
            sent[2]
                .new_settings
                .new_password_hash
                .as_ref()
                .map(Vec::len),
            Some(256)
        );
    }

    // 7. Turn off two-step password -> sends SRP proof + empty hash -> has_password = false.
    app.client.dispatch(ClientCommand::DisableTwoStepPassword {
        current_password: "rotated-secret".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().two_step.busy));
    assert!(!app.client.snapshot_ref().two_step.has_password);
    assert!(!app.client.snapshot_ref().two_step.has_recovery);
    assert!(app.client.snapshot_ref().two_step.hint.is_empty());
}

#[test]
fn forgotten_password_recovery_flow_requests_email_and_recovers_authorization() {
    let recovered_codes = Arc::new(Mutex::new(Vec::<String>::new()));
    let rec_srv = Arc::clone(&recovered_codes);

    let mut app = SignedIn::onboarding(move |query| {
        if SendCode::from_bytes(query).is_ok() {
            let sent = enums::auth::SentCode::SentCode(Box::new(types::auth::SentCode {
                r#type: enums::auth::SentCodeType::App(types::auth::SentCodeTypeApp { length: 5 }),
                phone_code_hash: "hash-123".into(),
                next_type: None,
                timeout: Some(60),
            }));
            return Reply::Result(sent.to_bytes());
        }
        if SignIn::from_bytes(query).is_ok() {
            return Reply::Error(401, "SESSION_PASSWORD_NEEDED".into());
        }
        if GetPassword::from_bytes(query).is_ok() {
            return Reply::Result(password_payload(true, true, Some("fav color"), None).to_bytes());
        }
        if RequestPasswordRecovery::from_bytes(query).is_ok() {
            return Reply::Result(
                types::auth::PasswordRecovery {
                    email_pattern: "d***@e***.com".into(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = RecoverPassword::from_bytes(query) {
            lock(&rec_srv).push(req.code);
            let auth =
                enums::auth::Authorization::Authorization(Box::new(types::auth::Authorization {
                    setup_password_required: false,
                    otherwise_relogin_days: None,
                    tmp_sessions: None,
                    future_auth_token: None,
                    user: sample_auth_user(),
                }));
            return Reply::Result(auth.to_bytes());
        }
        Reply::Silence
    });

    app.client.dispatch(ClientCommand::SubmitPhone {
        phone: "+15550001111".into(),
    });
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().auth, AuthStage::EnterCode { .. })));

    app.client.dispatch(ClientCommand::SubmitCode {
        code: "12345".into(),
    });
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().auth,
        AuthStage::EnterPassword {
            has_recovery: true,
            ..
        }
    )));

    // Request recovery email -> transitions into RecoverPassword stage.
    app.client.dispatch(ClientCommand::RequestPasswordRecovery);
    assert!(app.tick_until(|c| matches!(
        &c.snapshot_ref().auth,
        AuthStage::RecoverPassword {
            email_pattern,
            ..
        } if email_pattern == "d***@e***.com"
    )));

    // Cancel returns cleanly to EnterPassword, then re-request enters RecoverPassword again.
    app.client.dispatch(ClientCommand::CancelPasswordRecovery);
    app.client.tick();
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::EnterPassword {
            has_recovery: true,
            ..
        }
    ));

    app.client.dispatch(ClientCommand::RequestPasswordRecovery);
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().auth, AuthStage::RecoverPassword { .. })));

    // Submit recovery code -> completes authorization!
    app.client
        .dispatch(ClientCommand::SubmitPasswordRecoveryCode {
            code: "654321".into(),
        });
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().auth, AuthStage::Authorized)));
    assert_eq!(lock(&recovered_codes).as_slice(), &["654321".to_owned()]);
}

#[test]
fn two_step_debug_formatting_redacts_passwords_and_emailed_codes() {
    let draft = TwoStepPasswordDraft {
        current_password: Some("old-secret-999".into()),
        new_password: "new-secret-888".into(),
        hint: "visible-hint".into(),
        recovery_email: Some("me@example.com".into()),
    };
    let commands = [
        ClientCommand::SubmitPassword {
            password: "login-secret-777".into(),
        },
        ClientCommand::SubmitPasswordRecoveryCode {
            code: "rec-code-666".into(),
        },
        ClientCommand::SaveTwoStepPassword(draft.clone()),
        ClientCommand::DisableTwoStepPassword {
            current_password: "disable-secret-555".into(),
        },
        ClientCommand::UpdateTwoStepRecoveryEmail {
            current_password: Some("email-secret-444".into()),
            email: "me@example.com".into(),
        },
        ClientCommand::ConfirmTwoStepEmail {
            code: "email-code-333".into(),
        },
    ];

    let draft_dbg = format!("{draft:?}");
    assert!(draft_dbg.contains("<redacted>"));
    assert!(draft_dbg.contains("visible-hint"));
    assert!(!draft_dbg.contains("old-secret-999"));
    assert!(!draft_dbg.contains("new-secret-888"));

    let cmds_dbg = format!("{commands:?}");
    assert!(cmds_dbg.contains("<redacted>"));
    for forbidden in [
        "old-secret-999",
        "new-secret-888",
        "login-secret-777",
        "rec-code-666",
        "disable-secret-555",
        "email-secret-444",
        "email-code-333",
    ] {
        assert!(
            !cmds_dbg.contains(forbidden),
            "Debug output leaked sensitive value {forbidden}: {cmds_dbg}"
        );
    }
}
