//! Business address mutations through the authenticated public client.
use std::sync::{Arc, Mutex};

use crangram_client::{BusinessAddress, BusinessPoint, ClientCommand};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{account::UpdateBusinessLocation, users::GetFullUser},
        types,
    },
};

use super::{
    super::support::{ACCOUNT, Reply, SignedIn, blobs::lock},
    sample_user_full,
};

fn owner(log: Arc<Mutex<Vec<UpdateBusinessLocation>>>) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if GetFullUser::from_bytes(query).is_ok() {
            let mut full = sample_user_full(ACCOUNT, None, None, None, None, 0);
            full.business_location = Some(types::BusinessLocation {
                address: "Market Square".into(),
                geo_point: Some(enums::GeoPoint::GeoPoint(Box::new(types::GeoPoint {
                    lat: 45.123456,
                    long: -21.456789,
                    access_hash: 0,
                    accuracy_radius: None,
                }))),
            });
            return Reply::Result(
                types::users::UserFull {
                    full_user: full,
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = UpdateBusinessLocation::from_bytes(query) {
            let accept = req.address.as_deref() != Some("Decline");
            lock(&log).push(req);
            return Reply::Result(accept.to_bytes());
        }
        Reply::unknown()
    });
    app.client.dispatch(ClientCommand::LoadSelfExtendedProfile);
    assert!(app.tick_until(|c| c.snapshot_ref().self_extended_profile.loaded));
    app
}

fn apply(app: &mut SignedIn, previous: Option<BusinessAddress>, address: Option<BusinessAddress>) {
    app.client
        .dispatch(ClientCommand::UpdateBusinessAddress { previous, address });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().self_extended_profile.busy));
}

fn current(app: &SignedIn) -> Option<BusinessAddress> {
    app.client
        .snapshot_ref()
        .self_extended_profile
        .business_address
        .clone()
}

#[test]
fn owner_must_review_the_current_address_and_telegram_must_accept_the_change() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut app = owner(Arc::clone(&log));
    let original = current(&app).expect("published location");
    assert_eq!(original.address(), "Market Square");
    assert_eq!(
        original.pin().expect("server pin").degrees(),
        (45.123456, -21.456789)
    );
    let edited = BusinessAddress::new("  Трг  ", original.pin()).expect("new address");
    apply(&mut app, None, Some(edited.clone()));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .error
            .is_some()
    );
    assert!(lock(&log).is_empty());
    apply(
        &mut app,
        Some(original.clone()),
        Some(BusinessAddress::new("Decline", None).expect("address")),
    );
    assert_eq!(current(&app).as_ref(), Some(&original));
    assert!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .error
            .is_some()
    );
    apply(&mut app, Some(original.clone()), Some(edited.clone()));
    assert_eq!(current(&app).as_ref(), Some(&edited));
    apply(&mut app, Some(original), None);
    assert_eq!(current(&app).as_ref(), Some(&edited));
    let text_only = BusinessAddress::new(edited.address(), None).expect("without coordinates");
    apply(&mut app, Some(edited), Some(text_only.clone()));
    assert_eq!(current(&app).as_ref(), Some(&text_only));
    apply(&mut app, Some(text_only), None);
    assert_eq!(current(&app), None);
    let sent = lock(&log);
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[1].address.as_deref(), Some("Трг"));
    let Some(enums::InputGeoPoint::InputGeoPoint(pin)) = &sent[1].geo_point else {
        panic!("expected the reviewed pin")
    };
    assert_eq!((pin.lat, pin.long), (45.123456, -21.456789));
    assert_eq!(sent[2].address.as_deref(), Some("Трг"));
    assert!(sent[2].geo_point.is_none());
    assert!(sent[3].address.is_none() && sent[3].geo_point.is_none());
}

#[test]
fn published_addresses_follow_the_telegram_unicode_limit() {
    assert!(BusinessAddress::new("  ", BusinessPoint::new(0., 0.)).is_err());
    assert!(BusinessAddress::new(&"Д".repeat(96), None).is_ok());
    assert!(BusinessAddress::new(&"Д".repeat(97), None).is_err());
}
