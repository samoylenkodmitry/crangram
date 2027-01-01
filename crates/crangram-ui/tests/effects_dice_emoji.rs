//! Headless UI tests for interactive dice cards, message effect replay badges,
//! animated reaction bursts, and the C08 Dice / Effects / Custom Emoji Packs sheet (`C08`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;
#[path = "support/tab.rs"]
mod tab;

use crangram_client::{
    ActiveEffectBurst, AnimatedReactionBurst, ChatMessage, ClientCommand, CustomEmojiMatch,
    CustomEmojiPackSummary, DeliveryState, MessageAttachment, MessageEffectItem,
};
use cranpose::{
    LayoutBox,
    prelude::{Brush, Color, DrawScope, Size, command_draw_scope},
};
use cranpose_ui_graphics::{CommandRecording, DrawPrimitive};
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

fn collect_canvas_at_point(
    node: &LayoutBox,
    at: cranpose::prelude::Point,
    max_extent: f32,
    out: &mut Vec<DrawPrimitive>,
) {
    if node.rect.contains(at.x, at.y)
        && node.rect.width <= max_extent
        && node.rect.height <= max_extent
    {
        for cmd in node.node_data.modifier_slices().draw_commands() {
            let mut rec = CommandRecording::default();
            let mut scope =
                command_draw_scope(Size::new(node.rect.width, node.rect.height), &mut rec);
            cmd.draw(&mut scope);
            out.extend(DrawScope::into_primitives(scope));
        }
    }
    for child in &node.children {
        collect_canvas_at_point(child, at, max_extent, out);
    }
}

fn canvas_primitives_for_tag(
    robot: &mut Robot,
    tag: &str,
) -> (cranpose::prelude::Rect, Vec<DrawPrimitive>) {
    let bounds = robot.find_by_tag(tag).bounds().expect("canvas tag bounds");
    let center = cranpose::prelude::Point::new(
        bounds.x + bounds.width * 0.5,
        bounds.y + bounds.height * 0.5,
    );
    let max_extent = bounds.width.max(bounds.height) + 8.0;
    let mut primitives = Vec::new();
    robot.shell_mut().with_layout_tree(|tree| {
        if let Some(tree) = tree {
            collect_canvas_at_point(tree.root(), center, max_extent, &mut primitives);
        }
    });
    (bounds, primitives)
}

#[test]
fn dice_roll_animates_before_settling_on_server_value_and_respects_reduce_motion() {
    let mut snap = conversation();
    snap.active_messages = vec![
        dice_message(21, "🎲", 6),
        dice_message(22, "🎰", 64),
        dice_message(23, "🎯", 0),
    ];

    let mut robot = render(snap.clone(), |_| {});
    // After render() finishes wait_for_motion(), both rolled dice have settled on server values,
    // while pending roll (value == 0) remains in rolling state.
    robot.find_by_tag("dice-settled-21").assert_exists();
    robot.find_by_text("Rolled 6!").assert_exists();
    robot.find_by_tag("dice-settled-22").assert_exists();
    robot.find_by_text("777 Jackpot!").assert_exists();
    robot.find_by_tag("dice-rolling-23").assert_exists();

    // Tapping the visual restarts the roll animation (`dice-rolling-21`), then settles back.
    assert!(robot.find_by_tag("dice-visual-21").click());
    robot.wait_for_idle();
    robot.find_by_tag("dice-rolling-21").assert_exists();
    robot.wait_for_motion();
    robot.find_by_tag("dice-settled-21").assert_exists();
    drop(robot);

    // With reduce_motion enabled, tapping replay stays immediately settled and reaction burst settles immediately.
    let mut reduced = snap;
    reduced.appearance_prefs.reduce_motion = true;
    reduced.effects_dice_emoji.active_reaction_bursts = vec![AnimatedReactionBurst {
        chat: CHAT,
        message_id: 21,
        emoji: "🔥".into(),
        started_at_ms: 1000,
    }];
    let mut reduced_robot = render(reduced, |_| {});
    reduced_robot.find_by_tag("dice-settled-21").assert_exists();
    reduced_robot
        .find_by_tag("reaction-burst-21")
        .assert_exists();
    reduced_robot
        .find_by_tag("reaction-burst-settled-21")
        .assert_exists();
    assert!(reduced_robot.find_by_tag("dice-visual-21").click());
    reduced_robot.wait_for_idle();
    reduced_robot.find_by_tag("dice-settled-21").assert_exists();
}

