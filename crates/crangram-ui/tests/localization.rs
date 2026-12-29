//! Headless UI tests for application language switching, Telegram langpack sync,
//! CLDR pluralization preview, locale-aware dates, and RTL layout switching (`X01`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{ClientCommand, ClockFormat, LocalizationState};
use crangram_ui::PreviewCommands;
use scroll::scroll_to;
use support::{conversation, render, render_commands};

#[test]
fn localization_dialog_switches_language_clock_format_and_triggers_rtl_layout() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.localization = LocalizationState::default();

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-localization", 600.0);
    assert!(robot.find_by_tag("settings-localization").click());
    robot.wait_for_motion();

    robot.find_by_tag("localization-dialog").assert_exists();
    let dialog = robot
        .find_by_tag("localization-dialog")
        .bounds()
        .expect("localization dialog bounds");
    let limit = dialog.y + dialog.height - 16.0;

    // 1. Refresh translations & switch to 12-hour clock.
    assert!(robot.find_by_tag("localization-refresh-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "localization-clock-12h", limit);
    assert!(robot.find_by_tag("localization-clock-12h").click());
    robot.wait_for_motion();

    // 2. Load Telegram language list & pick Arabic (RTL).
    scroll_to(&mut robot, "localization-load-btn", limit);
    assert!(robot.find_by_tag("localization-load-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "localization-lang-ar", limit);
    assert!(robot.find_by_tag("localization-lang-ar").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::RefreshLangPack)),
        "expected RefreshLangPack, got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::SetClockFormat(ClockFormat::Hour12))),
        "expected SetClockFormat(Hour12), got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::LoadLanguages)),
        "expected LoadLanguages, got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::SelectLanguage { lang_code } if lang_code == "ar")),
        "expected SelectLanguage(ar), got {cmds:?}"
    );

    // 3. Push RTL Arabic snapshot and verify Cranpose ProvideLayoutDirection(Rtl) renders cleanly
    // with localized Arabic plural & date previews!
    let mut arabic = snap;
    arabic.localization.active_lang_code = "ar".into();
    arabic.localization.plural_code = "ar".into();
    arabic.localization.active_native_name = "العربية".into();
    arabic.localization.rtl = true;
    arabic.localization.clock_format = ClockFormat::Hour12;
    snapshots.set(arabic);
    robot.wait_for_motion();

    robot
        .find_by_tag("localization-plural-preview")
        .assert_exists();
    robot
        .find_by_tag("localization-date-preview")
        .assert_exists();
    robot
        .find_by_tag("localization-bidi-preview")
        .assert_exists();
}

#[test]
fn localization_dialog_supports_russian_slavic_plurals() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.localization = LocalizationState {
        active_lang_code: "ru".into(),
        plural_code: "ru".into(),
        active_native_name: "Русский".into(),
        rtl: false,
        ..LocalizationState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-localization", 600.0);
    assert!(robot.find_by_tag("settings-localization").click());
    robot.wait_for_motion();

    robot
        .find_by_tag("localization-active-summary")
        .assert_exists();
    robot
        .find_by_tag("localization-plural-preview")
        .assert_exists();
}
