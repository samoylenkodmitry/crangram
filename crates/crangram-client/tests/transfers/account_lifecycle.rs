//! Phone number changes (`account.sendChangePhoneCode`, `auth.resendCode`, `auth.cancelCode`,
//! `account.changePhone`) and explicit immediate account deletion (`account.deleteAccount`, `A10`).

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    AuthStage, ClientCommand, DELETE_CONFIRMATION_PHRASE, PhoneChangeStage, SensitiveText,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            account::{ChangePhone, DeleteAccount, GetPassword, SendChangePhoneCode},
            auth::{CancelCode, ResendCode},
        },
        types,
    },
};

use super::support::{Reply, SignedIn};

fn sample_self_user(id: i64, phone: &str) -> enums::User {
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
        id,
        access_hash: Some(42),
        first_name: Some("Dmitrii".into()),
        last_name: None,
        username: Some("owner".into()),
        phone: Some(phone.into()),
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

fn no_password_response() -> Vec<u8> {
    types::account::Password {
        has_recovery: false,
        has_secure_values: false,
        has_password: false,
        current_algo: None,
        srp_b: None,
        srp_id: None,
        hint: None,
        email_unconfirmed_pattern: None,
        new_algo: enums::PasswordKdfAlgo::Unknown(types::PasswordKdfAlgoUnknown),
        new_secure_algo: enums::SecurePasswordKdfAlgo::Unknown(types::SecurePasswordKdfAlgoUnknown),
        secure_random: vec![0; 32],
        pending_reset_date: None,
        login_email_pattern: None,
    }
    .to_bytes()
}

fn two_step_enabled_response(hint: &str) -> Vec<u8> {
    types::account::Password {
        has_recovery: true,
        has_secure_values: false,
        has_password: true,
        current_algo: Some(enums::PasswordKdfAlgo::Unknown(
            types::PasswordKdfAlgoUnknown,
        )),
        srp_b: Some(vec![7; 256]),
        srp_id: Some(999),
        hint: Some(hint.to_owned()),
        email_unconfirmed_pattern: None,
        new_algo: enums::PasswordKdfAlgo::Unknown(types::PasswordKdfAlgoUnknown),
        new_secure_algo: enums::SecurePasswordKdfAlgo::Unknown(types::SecurePasswordKdfAlgoUnknown),
        secure_random: vec![0; 32],
        pending_reset_date: None,
        login_email_pattern: None,
    }
    .to_bytes()
}

#[test]
fn phone_change_sends_resends_cancels_refuses_paid_and_confirms_with_redacted_code() {
    let cancel_count = Arc::new(AtomicUsize::new(0));
    let cancel_dc = Arc::clone(&cancel_count);

    let cmd = ClientCommand::ConfirmChangePhone {
        code: SensitiveText::new("987654".to_owned()),
    };
    let debug = format!("{cmd:?}");
    assert!(
        !debug.contains("987654"),
        "ConfirmChangePhone Debug leaked code: {debug}"
    );

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = SendChangePhoneCode::from_bytes(data) {
            if req.phone_number == "+999999999" {
                return Reply::Result(
                    enums::auth::SentCode::PaymentRequired(Box::new(
                        types::auth::SentCodePaymentRequired {
                            store_product: "paid_sms".into(),
                            phone_code_hash: "paid_hash".into(),
                            support_email_address: "sms@example.com".into(),
                            support_email_subject: "sms".into(),
                            premium_days: 7,
                            currency: "USD".into(),
                            amount: 100,
                        },
                    ))
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::auth::SentCode::SentCode(Box::new(types::auth::SentCode {
                    r#type: enums::auth::SentCodeType::Sms(types::auth::SentCodeTypeSms {
                        length: 5,
                    }),
                    phone_code_hash: "secret_hash_v1".into(),
                    next_type: Some(enums::auth::CodeType::Call(types::auth::CodeTypeCall)),
                    timeout: Some(60),
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = ResendCode::from_bytes(data) {
            assert_eq!(req.phone_code_hash, "secret_hash_v1");
            return Reply::Result(
                enums::auth::SentCode::SentCode(Box::new(types::auth::SentCode {
                    r#type: enums::auth::SentCodeType::Call(types::auth::SentCodeTypeCall {
                        length: 5,
                    }),
                    phone_code_hash: "secret_hash_v2".into(),
                    next_type: None,
                    timeout: Some(30),
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = CancelCode::from_bytes(data) {
            assert_eq!(req.phone_code_hash, "secret_hash_v2");
            cancel_dc.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = ChangePhone::from_bytes(data) {
            assert_eq!(req.phone_number, "+15550109999");
            assert_eq!(req.phone_code_hash, "secret_hash_v1");
            assert_eq!(req.phone_code, "54321");
            return Reply::Result(sample_self_user(1, "+15550109999").to_bytes());
        }
        Reply::Silence
    });

    // 1. Invalid short phone is rejected locally without RPC.
    app.client.dispatch(ClientCommand::SendChangePhoneCode {
        phone_number: "12".into(),
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .account_lifecycle
            .phone_error
            .is_some()
    );

    // 2. PaymentRequired verification is refused honestly.
    app.client.dispatch(ClientCommand::SendChangePhoneCode {
        phone_number: "+999999999".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().account_lifecycle.phone_busy));
    assert!(
        app.client
            .snapshot_ref()
            .account_lifecycle
            .phone_error
            .as_deref()
            .is_some_and(|e| e.contains("payment"))
    );

    // 3. Send code -> Resend -> Cancel verifies hash lifecycle stays out of snapshot.
    app.client.dispatch(ClientCommand::SendChangePhoneCode {
        phone_number: "+1 555 010 9999".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().account_lifecycle.phone_stage,
            PhoneChangeStage::VerifyCode { .. }
        )
    }));
    let snap_debug = format!("{:?}", app.client.snapshot_ref().account_lifecycle);
    assert!(
        !snap_debug.contains("secret_hash_v1"),
        "snapshot leaked phone_code_hash"
    );

    app.client.dispatch(ClientCommand::ResendChangePhoneCode);
    app.client.tick();
    assert!(app.tick_until(|c| {
        matches!(
            &c.snapshot_ref().account_lifecycle.phone_stage,
            PhoneChangeStage::VerifyCode { delivery_label, .. } if delivery_label == "Phone call"
        )
    }));

    app.client.dispatch(ClientCommand::CancelChangePhoneCode);
    app.client.tick();
    assert!(app.tick_until(|_| cancel_count.load(Ordering::SeqCst) == 1));
    assert_eq!(
        app.client.snapshot_ref().account_lifecycle.phone_stage,
        PhoneChangeStage::EnterPhone
    );

    // 4. Re-send and confirm updates account profile phone and increments phone_completed_seq.
    app.client.dispatch(ClientCommand::SendChangePhoneCode {
        phone_number: "+1 555 010 9999".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().account_lifecycle.phone_stage,
            PhoneChangeStage::VerifyCode { .. }
        )
    }));

    app.client.dispatch(ClientCommand::ConfirmChangePhone {
        code: SensitiveText::new("54321"),
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().account_lifecycle.phone_completed_seq == 1));
    assert_eq!(
        app.client.snapshot_ref().account_lifecycle.phone_stage,
        PhoneChangeStage::EnterPhone
    );
    assert!(
        app.client
            .snapshot_ref()
            .account_lifecycle
            .phone_status
            .as_deref()
            .is_some_and(|s| s.contains("+15550109999"))
    );
}

#[test]
fn immediate_account_deletion_requires_confirmation_prompts_for_2fa_and_clears_session_on_success()
{
    let delete_rpcs = Arc::new(AtomicUsize::new(0));
    let delete_dc = Arc::clone(&delete_rpcs);
    let password_step = Arc::new(AtomicUsize::new(0));
    let pw_dc = Arc::clone(&password_step);

    let cmd = ClientCommand::DeleteAccount {
        confirmation_phrase: DELETE_CONFIRMATION_PHRASE.into(),
        reason: "testing".into(),
        password: Some(SensitiveText::new("super-secret-pw")),
    };
    assert!(!format!("{cmd:?}").contains("super-secret-pw"));

    let mut app = SignedIn::new(move |data| {
        if GetPassword::from_bytes(data).is_ok() {
            let n = pw_dc.fetch_add(1, Ordering::SeqCst);
            return if n == 0 {
                Reply::Result(two_step_enabled_response("my-pet"))
            } else {
                Reply::Result(no_password_response())
            };
        }
        if let Ok(req) = DeleteAccount::from_bytes(data) {
            delete_dc.fetch_add(1, Ordering::SeqCst);
            assert_eq!(req.reason, "Switching to another number");
            assert!(req.password.is_none());
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    // 1. Wrong confirmation phrase is blocked immediately with zero RPCs.
    app.client.dispatch(ClientCommand::DeleteAccount {
        confirmation_phrase: "logout".into(),
        reason: String::new(),
        password: None,
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .account_lifecycle
            .delete_error
            .is_some()
    );
    assert_eq!(delete_rpcs.load(Ordering::SeqCst), 0);
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::Authorized
    ));

    // 2. When 2FA is enabled and no password supplied, reports hint & requires_password without deleting.
    app.client.dispatch(ClientCommand::DeleteAccount {
        confirmation_phrase: DELETE_CONFIRMATION_PHRASE.into(),
        reason: "Switching to another number".into(),
        password: None,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().account_lifecycle.delete_busy));
    assert!(
        app.client
            .snapshot_ref()
            .account_lifecycle
            .delete_requires_password,
        "unexpected lifecycle state: {:?}",
        app.client.snapshot_ref().account_lifecycle
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .account_lifecycle
            .delete_password_hint
            .as_deref(),
        Some("my-pet")
    );
    assert_eq!(delete_rpcs.load(Ordering::SeqCst), 0);
    assert!(matches!(
        app.client.snapshot_ref().auth,
        AuthStage::Authorized
    ));

    // 3. Confirmed deletion without 2FA executes account.deleteAccount and clears local auth state.
    app.client.dispatch(ClientCommand::DeleteAccount {
        confirmation_phrase: DELETE_CONFIRMATION_PHRASE.into(),
        reason: "Switching to another number".into(),
        password: None,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !matches!(c.snapshot_ref().auth, AuthStage::Authorized)));
    assert_eq!(delete_rpcs.load(Ordering::SeqCst), 1);
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("deleted"))
    );
}
