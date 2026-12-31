//! End-to-end client tests for Telegram Passport vault encryption (`account.getAllSecureValues`,
//! `account.saveSecureValue`, `account.deleteSecureValue`) and third-party bot authorization
//! (`tg://passport?...` -> `account.getAuthorizationForm` -> `account.acceptAuthorization`)
//! (`README.md:1137`).

use std::sync::{Arc, Mutex};

use crangram_client::{ClientCommand, PassportFieldValues, PassportValueKind};
use crangram_crypto::{
    decrypt_passport_value, normalize_passport_secret, passport_secret_id, pbkdf2_hmac_sha512,
};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, functions, types},
};

use crate::support::{Reply, SignedIn};

const TEST_BOT_RSA_PEM: &str = "-----BEGIN RSA PUBLIC KEY-----\nMIGIAoGAQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAIiIiIiIiK9QAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAASH6AK133ABtTr1BY7PGkCAwEAAQ==\n-----END RSA PUBLIC KEY-----";

fn percent_encode_uri(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            let hi = b >> 4;
            let lo = b & 0x0F;
            out.push(
                char::from_digit(u32::from(hi), 16)
                    .expect("hex")
                    .to_ascii_uppercase(),
            );
            out.push(
                char::from_digit(u32::from(lo), 16)
                    .expect("hex")
                    .to_ascii_uppercase(),
            );
        }
    }
    out
}

