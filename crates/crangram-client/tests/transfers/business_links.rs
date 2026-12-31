//! Business owners can inspect and create chat links without resolving them.
use std::sync::{Arc, Mutex};

use crangram_client::{BusinessLinkStatus as Status, ClientCommand};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::account, types},
};

use super::support::{Reply, SignedIn, blobs::lock};

fn entry(slug: &str, views: i32) -> types::BusinessChatLink {
    types::BusinessChatLink {
        link: format!("https://t.me/m/{slug}"),
        message: "Hello".into(),
        entities: None,
        title: Some(slug.into()),
        views,
    }
}

fn list() -> Reply {
    Reply::Result(
        types::account::BusinessChatLinks {
            links: vec![entry("Book", 21)],
            users: vec![],
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn wait_for(app: &mut SignedIn, status: Status) {
    assert!(
        app.tick_until(|c| c.snapshot_ref().self_extended_profile.business_links.status == status)
    );
}

fn create() -> ClientCommand {
    ClientCommand::CreateBusinessLink {
        title: "Returns".into(),
        message: "👋 **Hello**".into(),
    }
}

#[test]
fn view_counts_are_read_only_and_creation_preserves_entities_without_double_submission() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&calls);
    let mut app = SignedIn::new(move |query| {
        assert!(account::ResolveBusinessChatLink::from_bytes(query).is_err());
        if account::GetBusinessChatLinks::from_bytes(query).is_ok() {
            return list();
        }
        if let Ok(req) = account::CreateBusinessChatLink::from_bytes(query) {
            let mut saved = entry("ServerSlug", 0);
            saved.title = req.link.title.clone();
            saved.entities = req.link.entities.clone();
            saved.message.clone_from(&req.link.message);
            lock(&sent).push(req.link);
            return Reply::Result(saved.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadBusinessLinks);
    wait_for(&mut app, Status::Ready);
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .business_links
            .entries[0]
            .views,
        21
    );
    app.client.dispatch(create());
    app.client.dispatch(create());
    wait_for(&mut app, Status::Created);
    let state = &app
        .client
        .snapshot_ref()
        .self_extended_profile
        .business_links;
    assert_eq!(state.entries.len(), 2);
    assert_eq!(state.entries[0].url, "https://t.me/m/ServerSlug");
    assert_eq!(state.entries[0].message, "👋 **Hello**");
    assert_eq!(state.entries[1].views, 21);
    let calls = lock(&calls);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].title.as_deref(), Some("Returns"));
    assert!(
        matches!(calls[0].entities.as_deref(), Some([enums::MessageEntity::Bold(b)]) if b.offset==3 && b.length==5)
    );
}

#[test]
fn an_uncertain_create_needs_refresh_before_retry_and_never_exposes_foreign_links() {
    let calls = Arc::new(Mutex::new(0));
    let sent = Arc::clone(&calls);
    let mut app = SignedIn::new(move |query| {
        if account::GetBusinessChatLinks::from_bytes(query).is_ok() {
            return list();
        }
        if account::CreateBusinessChatLink::from_bytes(query).is_ok() {
            *lock(&sent) += 1;
            let mut bad = entry("invalid", 0);
            bad.link = "https://example.org/m/test".into();
            return Reply::Result(bad.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadBusinessLinks);
    wait_for(&mut app, Status::Ready);
    app.client.dispatch(create());
    wait_for(&mut app, Status::RefreshRequired);
    app.client.dispatch(create());
    app.client.dispatch(ClientCommand::LoadBusinessLinks);
    wait_for(&mut app, Status::Ready);
    assert_eq!(*lock(&calls), 1);
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .business_links
            .entries
            .len(),
        1
    );
}

#[test]
fn subscription_rejection_does_not_offer_creation() {
    let mut app = SignedIn::new(|query| {
        if account::GetBusinessChatLinks::from_bytes(query).is_ok() {
            return Reply::Error(400, "PREMIUM_ACCOUNT_REQUIRED".into());
        }
        assert!(account::CreateBusinessChatLink::from_bytes(query).is_err());
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadBusinessLinks);
    wait_for(&mut app, Status::SubscriptionRequired);
    app.client.dispatch(create());
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .business_links
            .status,
        Status::SubscriptionRequired
    );
}

#[test]
fn editing_keeps_the_link_and_deletion_requires_the_current_record() {
    use crangram_client::BusinessLinkChange;
    let deletions = Arc::new(Mutex::new(Vec::new()));
    let server = Arc::clone(&deletions);
    let mut app = SignedIn::new(move |query| {
        if account::GetBusinessChatLinks::from_bytes(query).is_ok() {
            return list();
        }
        if let Ok(req) = account::EditBusinessChatLink::from_bytes(query) {
            assert_eq!(req.slug, "Book");
            assert_eq!(req.link.title.as_deref(), Some("Pickup"));
            assert_eq!(req.link.message, "Day?");
            let mut updated = entry("Book", 22);
            updated.title = req.link.title;
            updated.message = req.link.message;
            return Reply::Result(updated.to_bytes());
        }
        if let Ok(req) = account::DeleteBusinessChatLink::from_bytes(query) {
            lock(&server).push(req.slug);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadBusinessLinks);
    wait_for(&mut app, Status::Ready);
    let original = app
        .client
        .snapshot_ref()
        .self_extended_profile
        .business_links
        .entries[0]
        .clone();
    app.client.dispatch(ClientCommand::ChangeBusinessLink {
        original: original.clone(),
        change: BusinessLinkChange::Edit {
            title: "Pickup".into(),
            message: "Day?".into(),
        },
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .self_extended_profile
            .business_links
            .entries[0]
            .views
            == 22
    }));
    let edited = app
        .client
        .snapshot_ref()
        .self_extended_profile
        .business_links
        .entries[0]
        .clone();
    assert_eq!(edited.url, original.url);
    assert_eq!(edited.title.as_deref(), Some("Pickup"));
    let remove = |original| ClientCommand::ChangeBusinessLink {
        original,
        change: BusinessLinkChange::Delete,
    };
    app.client.dispatch(remove(original));
    app.client.tick();
    assert!(lock(&deletions).is_empty());
    app.client.dispatch(remove(edited));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .self_extended_profile
            .business_links
            .entries
            .is_empty()
    }));
    assert_eq!(*lock(&deletions), ["Book"]);
}
