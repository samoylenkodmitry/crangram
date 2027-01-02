//! Headless UI tests for contact sharing, static/live location picker, and live stop/expiry controls (`M11`).

#![cfg(feature = "preview")]

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

mod support;

use crangram_client::{
    ClientCommand, ContactSummary, LiveLocationAction, LocationShareMode, MessageAttachment,
    VenueSearchResult,
};
use cranpose_services::{
    BytesBody, HttpError, HttpResponse, StubHttpClient, clear_platform_http_client, http_body_ref,
    set_platform_http_client, unix_time_secs,
};
use support::{CHAT, conversation, render};

static MAP_HTTP_TEST: Mutex<()> = Mutex::new(());

struct HttpGuard;
impl Drop for HttpGuard {
    fn drop(&mut self) {
        clear_platform_http_client();
    }
}

fn synthetic_map_tile_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    let pixels = [0x48, 0x9C, 0x72, 0xFF].repeat(16);
    writer.write_image_data(&pixels).expect("png pixels");
    drop(writer);
    out
}

fn install_offline_http() -> HttpGuard {
    set_platform_http_client(Arc::new(StubHttpClient::new(|req| {
        Err(HttpError::RequestFailed {
            url: req.url.clone(),
            message: "offline test".into(),
        })
    })));
    HttpGuard
}

#[test]
fn attach_menu_opens_empty_location_picker_requires_valid_input_and_dispatches_live_share() {
    let _serial = MAP_HTTP_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _http = install_offline_http();
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-location").click());
    robot.wait_for_motion();
    robot.find_by_tag("location-picker-dialog").assert_exists();
    robot.find_by_tag("location-manual-hint").assert_exists();

    // Empty coordinates keep submit disabled (clicking does not emit SendLocation or close dialog).
    assert!(robot.find_by_tag("location-send-submit").click());
    robot.wait_for_motion();
    robot.find_by_tag("location-picker-dialog").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendLocation(_)))
    );

    // Enter synthetic coordinates directly and choose Live 8h.
    assert!(robot.find_by_tag("location-lat-input").click());
    assert!(robot.shell_mut().on_paste("12.34560"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-lon-input").click());
    assert!(robot.shell_mut().on_paste("-45.67890"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-mode-live").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-period-28800").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-send-submit").click());
    robot.wait_for_motion();

    assert!(!robot.find_by_tag("location-picker-dialog").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendLocation(draft)
            if draft.chat == CHAT
                && (draft.lat - 12.3456).abs() < 1e-4
                && (draft.lon + 45.6789).abs() < 1e-4
                && matches!(
                    draft.mode,
                    LocationShareMode::Live {
                        period_secs: 28_800,
                        ..
                    }
                )
    )));
}

#[test]
fn attach_menu_contact_picker_sends_saved_contact_and_manual_contact() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    snap.contacts.push(ContactSummary {
        user_id: 901,
        access_hash: 9_010,
        name: "Ada Lovelace".into(),
        username: Some("ada".into()),
        phone: Some("+447700900123".into()),
        online: true,
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // 1. Pick saved contact directly from the picker.
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-contact").click());
    robot.wait_for_motion();
    robot.find_by_tag("contact-share-dialog").assert_exists();
    assert!(robot.find_by_tag("contact-share-pick-0").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendContact(draft)
            if draft.chat == CHAT
                && draft.first_name == "Ada"
                && draft.last_name == "Lovelace"
                && draft.phone == "+447700900123"
    )));

    // 2. Re-open and send manual contact details.
    commands.borrow_mut().clear();
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-contact").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("contact-share-first-name").click());
    assert!(robot.shell_mut().on_paste("Alan"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("contact-share-phone").click());
    assert!(robot.shell_mut().on_paste("+447700900456"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("contact-share-submit").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendContact(draft)
            if draft.chat == CHAT
                && draft.first_name == "Alan"
                && draft.phone == "+447700900456"
    )));
}

