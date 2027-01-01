//! End-to-end verification of:
//! 1. App-only local passcode PIN (`AppLock` without OS biometrics),
//! 2. Independent "Hide read time in private chats" toggle (`GlobalPrivacySettings.hide_read_marks`),
//! 3. Automatic cached media retention selector & manual expired-cache prune (`CacheRetention`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
#[path = "support/settings.rs"]
mod settings_page;
mod support;

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{Arc, Mutex},
};

use crangram_client::{
    AccountProfile, AppLock, ArchiveBehaviorPatch, ArchiveSettingsState, CacheRetention,
    ClientCommand, DataUsageSettingsState,
};
use crangram_ui::PreviewCommands;
use cranpose_services::{
    BlobStore, BlobStoreError, LifecycleState, clear_platform_blob_store, dispatch_lifecycle_state,
    set_platform_blob_store, set_platform_device_authenticator,
};
use scroll::scroll_to;
use support::{Robot, conversation, render, render_commands};

static LOCK_STORAGE_MUTEX: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct MemoryStore(Mutex<HashMap<(String, String), Vec<u8>>>);

impl BlobStore for MemoryStore {
    fn read(&self, ns: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        Ok(self
            .0
            .lock()
            .expect("store")
            .get(&(ns.to_owned(), key.to_owned()))
            .cloned())
    }
    fn write(&self, ns: &str, key: &str, bytes: &[u8]) -> Result<(), BlobStoreError> {
        self.0
            .lock()
            .expect("store")
            .insert((ns.to_owned(), key.to_owned()), bytes.to_vec());
        Ok(())
    }
    fn remove(&self, ns: &str, key: &str) -> Result<(), BlobStoreError> {
        self.0
            .lock()
            .expect("store")
            .remove(&(ns.to_owned(), key.to_owned()));
        Ok(())
    }
    fn list_keys(&self, ns: &str) -> Result<Vec<String>, BlobStoreError> {
        Ok(self
            .0
            .lock()
            .expect("store")
            .keys()
            .filter(|(n, _)| n == ns)
            .map(|(_, k)| k.clone())
            .collect())
    }
}

fn launch_with_lock() -> Robot {
    let mut snap = conversation();
    snap.active_chat = None;
    render_commands(
        snap,
        PreviewCommands::default().with_app_lock(AppLock::restore()),
        None,
    )
}

fn tap(robot: &mut Robot, tag: &str) {
    assert!(robot.find_by_tag(tag).click(), "expected clickable {tag}");
    robot.wait_for_motion();
}

fn type_setting(robot: &mut Robot, tag: &str, text: &str) {
    settings_page::tap_setting(robot, tag);
    assert!(robot.shell_mut().on_paste(text), "paste into {tag}");
    robot.wait_for_motion();
}

fn type_into(robot: &mut Robot, tag: &str, text: &str) {
    tap(robot, tag);
    assert!(robot.shell_mut().on_paste(text), "paste into {tag}");
    robot.wait_for_motion();
}

#[test]
fn local_app_passcode_pin_works_without_os_biometrics_and_survives_restart() {
    let _guard = LOCK_STORAGE_MUTEX
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let store = Arc::new(MemoryStore::default());
    set_platform_blob_store(Arc::<MemoryStore>::clone(&store));
    // Simulate a platform with no OS screen-lock authenticator (e.g. Linux / CranOS).
    set_platform_device_authenticator(None);
    dispatch_lifecycle_state(LifecycleState::Resumed);

    let mut robot = launch_with_lock();
    support::open_settings(&mut robot);
    robot.find_by_tag("settings-app-lock-card").assert_exists();
    robot.find_by_tag("settings-pin-section").assert_exists();

    // 1. Enable a 4-digit local passcode PIN.
    type_setting(&mut robot, "settings-pin-new", "2580");
    type_setting(&mut robot, "settings-pin-confirm", "2580");
    settings_page::tap_setting(&mut robot, "settings-pin-save");
    robot.find_by_tag("lock-now").assert_exists();

    // 2. Lock immediately: private content hides and PIN form appears.
    settings_page::tap_setting(&mut robot, "lock-now");
    robot.find_by_tag("app-locked").assert_exists();
    robot.find_by_tag("unlock-pin-input").assert_exists();
    assert!(!robot.find_by_tag("open-menu-btn").exists());
    assert!(!robot.find_by_tag("unlock-device").exists());

    // 3. Wrong PIN stays locked and shows feedback.
    type_into(&mut robot, "unlock-pin-input", "0000");
    tap(&mut robot, "unlock-pin-submit");
    robot.find_by_tag("app-locked").assert_exists();
    robot.find_by_tag("unlock-pin-error").assert_exists();
    drop(robot);

    // 4. Restarting the app restores Locked state with PIN required.
    let mut robot = launch_with_lock();
    robot.find_by_tag("app-locked").assert_exists();
    robot.find_by_tag("unlock-pin-input").assert_exists();

    // 5. Correct PIN unlocks and restores access.
    type_into(&mut robot, "unlock-pin-input", "2580");
    tap(&mut robot, "unlock-pin-submit");
    robot.find_by_tag("open-menu-btn").assert_exists();

    // 6. Removing the PIN requires the current PIN and disables app lock across restart.
    support::open_settings(&mut robot);
    type_setting(&mut robot, "settings-pin-current", "2580");
    settings_page::tap_setting(&mut robot, "settings-pin-remove");
    drop(robot);

    let mut robot = launch_with_lock();
    robot.find_by_tag("open-menu-btn").assert_exists();
    assert!(!robot.find_by_tag("app-locked").exists());
    drop(robot);

    clear_platform_blob_store();
}

