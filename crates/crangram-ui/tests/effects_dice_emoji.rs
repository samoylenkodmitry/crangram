//! Headless UI tests for interactive dice cards, message effect replay badges,
//! animated reaction bursts, and the C08 Dice / Effects / Custom Emoji Packs sheet (`C08`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ActiveEffectBurst, AnimatedReactionBurst, ChatMessage, ClientCommand, CustomEmojiMatch,
    CustomEmojiPackSummary, DeliveryState, MessageAttachment, MessageEffectItem,
};
use support::{CHAT, Robot, conversation, render};

fn dice_message(id: i64, emoticon: &str, value: i32) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: Some(CHAT),
        sender_name: "Bob".into(),
        outgoing: false,
        text: String::new(),
        entities: Vec::new(),
        date: 1_700_000_100,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: Vec::new(),
        attachment: Some(MessageAttachment::Dice {
            emoticon: emoticon.into(),
            value,
        }),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }
}

const ANIMATION: &[u8] = br#"{"v":"5.7","w":32,"h":32,"fr":30,"ip":0,"op":30,
      "layers":[{"ty":4,"ind":1,"ip":0,"op":30,"shapes":[
      {"ty":"el","p":{"k":[16,16]},"s":{"a":1,"k":[{"t":0,"s":[8,8]},{"t":30,"s":[24,24]}]}},
      {"ty":"fl","c":{"k":[0.1,0.4,1,1]},"o":{"k":100}}]}]}"#;

fn replay_snapshot() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_messages = vec![dice_message(10, "🎰", 64)];
    snap.effects_dice_emoji.available_effects = vec![MessageEffectItem {
        id: 7001,
        emoticon: "🔥".into(),
        static_icon_id: None,
        effect_sticker_id: 1,
        effect_animation_id: None,
        premium_required: false,
    }];
    snap.effects_dice_emoji.active_chat_message_effects = vec![(10, 7001)];
    snap.effects_dice_emoji.active_effect_burst = Some(ActiveEffectBurst {
        playback_id: 1,
        animation: None,
        chat: CHAT,
        message_id: 10,
        effect_id: 7001,
        emoticon: "🔥".into(),
        started_at_ms: 1000,
    });
    snap
}

#[test]
fn dice_card_effect_badge_and_reaction_burst_render_and_dispatch() {
    let mut snap = replay_snapshot();
    snap.effects_dice_emoji.active_reaction_bursts = vec![AnimatedReactionBurst {
        chat: CHAT,
        message_id: 10,
        emoji: "🔥".into(),
        started_at_ms: 1000,
    }];

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));

    robot.find_by_tag("dice-card-10").assert_exists();
    robot.find_by_tag("dice-slots-10").assert_exists();
    robot.find_by_tag("reaction-burst-10").assert_exists();
    assert!(!robot.find_by_text("🔥 Playing effect").exists());
    assert!(!robot.find_by_tag("message-effect-animation").exists());
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::LoadEffectAnimation(1)))
    );

    robot.find_by_tag("dice-reroll-10").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SendDice { chat, emoticon, .. } if *chat == CHAT && emoticon == "🎰"
    )));

    robot.find_by_tag("msg-effect-10").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::ReplayMessageEffect {
            chat,
            message_id: 10,
            effect_id: 7001,
        } if *chat == CHAT
    )));
}

#[test]
fn c08_picker_sheet_switches_tabs_sends_dice_arms_effects_and_installs_emoji_packs() {
    let mut snap = conversation();
    snap.effects_dice_emoji.available_effects = vec![
        MessageEffectItem {
            id: 7001,
            emoticon: "🔥".into(),
            static_icon_id: None,
            effect_sticker_id: 1,
            effect_animation_id: None,
            premium_required: false,
        },
        MessageEffectItem {
            id: 7002,
            emoticon: "👑".into(),
            static_icon_id: None,
            effect_sticker_id: 2,
            effect_animation_id: None,
            premium_required: true,
        },
    ];
    snap.effects_dice_emoji.featured_emoji_packs = vec![CustomEmojiPackSummary {
        id: 300,
        access_hash: 3000,
        title: "Neon Cats".into(),
        short_name: "neon_cats".into(),
        count: 12,
        installed: false,
        sample_emojis: vec!["🐱".into()],
    }];
    snap.effects_dice_emoji.matched_custom_emojis = vec![CustomEmojiMatch {
        document_id: 8001,
        alt: "🔥".into(),
    }];

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));

    // Open attach menu -> open Dice & Effects sheet.
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-effects-dice-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("c08-picker-sheet").assert_exists();

    // Switch to Effects tab and arm a free effect.
    robot.find_by_tag("c08-tab-effects").click();
    robot.find_by_tag("c08-effect-7001").click();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::SelectMessageEffect(Some(7001))))
    );

    // Switch to Emoji Packs tab, trigger emoticon search, and install a pack.
    robot.find_by_tag("c08-tab-emoji-packs").click();
    robot
        .find_by_tag("c08-custom-emoji-matches")
        .assert_exists();
    robot.find_by_tag("c08-emoticon-search-0").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SearchCustomEmojiByEmoticon { emoticon } if emoticon == "🔥"
    )));
    robot.find_by_tag("c08-emoji-pack-install-300").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::InstallCustomEmojiPack {
            set_id: 300,
            access_hash: 3000,
            short_name,
        } if short_name == "neon_cats"
    )));

    // Switch back to Dice tab and send a dart.
    robot.find_by_tag("c08-tab-dice").click();
    robot.find_by_tag("c08-dice-1").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SendDice { chat, emoticon, .. } if *chat == CHAT && emoticon == "🎯"
    )));
}