#[test]
fn outgoing_active_live_location_shows_stop_control_while_stopped_expired_and_incoming_hide_it() {
    let now = unix_time_secs() as i32;
    let mut snap = conversation();

    snap.accounts.active_account = Some(crangram_client::AccountKey::new(
        crangram_mtproto::Environment::Production,
        7,
    ));
    let mut outgoing_live = snap.active_messages[0].clone();
    outgoing_live.id = 801;
    outgoing_live.date = now - 60;
    outgoing_live.outgoing = true;
    outgoing_live.text.clear();
    outgoing_live.attachment = Some(MessageAttachment::GeoLive {
        lat: 12.3456,
        lon: 23.4567,
        period_secs: 3_600,
        proximity_radius: None,
    });

    let mut outgoing_stopped = snap.active_messages[0].clone();
    outgoing_stopped.id = 802;
    outgoing_stopped.date = now - 120;
    outgoing_stopped.outgoing = true;
    outgoing_stopped.text.clear();
    outgoing_stopped.attachment = Some(MessageAttachment::GeoLive {
        lat: 12.3456,
        lon: 23.4567,
        period_secs: 0,
        proximity_radius: None,
    });

    let mut outgoing_expired = snap.active_messages[0].clone();
    outgoing_expired.id = 804;
    outgoing_expired.date = now - 7_200;
    outgoing_expired.outgoing = true;
    outgoing_expired.text.clear();
    outgoing_expired.attachment = Some(MessageAttachment::GeoLive {
        lat: 12.3456,
        lon: 23.4567,
        period_secs: 3_600,
        proximity_radius: None,
    });

    let mut incoming_live = snap.active_messages[0].clone();
    incoming_live.id = 803;
    incoming_live.date = now - 60;
    incoming_live.outgoing = false;
    incoming_live.text.clear();
    incoming_live.attachment = Some(MessageAttachment::GeoLive {
        lat: 48.8566,
        lon: 2.3522,
        period_secs: 900,
        proximity_radius: None,
    });

    snap.active_messages = vec![
        incoming_live,
        outgoing_expired,
        outgoing_stopped,
        outgoing_live,
    ];

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("geo-live-stop-801").assert_exists();
    assert!(!robot.find_by_tag("geo-live-stop-802").exists());
    assert!(!robot.find_by_tag("geo-live-stop-803").exists());
    assert!(!robot.find_by_tag("geo-live-stop-804").exists());
    robot
        .find_by_text("Live Location · Stopped")
        .assert_exists();
    robot
        .find_by_text("Live Location · Expired")
        .assert_exists();

    assert!(robot.find_by_tag("geo-live-stop-801").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateLiveLocation {
            account,
            chat,
            message_id: 801,
            action: LiveLocationAction::Stop,
        } if *chat == CHAT && account.user_id == 7
    )));
}

#[test]
fn interactive_map_canvas_places_pin_zooms_and_searches_and_sends_nearby_venue() {
    let _serial = MAP_HTTP_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let tile_png = synthetic_map_tile_png();
    let requested_urls = Arc::new(Mutex::new(Vec::<String>::new()));
    let urls_sink = Arc::clone(&requested_urls);
    set_platform_http_client(Arc::new(StubHttpClient::new(move |req| {
        urls_sink
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(req.url.clone());
        Ok(HttpResponse::new(
            req.url.clone(),
            200,
            http_body_ref(BytesBody::new(tile_png.clone())),
        ))
    })));
    let _http = HttpGuard;

    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    snap.venue_search.lat = Some(48.8566);
    snap.venue_search.lon = Some(2.3522);
    snap.venue_search.results = vec![
        VenueSearchResult {
            title: "Cafe de Flore".into(),
            address: "172 Bd Saint-Germain".into(),
            lat: 48.854,
            lon: 2.3325,
            provider: "foursquare".into(),
            venue_id: "flore-1".into(),
            venue_type: "food/cafe".into(),
        },
        VenueSearchResult {
            title: "Tokyo Tower".into(),
            address: "4 Chome-2-8 Shibakoen".into(),
            lat: 35.6586,
            lon: 139.7454,
            provider: "foursquare".into(),
            venue_id: "tokyo-1".into(),
            venue_type: "landmark".into(),
        },
    ];

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-location").click());
    robot.wait_for_motion();
    robot.find_by_tag("location-map-canvas").assert_exists();
    // Wait for Web Mercator tile decoding off-thread for Paris (z10: x=518, y=352).
    robot.wait_until(Duration::from_secs(5), |r| {
        r.find_by_tag("location-map-tile-10-518-352").exists()
    });
    robot
        .find_by_tag("location-map-attribution")
        .assert_exists();
    {
        let urls = requested_urls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            urls.iter()
                .any(|u| u == "https://tile.openstreetmap.org/10/518/352.png"),
            "map must request Web Mercator tile URLs through Cranpose HttpClient, saw {urls:?}"
        );
    }

    // In-viewport venue renders a marker on the map; far offscreen venue is clipped/omitted.
    robot
        .find_by_tag("location-map-venue-pin-0")
        .assert_exists();
    assert!(!robot.find_by_tag("location-map-venue-pin-1").exists());

    // Tapping on the map drops a movable pin and populates coordinates for submit & venue search.
    let map = robot
        .find_by_tag("location-map-canvas")
        .bounds()
        .expect("map bounds");
    robot.click_at(map.x + map.width * 0.25, map.y + map.height * 0.25);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-map-zoom-in").click());
    robot.wait_for_motion();
    robot.find_by_text("z11").assert_exists();
    robot.wait_until(Duration::from_secs(5), |_| {
        requested_urls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|u| u.starts_with("https://tile.openstreetmap.org/11/"))
    });

    // Search nearby places around the dropped pin.
    assert!(robot.find_by_tag("location-venue-search-input").click());
    assert!(robot.shell_mut().on_paste("coffee"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-venue-search-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SearchNearbyVenues { chat, query, .. }
            if *chat == CHAT && query == "coffee"
    )));

    // Clicking a returned nearby venue dispatches SendVenue and closes the dialog.
    assert!(robot.find_by_tag("location-venue-row-0").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("location-picker-dialog").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendVenue(draft)
            if draft.chat == CHAT
                && draft.title == "Cafe de Flore"
                && draft.venue_id == "flore-1"
                && draft.provider == "foursquare"
    )));
}