#[test]
fn basketball_mid_flight_stays_in_canvas_and_bowling_gutter_leaves_all_pins_upright() {
    let mut snap = conversation();
    snap.active_messages = vec![
        dice_message(31, "🏀", 4),
        dice_message(32, "🎳", 1),
        dice_message(33, "🎳", 6),
    ];

    let mut robot = render(snap, |_| {});
    robot.find_by_tag("dice-settled-31").assert_exists();
    robot.find_by_text("Swish!").assert_exists();
    robot.find_by_tag("dice-settled-32").assert_exists();
    robot.find_by_text("Gutter").assert_exists();
    robot.find_by_tag("dice-settled-33").assert_exists();
    robot.find_by_text("Strike!").assert_exists();

    // Bowling Gutter (value 1) must keep all 6 pins standing at full alpha; Strike (value 6) knocks all 6 down.
    let (gutter_bounds, gutter_prims) = canvas_primitives_for_tag(&mut robot, "dice-visual-32");
    let gutter_pins: Vec<f32> = gutter_prims
        .iter()
        .filter_map(|p| match p {
            DrawPrimitive::RoundRect {
                rect,
                brush: Brush::Solid(color),
                stroke: None,
                ..
            } if rect.width < 8.0 && rect.width > 2.0 => Some(color.a()),
            _ => None,
        })
        .collect();
    assert_eq!(
        gutter_pins.len(),
        6,
        "gutter scene must draw all 6 pins (bounds={gutter_bounds:?}, prims={gutter_prims:?})"
    );
    assert!(
        gutter_pins.iter().all(|&a| a >= 0.99),
        "gutter (value 1) must keep all 6 pins standing upright, got alphas: {gutter_pins:?}"
    );

    let (_, strike_prims) = canvas_primitives_for_tag(&mut robot, "dice-visual-33");
    let strike_pins: Vec<f32> = strike_prims
        .iter()
        .filter_map(|p| match p {
            DrawPrimitive::RoundRect {
                rect,
                brush: Brush::Solid(color),
                stroke: None,
                ..
            } if rect.width < 8.0 && rect.width > 2.0 => Some(color.a()),
            _ => None,
        })
        .collect();
    assert_eq!(strike_pins.len(), 6, "strike scene must draw all 6 pins");
    assert!(
        strike_pins.iter().all(|&a| a < 0.5),
        "strike (value 6) must knock down all 6 pins, got alphas: {strike_pins:?}"
    );

    // Trigger basketball replay and step into mid-flight (~400ms into 860ms tween): the orange ball
    // must remain strictly inside the 48x48 canvas bounds (never scaled by `s` twice).
    let ball_color = Color::from_rgb_u8(0xE8, 0x7A, 0x24);
    assert!(robot.find_by_tag("dice-visual-31").click());
    for _ in 0..24 {
        robot.advance_time(16_666_667);
    }
    robot.wait_for_idle();
    let (b_bounds, b_prims) = canvas_primitives_for_tag(&mut robot, "dice-visual-31");
    let ball_rect = b_prims
        .iter()
        .find_map(|p| match p {
            DrawPrimitive::RoundRect {
                rect,
                brush: Brush::Solid(c),
                stroke: None,
                ..
            } if *c == ball_color => Some(*rect),
            _ => None,
        })
        .expect("basketball circle must be drawn mid-flight");
    assert!(
        ball_rect.x >= 0.0
            && ball_rect.y >= 0.0
            && ball_rect.x + ball_rect.width <= b_bounds.width + 0.5
            && ball_rect.y + ball_rect.height <= b_bounds.height + 0.5,
        "mid-flight basketball {ball_rect:?} escaped canvas bounds {b_bounds:?}"
    );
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

    tab::assert_tabs(
        &mut robot,
        &[("c08-tab-dice", true), ("c08-tab-effects", false)],
    );
    // Switch to Effects tab and arm a free effect.
    robot.find_by_tag("c08-tab-effects").click();
    tab::assert_tabs(
        &mut robot,
        &[("c08-tab-dice", false), ("c08-tab-effects", true)],
    );
    robot.find_by_tag("c08-effect-7001").click();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::SelectMessageEffect(Some(7001))))
    );

    // Switch to Emoji Packs tab, trigger emoticon search, and install a pack.
    robot.find_by_tag("c08-tab-emoji-packs").click();
    tab::assert_tabs(
        &mut robot,
        &[("c08-tab-effects", false), ("c08-tab-emoji-packs", true)],
    );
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

fn pack(id: i64, installed: bool) -> CustomEmojiPackSummary {
    CustomEmojiPackSummary {
        id,
        access_hash: id * 10,
        title: format!("Pack {id}"),
        short_name: format!("pack_{id}"),
        count: 8,
        installed,
        sample_emojis: Vec::new(),
    }
}

fn show_packs(robot: &mut Robot) {
    open_effects(robot);
    assert!(robot.find_by_tag("c08-tab-emoji-packs").click());
    robot.wait_for_motion();
}