#[test]
fn passport_vault_save_authorize_bot_and_delete_round_trip() {
    let saved_payload = Arc::new(Mutex::new(None::<(types::SecureData, i64)>));
    let accepted_creds = Arc::new(Mutex::new(
        None::<(
            i64,
            Vec<types::SecureValueHash>,
            types::SecureCredentialsEncrypted,
        )>,
    ));
    let deleted_types = Arc::new(Mutex::new(Vec::<enums::SecureValueType>::new()));
    let stored_values = Arc::new(Mutex::new(Vec::<types::SecureValue>::new()));

    let saved_slot = Arc::clone(&saved_payload);
    let accepted_slot = Arc::clone(&accepted_creds);
    let deleted_slot = Arc::clone(&deleted_types);
    let values_slot = Arc::clone(&stored_values);

    let mut app = SignedIn::new(move |data| {
        if functions::account::GetAllSecureValues::from_bytes(data).is_ok() {
            let mut w = TlWriter::new();
            w.write_vector(&values_slot.lock().expect("lock"));
            return Reply::Result(w.into_bytes());
        }
        if let Ok(req) = functions::account::SaveSecureValue::from_bytes(data) {
            if let Some(ref sd) = req.value.data {
                *saved_slot.lock().expect("lock") = Some((sd.clone(), req.secure_secret_id));
            }
            let saved = types::SecureValue {
                r#type: req.value.r#type,
                data: req.value.data,
                front_side: None,
                reverse_side: None,
                selfie: None,
                translation: None,
                files: None,
                plain_data: req.value.plain_data,
                hash: vec![0xAA; 32],
            };
            let mut guard = values_slot.lock().expect("lock");
            guard.push(saved.clone());
            return Reply::Result(saved.to_bytes());
        }
        if let Ok(req) = functions::account::GetAuthorizationForm::from_bytes(data) {
            let current = values_slot.lock().expect("lock").clone();
            let form = types::account::AuthorizationForm {
                required_types: vec![enums::SecureRequiredType::SecureRequiredType(
                    types::SecureRequiredType {
                        native_names: false,
                        selfie_required: false,
                        translation_required: false,
                        r#type: PassportValueKind::PersonalDetails.to_tl(),
                    },
                )],
                values: current,
                errors: Vec::new(),
                users: Vec::new(),
                privacy_policy_url: Some("https://passport-demo.example/privacy".into()),
            };
            assert_eq!(req.bot_id, 777);
            assert_eq!(req.public_key, TEST_BOT_RSA_PEM);
            return Reply::Result(form.to_bytes());
        }
        if let Ok(req) = functions::account::AcceptAuthorization::from_bytes(data) {
            *accepted_slot.lock().expect("lock") =
                Some((req.bot_id, req.value_hashes, req.credentials));
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::account::DeleteSecureValue::from_bytes(data) {
            deleted_slot.lock().expect("lock").extend(req.types);
            values_slot.lock().expect("lock").clear();
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    // 1. Open and unlock the Passport vault.
    app.client.dispatch(ClientCommand::OpenPassport);
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().passport.open && !c.snapshot().passport.busy));

    app.client.dispatch(ClientCommand::UnlockPassport {
        password: "cloud-passport-secret".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().passport.unlocked && !c.snapshot().passport.busy));

    // 2. Save Personal Details and confirm the wire payload is genuinely AES-256-CBC encrypted
    // and decrypts back with the session's derived master secret.
    app.client.dispatch(ClientCommand::SavePassportValue {
        kind: PassportValueKind::PersonalDetails,
        fields: Box::new(PassportFieldValues {
            first_name: "Ada".into(),
            last_name: "Lovelace".into(),
            country_code: "GB".into(),
            ..PassportFieldValues::default()
        }),
    });
    app.client.tick();
    assert!(
        app.tick_until(|c| c.snapshot().passport.entries.len() == 1 && !c.snapshot().passport.busy)
    );

    let (wire_data, wire_secret_id) = saved_payload
        .lock()
        .expect("lock")
        .clone()
        .expect("saveSecureValue encrypted payload");
    let user_id = app.client.snapshot().profile.map_or(0, |p| p.user_id);
    let derived = pbkdf2_hmac_sha512(
        b"cloud-passport-secret",
        format!("crangram-passport:{user_id}").as_bytes(),
        100_000,
    );
    let mut raw_master = [0u8; 32];
    raw_master.copy_from_slice(&derived[..32]);
    let master = normalize_passport_secret(raw_master);
    assert_eq!(wire_secret_id, passport_secret_id(&master));
    let data_hash: [u8; 32] = wire_data
        .data_hash
        .as_slice()
        .try_into()
        .expect("32-byte hash");
    let (plain_json, _val_secret) =
        decrypt_passport_value(&wire_data.data, &data_hash, &wire_data.secret, &master)
            .expect("decrypt saved wire SecureData");
    let json_text = String::from_utf8(plain_json).expect("utf8 json");
    assert!(json_text.contains(r#""first_name":"Ada""#), "{json_text}");
    assert!(
        json_text.contains(r#""last_name":"Lovelace""#),
        "{json_text}"
    );
    assert!(json_text.contains(r#""country_code":"GB""#), "{json_text}");

    // 3. Open a tg://passport?... deep link, inspect the loaded form, and approve sharing.
    let link = format!(
        "tg://passport?bot_id=777&scope={}&public_key={}&nonce=verify-nonce-42",
        percent_encode_uri(r#"{"data":["personal_details"],"v":1}"#),
        percent_encode_uri(TEST_BOT_RSA_PEM),
    );
    app.client.dispatch(ClientCommand::OpenTelegramLink(link));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().passport.auth_form.is_some() && !c.snapshot().passport.busy));
    let form = app.client.snapshot().passport.auth_form.expect("auth form");
    assert_eq!(form.required_items.len(), 1);
    assert_eq!(
        form.required_items[0].kind,
        PassportValueKind::PersonalDetails
    );
    assert!(form.required_items[0].present_in_vault);
    assert_eq!(
        form.privacy_policy_url.as_deref(),
        Some("https://passport-demo.example/privacy")
    );

    app.client
        .dispatch(ClientCommand::AcceptPassportAuthorization);
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot()
            .passport
            .auth_form
            .as_ref()
            .is_some_and(|f| f.accepted)
            && !c.snapshot().passport.busy
    }));
    let (bot_id, hashes, creds) = accepted_creds
        .lock()
        .expect("lock")
        .clone()
        .expect("acceptAuthorization payload");
    assert_eq!(bot_id, 777);
    assert_eq!(hashes.len(), 1);
    assert_eq!(hashes[0].hash, vec![0xAA; 32]);
    assert_eq!(creds.hash.len(), 32);
    assert_eq!(creds.secret.len(), 128, "1024-bit RSA-OAEP-SHA1 ciphertext");
    assert!(!creds.data.is_empty());

    // 4. Delete the stored Passport value and verify removal.
    app.client.dispatch(ClientCommand::DeletePassportValue {
        kind: PassportValueKind::PersonalDetails,
    });
    app.client.tick();
    assert!(
        app.tick_until(|c| c.snapshot().passport.entries.is_empty() && !c.snapshot().passport.busy)
    );
    assert_eq!(deleted_types.lock().expect("lock").len(), 1);
}