#[test]
fn effects_show_emoji_and_reach_the_last_choice_on_a_narrow_screen() {
    let mut snap = conversation();
    snap.effects_dice_emoji.available_effects = (1..=18)
        .map(|id| MessageEffectItem {
            id,
            emoticon: if id == 18 { "🎉" } else { "🔥" }.into(),
            static_icon_id: None,
            effect_sticker_id: id,
            effect_animation_id: None,
            premium_required: id == 1,
        })
        .collect();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));
    robot.set_viewport(320, 560);
    robot.wait_for_motion();
    open_effects(&mut robot);
    assert!(!robot.find_by_text("Effect #1").exists());
    robot.find_by_tag("c08-effect-1").click();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SelectMessageEffect(Some(_))))
    );
    let grid = robot
        .find_by_tag("message-effect-grid")
        .bounds()
        .expect("effects grid");
    let x = grid.x + grid.width / 2.0;
    robot.drag(x, grid.y + grid.height * 0.9, x, grid.y + grid.height * 0.1);
    robot.wait_for_motion();
    robot.find_by_text("🎉").assert_exists();
    assert!(robot.find_by_tag("c08-effect-18").click());
    assert!(
        sent.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SelectMessageEffect(Some(18))))
    );
}

fn open_effects(robot: &mut Robot) {
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-effects-dice-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("c08-tab-effects").click());
    robot.wait_for_motion();
}

fn selected_effect() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.effects_dice_emoji
        .available_effects
        .push(MessageEffectItem {
            id: 71,
            emoticon: "🍀".to_owned(),
            static_icon_id: None,
            effect_sticker_id: 41,
            effect_animation_id: None,
            premium_required: true,
        });
    snap.effects_dice_emoji.premium_effects_available = true;
    snap.effects_dice_emoji.selected_effect_id = Some(71);
    snap
}

#[test]
fn selected_effects_are_visible_and_removable_without_reopening_the_picker() {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(selected_effect(), move |cmd| record.borrow_mut().push(cmd));
    robot.find_by_text("🍀 Message effect").assert_exists();
    assert!(robot.find_by_tag("composer-remove-effect").click());
    assert!(
        sent.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SelectMessageEffect(None)))
    );
    open_effects(&mut robot);
    robot.find_by_text("Selected").assert_exists();
    assert!(robot.find_by_tag("c08-effect-71").click());
    assert_eq!(
        sent.borrow()
            .iter()
            .filter(|cmd| matches!(cmd, ClientCommand::SelectMessageEffect(None)))
            .count(),
        2
    );
}

#[test]
fn visible_effect_tiles_request_the_preview_and_keep_the_emoji_on_invalid_data() {
    use crangram_client::{EffectPreview, model::SharedBytes};

    let mut snap = selected_effect();
    snap.effects_dice_emoji
        .previews
        .insert(41, EffectPreview::Available);
    let requests = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&requests);
    let mut robot = render(snap.clone(), move |cmd| {
        if let ClientCommand::LoadEffectPreview(id) = cmd {
            log.borrow_mut().push(id);
        }
    });
    assert!(requests.borrow().is_empty());
    open_effects(&mut robot);
    assert_eq!(*requests.borrow(), [41]);
    drop(robot);

    for (bytes, valid) in [(ANIMATION, true), (b"incomplete".as_slice(), false)] {
        snap.effects_dice_emoji
            .previews
            .insert(41, EffectPreview::Ready(SharedBytes::from(bytes.to_vec())));
        let mut robot = render(snap.clone(), |cmd| {
            assert!(!matches!(cmd, ClientCommand::LoadEffectPreview(_)));
        });
        open_effects(&mut robot);
        assert_eq!(robot.find_by_tag("effect-animation-41").exists(), valid);
        robot.find_by_text("🍀").assert_exists();
        assert!(robot.find_by_tag("c08-effect-71").click());
    }
}

#[test]
fn reduced_motion_keeps_effects_selectable_without_fetching_animations() {
    use crangram_client::EffectPreview;

    let mut snap = selected_effect();
    snap.appearance_prefs.reduce_motion = true;
    snap.effects_dice_emoji
        .previews
        .insert(41, EffectPreview::Available);
    let mut robot = render(snap, |cmd| {
        assert!(!matches!(cmd, ClientCommand::LoadEffectPreview(_)));
    });
    open_effects(&mut robot);
    robot.find_by_text("🍀").assert_exists();
    assert!(robot.find_by_tag("c08-effect-71").click());
}