#[test]
fn installed_packs_remain_reachable_when_featured_packs_are_available() {
    let mut snap = conversation();
    snap.effects_dice_emoji.featured_emoji_packs = vec![pack(20, false)];
    snap.effects_dice_emoji.installed_emoji_packs = vec![pack(30, true)];
    let sent = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));
    show_packs(&mut robot);
    robot.find_by_text("Pack 20").assert_exists();
    let track = robot
        .find_by_tag("c08-pack-catalog")
        .bounds()
        .expect("catalog");
    assert!(robot.click_at(track.x + track.width * 0.75, track.y + track.height * 0.9));
    robot.wait_for_motion();
    robot.find_by_text("Pack 30").assert_exists();
    assert!(robot.find_by_tag("c08-emoji-pack-remove-30").click());
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UninstallCustomEmojiPack {
            set_id: 30,
            access_hash: 300
        }
    )));
    assert!(robot.find_by_text("Featured").click());
    robot.wait_for_motion();
    robot.find_by_text("Pack 20").assert_exists();
}

#[test]
fn a_long_emoji_pack_search_reaches_the_last_result_at_large_type() {
    let mut snap = conversation();
    snap.effects_dice_emoji.emoji_pack_search_query = "Pack".into();
    snap.effects_dice_emoji.searched_emoji_packs = (1..=18).map(|id| pack(id, false)).collect();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));
    robot.set_viewport(320, 568);
    robot.shell_mut().set_font_scale(1.3);
    robot.wait_for_motion();
    show_packs(&mut robot);
    let area = robot
        .find_by_tag("c08-emoji-pack-list")
        .bounds()
        .expect("pack results");
    let x = area.x + area.width / 2.0;
    for _ in 0..18 {
        if robot
            .find_by_tag("c08-emoji-pack-install-18")
            .bounds()
            .is_some_and(|button| {
                button.y >= area.y && button.y + button.height <= area.y + area.height
            })
        {
            break;
        }
        robot.drag(
            x,
            area.y + area.height * 0.88,
            x,
            area.y + area.height * 0.2,
        );
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("c08-emoji-pack-install-18").click());
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::InstallCustomEmojiPack {
            set_id: 18,
            access_hash: 180,
            short_name,
        } if short_name == "pack_18"
    )));
    assert!(robot.find_by_tag("clear-search").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SearchCustomEmojiPacks { query } if query.is_empty()
    )));
}

#[test]
fn large_picker_tabs_keep_their_label_width_when_the_window_narrows() {
    let mut robot = render(conversation(), |_| {});
    robot.set_viewport(640, 568);
    robot.shell_mut().set_font_scale(1.3);
    robot.wait_for_motion();
    open_effects(&mut robot);
    let width = |robot: &mut Robot| {
        robot
            .find_by_tag("c08-tab-emoji-packs")
            .bounds()
            .expect("tab")
            .width
    };
    let natural = width(&mut robot);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    assert!(width(&mut robot) >= natural);
    assert!(robot.find_by_tag("c08-tab-emoji-packs").click());
    robot.wait_for_motion();
    robot.find_by_tag("c08-emoji-pack-search").assert_exists();
}

#[test]
fn private_chat_reviews_every_shortcut_part_before_an_explicit_send() {
    use crangram_client::{
        QuickReplyAction as Action, QuickReplyStatus as Status, ReplyPart, ReplyReview,
        ReplyShortcut, ShortcutId,
    };
    let mut snap = conversation();
    let review = ReplyReview {
        shortcut: ReplyShortcut {
            id: ShortcutId(3),
            name: "hours".into(),
            count: 2,
        },
        parts: vec![
            ReplyPart {
                id: 24,
                text: "Open today".into(),
                media: None,
            },
            ReplyPart {
                id: 25,
                text: String::new(),
                media: Some("Photo".into()),
            },
        ]
        .into(),
    };
    snap.self_extended_profile.quick_replies.status = Status::Review(review.clone());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::QuickReply(action) = cmd {
            sink.borrow_mut().push(action);
        }
    });
    robot.set_viewport(320, 560);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    let area = robot
        .find_by_tag("composer-attachment-viewport")
        .bounds()
        .expect("tray");
    let entry = robot
        .find_by_tag("composer-quick-replies")
        .bounds()
        .expect("shortcut");
    robot.mouse_move(area.x + area.width / 2.0, area.y + area.height / 2.0);
    robot
        .shell_mut()
        .pointer_scrolled(0.0, -(entry.y + entry.height - area.y));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-quick-replies").click());
    robot.wait_for_motion();
    robot.find_by_text("Open today").assert_exists();
    robot.find_by_text("Photo").assert_exists();
    robot.find_by_text("Send 2 messages").assert_exists();
    assert_eq!(commands.borrow().as_slice(), &[Action::Load]);
    assert!(robot.find_by_tag("quick-reply-send").click());
    robot.wait_for_motion();
    assert_eq!(
        commands.borrow().as_slice(),
        &[Action::Load, Action::Send { chat: CHAT, review }]
    );
}
