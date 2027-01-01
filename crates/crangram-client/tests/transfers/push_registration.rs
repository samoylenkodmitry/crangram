//! A platform registration can change without an incoming message.
use std::sync::{Arc, Mutex};

use crangram_client::ClientCommand;
use crangram_tl::{TlDeserialize, TlSerialize, api::functions::account};
use cranpose_services::{
    PushPlatform, PushProvider, PushToken, clear_platform_push_provider, publish_push_token_change,
    set_platform_push_provider,
};

use super::support::{Reply, SignedIn, blobs::lock};

#[derive(Default)]
struct Provider(Mutex<Option<String>>);

impl Provider {
    fn publish(&self, value: Option<&str>) {
        *lock(&self.0) = value.map(str::to_owned);
        publish_push_token_change();
    }
}

impl PushProvider for Provider {
    fn current_token(&self) -> Option<PushToken> {
        lock(&self.0).as_ref().map(|token| PushToken {
            platform: self.platform(),
            token: token.clone(),
        })
    }

    fn request_registration(&self) {}

    fn platform(&self) -> PushPlatform {
        PushPlatform::Fcm
    }
}

struct Installed;

impl Drop for Installed {
    fn drop(&mut self) {
        clear_platform_push_provider();
    }
}

#[test]
fn rotation_during_registration_and_permission_loss_retire_the_correct_tokens() {
    let provider = Arc::new(Provider::default());
    let during_response = Arc::clone(&provider);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let trace = Arc::clone(&requests);
    let mut app = SignedIn::new(move |body| {
        if let Ok(add) = account::RegisterDevice::from_bytes(body) {
            assert_eq!(add.token_type, 2);
            if add.token == "first" {
                during_response.publish(Some("second"));
            }
            lock(&trace).push(format!("add {}", add.token));
        } else if let Ok(remove) = account::UnregisterDevice::from_bytes(body) {
            assert_eq!(remove.token_type, 2);
            lock(&trace).push(format!("remove {}", remove.token));
        } else {
            return Reply::Silence;
        }
        Reply::Result(true.to_bytes())
    });
    set_platform_push_provider(Arc::<Provider>::clone(&provider));
    let _installed = Installed;
    app.client
        .dispatch(ClientCommand::NotificationPermissionGranted);
    provider.publish(Some("first"));
    assert!(app.tick_until(|client| {
        lock(&requests).len() >= 3
            && client
                .snapshot_ref()
                .profile
                .as_ref()
                .is_some_and(|p| p.push_status == "Fcm registered")
    }));
    provider.publish(Some("second"));
    app.client.tick();
    app.client
        .dispatch(ClientCommand::NotificationPermissionRevoked);
    assert!(app.tick_until(|_| lock(&requests).len() >= 4));
    provider.publish(Some("third"));
    app.client.tick();
    assert_eq!(
        lock(&requests).as_slice(),
        ["add first", "remove first", "add second", "remove second"]
    );
    app.client
        .dispatch(ClientCommand::NotificationPermissionGranted);
    assert!(app.tick_until(|client| {
        lock(&requests).len() >= 5
            && client
                .snapshot_ref()
                .profile
                .as_ref()
                .is_some_and(|p| p.push_status == "Fcm registered")
    }));
    provider.publish(None);
    assert!(app.tick_until(|_| lock(&requests).len() >= 6));
    assert_eq!(&lock(&requests)[4..], ["add third", "remove third"]);
}