#[test]
fn groups_never_offer_effects_from_another_conversation() {
    let mut snap = selected_effect();
    let group = crangram_client::ChatId::Group(4);
    snap.dialogs[0].id = group;
    snap.active_chat = Some(group);
    let mut robot = render(snap, |cmd| {
        assert!(!matches!(cmd, ClientCommand::LoadMessageEffects));
    });
    assert!(!robot.find_by_tag("composer-remove-effect").exists());
    open_effects(&mut robot);
    robot
        .find_by_text("Message effects are available in private 1-to-1 chats")
        .assert_exists();
    assert!(!robot.find_by_tag("c08-effect-71").exists());
    assert!(!robot.find_by_tag("c08-effect-clear").exists());
}

#[test]
fn playback_finishes_once_on_the_asset_clock_or_skips_invalid_and_reduced_motion_data() {
    for (data, reduced, visible) in [
        (Some(ANIMATION), false, true),
        (Some(b"incomplete".as_slice()), false, false),
        (None, true, false),
    ] {
        let mut snap = replay_snapshot();
        snap.appearance_prefs.reduce_motion = reduced;
        snap.effects_dice_emoji
            .active_effect_burst
            .as_mut()
            .expect("playback")
            .animation = data.map(|bytes| crangram_client::SharedBytes::from(bytes.to_vec()));
        let sent = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&sent);
        let mut idle = snap.clone();
        idle.effects_dice_emoji.active_effect_burst = None;
        let updates = coroflow::MutableStateFlow::new(idle.clone());
        let source = updates.clone();
        let commands = crangram_ui::PreviewCommands::new(move |cmd| {
            if matches!(cmd, ClientCommand::FinishMessageEffect(1)) {
                let mut next = source.value();
                next.effects_dice_emoji.active_effect_burst = None;
                source.set(next);
            }
            record.borrow_mut().push(cmd);
        })
        .with_snapshots(updates.as_state_flow());
        let mut robot = support::render_commands(idle, commands, None);
        updates.set(snap);
        robot.wait_for_idle();
        assert_eq!(
            robot.find_by_tag("message-effect-animation").exists(),
            visible
        );
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("message-effect-animation").exists());
        assert!(
            !sent
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::LoadEffectAnimation(_)))
        );
        assert_eq!(
            sent.borrow()
                .iter()
                .filter(|cmd| matches!(cmd, ClientCommand::FinishMessageEffect(1)))
                .count(),
            1,
            "visible={visible}, reduced={reduced}"
        );
        assert!(robot.find_by_tag("msg-effect-10").click());
    }
}

#[test]
fn a_remote_effect_change_updates_the_open_composer_without_rewriting_the_draft() {
    let mut snapshot = selected_effect();
    snapshot.dialogs[0].draft = Some("A private draft".into());
    let mut plain = snapshot.clone();
    plain.effects_dice_emoji.selected_effect_id = None;
    let updates = coroflow::MutableStateFlow::new(plain.clone());
    let commands = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::SelectMessageEffect(_) | ClientCommand::SaveDraft { .. }
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(plain.clone(), commands, None);
    assert!(!robot.find_by_tag("composer-remove-effect").exists());
    updates.set(snapshot);
    robot.wait_for_motion();
    robot.find_by_text("🍀 Message effect").assert_exists();
    updates.set(plain);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("composer-remove-effect").exists());
}

#[test]
fn holding_send_opens_effects_and_releasing_keeps_the_private_draft() {
    let mut snap = selected_effect();
    snap.effects_dice_emoji.selected_effect_id = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);
    assert!(robot.find_by_tag("composer-send-btn").long_press());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendText { .. }))
    );
    robot.find_by_tag("message-effect-grid").assert_exists();
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|cmd| matches!(cmd, ClientCommand::LoadMessageEffects))
            .count(),
        1
    );
    assert!(robot.find_by_tag("c08-effect-71").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SelectMessageEffect(Some(71))))
    );
    assert!(!robot.find_by_tag("c08-picker-sheet").exists());
    robot.find_by_text(support::DRAFT).assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendText { .. }))
    );
    assert!(robot.find_by_tag("composer-send-btn").click());
    robot.wait_for_motion();
    assert_eq!(commands.borrow().iter().filter(|cmd| matches!(cmd, ClientCommand::SendText { chat: CHAT, text, .. } if text == support::DRAFT)).count(), 1);
}

#[test]
fn holding_send_keeps_locked_effects_unavailable_and_dismissal_preserves_text() {
    let mut snap = selected_effect();
    snap.effects_dice_emoji.selected_effect_id = None;
    snap.effects_dice_emoji.premium_effects_available = false;
    let mut robot = render(snap, |cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::SelectMessageEffect(_) | ClientCommand::SendText { .. }
        ));
    });
    assert!(robot.find_by_tag("composer-send-btn").long_press());
    robot.wait_for_motion();
    robot.find_by_tag("c08-effect-71").assert_exists();
    robot.find_by_tag("c08-effect-71").click();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("c08-picker-close").click());
    robot.wait_for_motion();
    robot.find_by_text(support::DRAFT).assert_exists();
    assert!(!robot.find_by_tag("c08-picker-sheet").exists());
}