#[test]
fn settings_hide_read_time_toggle_dispatches_global_privacy_patch() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 7,
        first_name: "Alice".into(),
        last_name: String::new(),
        username: Some("alice".into()),
        phone: None,
        dc_id: 2,
        environment: "Production".into(),
        secret_chat_count: 0,
        cached_blobs: 0,
        push_status: "Inactive".into(),
        avatar_bytes: None,
    });
    snap.archive_settings = ArchiveSettingsState {
        loaded: true,
        archive_and_mute_new_noncontact_peers: false,
        keep_archived_unmuted: true,
        keep_archived_folders: false,
        hide_read_marks: false,
        ..ArchiveSettingsState::default()
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    support::open_settings(&mut robot);
    scroll_to(&mut robot, "settings-privacy-hide-read-time", 600.0);
    tap(&mut robot, "settings-privacy-hide-read-time");

    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::UpdateArchiveSettings(ArchiveBehaviorPatch {
                archive_and_mute_new_noncontact_peers: false,
                keep_archived_unmuted: true,
                keep_archived_folders: false,
                hide_read_marks: Some(true),
            })
        )),
        "expected UpdateArchiveSettings with hide_read_marks=Some(true), got {:?}",
        commands.borrow()
    );
}

#[test]
fn data_usage_dialog_selects_cache_retention_and_triggers_prune() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.data_usage = DataUsageSettingsState {
        cache_retention: CacheRetention::OneMonth,
        pending_retention_chats: 2,
        ..DataUsageSettingsState::default()
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    support::open_settings(&mut robot);
    scroll_to(&mut robot, "settings-data-usage", 600.0);
    tap(&mut robot, "settings-data-usage");
    robot.find_by_tag("data-usage-dialog").assert_exists();

    scroll_to(&mut robot, "data-cache-retention-1d", 560.0);
    tap(&mut robot, "data-cache-retention-1d");
    scroll_to(&mut robot, "data-cache-pending", 560.0);
    robot
        .find_by_text("Cleanup will resume for 2 chats when Telegram confirms the chat type.")
        .assert_exists();
    scroll_to(&mut robot, "data-cache-prune-now", 560.0);
    tap(&mut robot, "data-cache-prune-now");

    let recorded = commands.borrow();
    assert!(
        recorded.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SetCacheRetention(CacheRetention::OneDay)
        )),
        "expected SetCacheRetention(OneDay), got {recorded:?}"
    );
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::PruneExpiredCache)),
        "expected PruneExpiredCache, got {recorded:?}"
    );
}

#[test]
fn chat_cache_exception_search_changes_only_the_selected_chat_and_restores_the_default() {
    use crangram_client::{CacheScope, ChatId};
    let mut snap = conversation();
    snap.active_chat = None;
    let mut target = snap.dialogs[0].clone();
    target.id = ChatId::Channel(55);
    target.title = "Reading Group".into();
    let id = target.id;
    target.is_channel = false;
    snap.dialogs.push(target);
    let source = coroflow::MutableStateFlow::new(snap.clone());
    let updates = source.clone();
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let commands = PreviewCommands::new(move |command| match command {
        ClientCommand::SetCacheException { scope, retention } => {
            log.borrow_mut().push((scope, retention));
            let mut snapshot = updates.value();
            if let Some(window) = retention {
                snapshot.data_usage.cache_exceptions.insert(scope, window);
            } else {
                snapshot.data_usage.cache_exceptions.remove(&scope);
            }
            updates.set(snapshot);
        }
        ClientCommand::SetCacheRetention(_) => panic!("editing one chat must preserve the default"),
        _ => {}
    })
    .with_snapshots(source.as_state_flow());
    let mut robot = render_commands(snap, commands, None);
    support::open_settings(&mut robot);
    scroll_to(&mut robot, "settings-data-usage", 600.0);
    tap(&mut robot, "settings-data-usage");
    scroll_to(&mut robot, "data-retention-groups", 560.0);
    tap(&mut robot, "data-retention-groups");
    tap(&mut robot, "data-exception-week");
    scroll_to(&mut robot, "data-chat-exceptions", 560.0);
    robot.find_by_text("Chat exceptions (0)").assert_exists();
    tap(&mut robot, "data-chat-exceptions");
    type_into(&mut robot, "data-exception-search", "READING");
    let target = format!("data-exception-chat-{}", id.stable_key());
    let original = format!("data-exception-chat-{}", support::CHAT.stable_key());
    assert!(!robot.find_by_tag(&original).exists());
    tap(&mut robot, &target);
    robot
        .find_by_text(format!("Use default ({})", CacheRetention::OneWeek.label()).as_str())
        .assert_exists();
    tap(&mut robot, "data-exception-forever");
    robot.find_by_text("Forever").assert_exists();
    tap(&mut robot, &target);
    tap(&mut robot, "data-exception-default");
    assert_eq!(
        &*changes.borrow(),
        &[
            (CacheScope::Groups, Some(CacheRetention::OneWeek)),
            (CacheScope::Chat(id), Some(CacheRetention::Forever)),
            (CacheScope::Chat(id), None)
        ]
    );
    let snapshot = source.value();
    assert_eq!(snapshot.data_usage.cache_exceptions.len(), 1);
    assert_eq!(
        snapshot.data_usage.category_retention(CacheScope::Groups),
        CacheRetention::OneWeek
    );
}
