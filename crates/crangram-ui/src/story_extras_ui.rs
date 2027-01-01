//! Story overlay editor (`L937`), repost attribution & action (`L938`), and Live Story broadcast UI (`L939`).

use std::sync::Arc;

use crangram_client::{
    LiveStoryEndAction, StartLiveStoryRequest, StoriesState, StoryAudience, StoryCaptionPosition,
    StoryEntry, StoryLinkOverlay, StoryMusicOverlay, StoryOverlays, StoryReactionOverlay,
    StoryRepostSource,
};
use cranpose::{
    TextFieldBuffer,
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, MutableState,
        Row, RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment,
        composable, key, local_uri_handler, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::StoriesViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, glass_modal_modifier, single_line_options,
    },
};

const STORY_OVERLAY_REACTIONS: &[&str] = &["🔥", "❤️", "👏", "🎉"];

#[derive(Clone, PartialEq)]
pub(crate) struct StoryOverlayEditorState {
    pub(crate) caption_pos: MutableState<StoryCaptionPosition>,
    pub(crate) link_field: TextFieldState,
    pub(crate) music_title_field: TextFieldState,
    pub(crate) music_artist_field: TextFieldState,
    pub(crate) reaction_emoji: MutableState<Option<String>>,
    pub(crate) reaction_dark: MutableState<bool>,
    pub(crate) reaction_flipped: MutableState<bool>,
}

#[composable]
pub(crate) fn remember_story_overlay_editor(initial: StoryOverlays) -> StoryOverlayEditorState {
    let caption_pos = rememberMutableStateOf(move || initial.caption_pos);
    let init_link = initial
        .link
        .as_ref()
        .map_or("", |l| l.url.as_str())
        .to_owned();
    let init_music_title = initial
        .music
        .as_ref()
        .map_or("", |m| m.title.as_str())
        .to_owned();
    let init_music_artist = initial
        .music
        .as_ref()
        .map_or("", |m| m.performer.as_str())
        .to_owned();
    let init_emoji = initial.reaction.as_ref().map(|r| r.emoji.clone());
    let init_dark = initial.reaction.as_ref().is_some_and(|r| r.dark);
    let init_flipped = initial.reaction.as_ref().is_some_and(|r| r.flipped);

    let link_field = remember(move || TextFieldState::new(init_link)).with(|s| *s);
    let music_title_field = remember(move || TextFieldState::new(init_music_title)).with(|s| *s);
    let music_artist_field = remember(move || TextFieldState::new(init_music_artist)).with(|s| *s);
    let reaction_emoji = rememberMutableStateOf(move || init_emoji);
    let reaction_dark = rememberMutableStateOf(move || init_dark);
    let reaction_flipped = rememberMutableStateOf(move || init_flipped);

    StoryOverlayEditorState {
        caption_pos,
        link_field,
        music_title_field,
        music_artist_field,
        reaction_emoji,
        reaction_dark,
        reaction_flipped,
    }
}

impl StoryOverlayEditorState {
    pub(crate) fn build_overlays(&self) -> StoryOverlays {
        let link_url = self.link_field.text().trim().to_owned();
        let link = (!link_url.is_empty()).then_some(StoryLinkOverlay {
            url: link_url,
            x_permille: 500,
            y_permille: 640,
        });
        let music_title = self.music_title_field.text().trim().to_owned();
        let music_artist = self.music_artist_field.text().trim().to_owned();
        let music = (!music_title.is_empty()).then_some(StoryMusicOverlay {
            title: music_title,
            performer: music_artist,
            document_id: None,
            access_hash: 0,
            file_reference: Vec::new(),
        });
        let reaction = self
            .reaction_emoji
            .get_non_reactive()
            .map(|emoji| StoryReactionOverlay {
                emoji,
                dark: self.reaction_dark.get_non_reactive(),
                flipped: self.reaction_flipped.get_non_reactive(),
                x_permille: 720,
                y_permille: 300,
            });
        StoryOverlays {
            caption_pos: self.caption_pos.get_non_reactive(),
            link,
            reaction,
            music,
        }
    }
}

#[composable]
pub(crate) fn StoryOverlayControls(
    editor: StoryOverlayEditorState,
    prefix: &'static str,
    palette: CrangramPalette,
) {
    let pos = editor.caption_pos.get();
    let emoji_now = editor.reaction_emoji.get();
    let dark_now = editor.reaction_dark.get();
    let flipped_now = editor.reaction_flipped.get();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("{prefix}-overlays-panel")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let emoji_now = emoji_now.clone();
            Text(
                format!(
                    "Story Overlays · Caption ({}%, {}%)",
                    pos.x_permille / 10,
                    pos.y_permille / 10
                ),
                Modifier::empty().test_tag(format!("{prefix}-caption-pos")),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(4.0)
                    .cross_axis_spacing(4.0),
                move || {
                    for (label, suffix, dx, dy) in [
                        ("Up", "up", 0i16, -80i16),
                        ("Down", "down", 0, 80),
                        ("Left", "left", -80, 0),
                        ("Right", "right", 80, 0),
                    ] {
                        PillButton(
                            label.to_owned(),
                            palette.surface_elevated,
                            palette.text_primary,
                            Modifier::empty().test_tag(format!("{prefix}-caption-{suffix}")),
                            move || {
                                let cur = editor.caption_pos.get_non_reactive();
                                editor.caption_pos.set(cur.nudged(dx, dy));
                            },
                        );
                    }
                },
            );
            StyledTextField(
                editor.link_field,
                InputFieldSpec::single_line("Link overlay URL (https://…)"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag(format!("{prefix}-link-input")),
                palette,
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    StyledTextField(
                        editor.music_title_field,
                        InputFieldSpec::single_line("Music title"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("{prefix}-music-title")),
                        palette,
                    );
                    StyledTextField(
                        editor.music_artist_field,
                        InputFieldSpec::single_line("Artist"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("{prefix}-music-artist")),
                        palette,
                    );
                },
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for (idx, emoji) in STORY_OVERLAY_REACTIONS.iter().enumerate() {
                        let active = emoji_now.as_deref() == Some(*emoji);
                        let target = (!active).then(|| (*emoji).to_owned());
                        PillButton(
                            (*emoji).to_owned(),
                            if active {
                                palette.accent
                            } else {
                                palette.surface_elevated
                            },
                            if active {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().test_tag(format!("{prefix}-reaction-{idx}")),
                            move || editor.reaction_emoji.set(target.clone()),
                        );
                    }
                    if emoji_now.is_some() {
                        PillButton(
                            if dark_now { "Dark: On" } else { "Dark: Off" }.to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty().test_tag(format!("{prefix}-reaction-dark")),
                            move || editor.reaction_dark.set(!dark_now),
                        );
                        PillButton(
                            if flipped_now {
                                "Flipped: On"
                            } else {
                                "Flipped: Off"
                            }
                            .to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty().test_tag(format!("{prefix}-reaction-flip")),
                            move || editor.reaction_flipped.set(!flipped_now),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
pub(crate) fn StoryOverlayAndRepostBadges(
    story: &StoryEntry,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let repost = story.repost_source.clone();
    let link = story.overlays.link.clone();
    let music = story.overlays.music.clone();
    let reaction = story.overlays.reaction.clone();
    let pos = story.overlays.caption_pos;
    let peer = story.peer;
    let story_id = story.id;
    let noforwards = story.noforwards;
    let outgoing = story.outgoing;

    if let Some(source) = repost {
        Text(
            source.attribution_label(),
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface_elevated)
                .rounded_corners(8.0)
                .padding_symmetric(8.0, 4.0)
                .test_tag("story-repost-attribution"),
            text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
        );
    }
    if pos != StoryCaptionPosition::default() {
        Text(
            format!(
                "Caption position: {}%, {}%",
                pos.x_permille / 10,
                pos.y_permille / 10
            ),
            Modifier::empty().test_tag("story-viewer-caption-pos"),
            text_style(11.0, FontWeight::NORMAL, palette.text_muted),
        );
    }
    if let Some(link_item) = link {
        let uri = local_uri_handler().current();
        let url_open = link_item.url.clone();
        PillButton(
            format!("Link: {}", link_item.url),
            palette.accent_soft,
            palette.accent_text,
            Modifier::empty().test_tag("story-viewer-link-overlay"),
            move || {
                let _ = uri.open_uri(&url_open);
            },
        );
    }
    if let Some(track) = music {
        let label = if track.performer.is_empty() {
            format!("♪ {}", track.title)
        } else {
            format!("♪ {} — {}", track.title, track.performer)
        };
        Text(
            label,
            Modifier::empty().test_tag("story-viewer-music-overlay"),
            text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
        );
    }
    if let Some(sticker) = reaction {
        let style_tag = match (sticker.dark, sticker.flipped) {
            (true, true) => " · dark · flipped",
            (true, false) => " · dark",
            (false, true) => " · flipped",
            (false, false) => "",
        };
        Text(
            format!("Reaction Sticker: {}{style_tag}", sticker.emoji),
            Modifier::empty().test_tag("story-viewer-reaction-overlay"),
            text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    if !outgoing {
        PillButtonEnabled(
            if noforwards {
                "Repost Blocked (Protected)"
            } else {
                "Repost to Story"
            }
            .to_owned(),
            palette.surface_elevated,
            if noforwards {
                palette.text_muted
            } else {
                palette.accent_text
            },
            !noforwards,
            Modifier::empty().test_tag("story-repost-btn"),
            move || vm.get().on_open_repost_story(peer, story_id),
        );
    }
}

#[composable]
pub(crate) fn PendingRepostBanner(source: StoryRepostSource, palette: CrangramPalette) {
    let label = source.attribution_label();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.accent_soft)
            .rounded_corners(10.0)
            .padding(8.0)
            .test_tag("story-composer-repost-banner"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
        move || {
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            Text(
                "Original attribution is preserved and audience restrictions apply.",
                Modifier::empty(),
                text_style(11.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}

#[composable]
pub(crate) fn LiveStoryDialog(
    state: Arc<StoriesState>,
    vm: Handle<StoriesViewModel>,
    palette: CrangramPalette,
) {
    let caption_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let comment_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let audience = rememberMutableStateOf(|| StoryAudience::Everyone);
    let messages_enabled = rememberMutableStateOf(|| true);
    let rtmp_stream = rememberMutableStateOf(|| false);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let on_close = Callback::new(move || vm.get().on_close_live_story());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let close_hdr = on_close.clone();
            Box(
                glass_modal_modifier(
                    place
                        .padding(10.0)
                        .width_in(310.0, 480.0)
                        .height_in(0.0, 620.0)
                        .fill_max_width(),
                    22.0,
                    palette,
                )
                .clip_to_bounds()
                .keep_taps()
                .test_tag("live-story-dialog"),
                BoxSpec::new(),
                move || {
                    let state = Arc::clone(&state);
                    let close_col = close_hdr.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(16.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let close_btn = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Live Story Broadcast",
                                        Modifier::empty().test_tag("live-story-title"),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let close_click = close_btn.clone();
                                    VectorIconButtonWithModifier(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            32.0,
                                        ),
                                        Modifier::empty().test_tag("live-story-close"),
                                        move || close_click.call(),
                                    );
                                },
                            );
                            GlassHairline(palette, 0.0, 0.0);

                            if let Some(err) = state.publish_error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("live-story-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(status) = state.status_message.clone() {
                                Text(
                                    status,
                                    Modifier::empty().test_tag("live-story-status"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            if let Some(live) = state.live_story.clone() {
                                let aud_label = match &live.audience {
                                    StoryAudience::Everyone => "Everyone",
                                    StoryAudience::Contacts => "Contacts",
                                    StoryAudience::CloseFriends => "Close Friends",
                                    StoryAudience::SelectedContacts(_) => "Selected Contacts",
                                };
                                let state_badge = if live.active {
                                    format!("ON AIR · Audience: {aud_label}")
                                } else if live.replay_saved {
                                    format!("ENDED · Replay saved ({aud_label})")
                                } else {
                                    format!("ENDED · Replay discarded ({aud_label})")
                                };
                                Text(
                                    state_badge,
                                    Modifier::empty().test_tag("live-story-state-badge"),
                                    text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                                );
                                if !live.caption.is_empty() {
                                    Text(
                                        live.caption.clone(),
                                        Modifier::empty(),
                                        text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                                    );
                                }
                                Column(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(12.0)
                                        .padding(10.0)
                                        .test_tag("live-story-chat-overlay"),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                                    move || {
                                        Text(
                                            format!("Live Chat Overlay ({})", live.comments.len()),
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_secondary,
                                            ),
                                        );
                                        for c in live.comments.iter().cloned() {
                                            let cid = c.id;
                                            let line = format!("{}: {}", c.sender_name, c.text);
                                            key(cid, move || {
                                                TextWithOptions(
                                                    line.clone(),
                                                    Modifier::empty().test_tag(format!(
                                                        "live-story-comment-{cid}"
                                                    )),
                                                    text_style(
                                                        12.0,
                                                        FontWeight::NORMAL,
                                                        palette.text_primary,
                                                    ),
                                                    single_line_options(),
                                                );
                                            });
                                        }
                                        if live.active && live.messages_enabled {
                                            let draft = comment_field.text();
                                            Row(
                                                Modifier::empty().fill_max_width(),
                                                RowSpec::new()
                                                    .horizontal_arrangement(
                                                        LinearArrangement::SpacedBy(6.0),
                                                    )
                                                    .vertical_alignment(
                                                        VerticalAlignment::CenterVertically,
                                                    ),
                                                move || {
                                                    StyledTextField(
                                                        comment_field,
                                                        InputFieldSpec::single_line(
                                                            "Post live chat overlay message…",
                                                        ),
                                                        Modifier::empty()
                                                            .weight(1.0)
                                                            .test_tag("live-story-comment-input"),
                                                        palette,
                                                    );
                                                    let send_text = draft.clone();
                                                    PillButtonEnabled(
                                                        "Send".to_owned(),
                                                        palette.accent,
                                                        palette.text_on_accent,
                                                        !send_text.trim().is_empty(),
                                                        Modifier::empty()
                                                            .test_tag("live-story-comment-send"),
                                                        move || {
                                                            vm.get().on_send_live_story_comment(
                                                                send_text.clone(),
                                                            );
                                                            comment_field
                                                                .edit(TextFieldBuffer::clear);
                                                        },
                                                    );
                                                },
                                            );
                                        }
                                    },
                                );
                                if live.active {
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::new().horizontal_arrangement(
                                            LinearArrangement::SpacedBy(8.0),
                                        ),
                                        move || {
                                            PillButton(
                                                "Save Replay & End".to_owned(),
                                                palette.accent,
                                                palette.text_on_accent,
                                                Modifier::empty()
                                                    .weight(1.0)
                                                    .test_tag("live-story-end-save-replay"),
                                                move || {
                                                    vm.get().on_end_live_story(
                                                        LiveStoryEndAction::SaveReplay,
                                                    );
                                                },
                                            );
                                            PillButton(
                                                "End & Discard".to_owned(),
                                                palette.surface,
                                                palette.danger_red,
                                                Modifier::empty()
                                                    .weight(1.0)
                                                    .test_tag("live-story-end-discard"),
                                                move || {
                                                    vm.get().on_end_live_story(
                                                        LiveStoryEndAction::Discard,
                                                    );
                                                },
                                            );
                                        },
                                    );
                                }
                            } else {
                                let aud_now = audience.get();
                                let aud_for_row = aud_now.clone();
                                let chat_on = messages_enabled.get();
                                let rtmp_on = rtmp_stream.get();
                                let cap_now = caption_field.text();
                                StyledTextField(
                                    caption_field,
                                    InputFieldSpec::single_line("Live story title or topic…"),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("live-story-caption-input"),
                                    palette,
                                );
                                FlowRow(
                                    Modifier::empty().fill_max_width(),
                                    FlowSpec::new()
                                        .main_axis_spacing(6.0)
                                        .cross_axis_spacing(6.0),
                                    move || {
                                        for (label, tag, choice) in [
                                            ("Everyone", "everyone", StoryAudience::Everyone),
                                            ("Contacts", "contacts", StoryAudience::Contacts),
                                            (
                                                "Close Friends",
                                                "close-friends",
                                                StoryAudience::CloseFriends,
                                            ),
                                        ] {
                                            let selected = aud_for_row == choice;
                                            PillButton(
                                                label.to_owned(),
                                                if selected {
                                                    palette.accent
                                                } else {
                                                    palette.surface
                                                },
                                                if selected {
                                                    palette.text_on_accent
                                                } else {
                                                    palette.text_primary
                                                },
                                                Modifier::empty()
                                                    .test_tag(format!("live-story-aud-{tag}")),
                                                move || audience.set(choice.clone()),
                                            );
                                        }
                                    },
                                );
                                FlowRow(
                                    Modifier::empty().fill_max_width(),
                                    FlowSpec::new()
                                        .main_axis_spacing(6.0)
                                        .cross_axis_spacing(6.0),
                                    move || {
                                        PillButton(
                                            if chat_on {
                                                "Chat Overlay: On"
                                            } else {
                                                "Chat Overlay: Off"
                                            }
                                            .to_owned(),
                                            palette.surface,
                                            palette.accent_text,
                                            Modifier::empty().test_tag("live-story-chat-toggle"),
                                            move || messages_enabled.set(!chat_on),
                                        );
                                        PillButton(
                                            if rtmp_on {
                                                "RTMP App: On"
                                            } else {
                                                "RTMP App: Off"
                                            }
                                            .to_owned(),
                                            palette.surface,
                                            palette.text_primary,
                                            Modifier::empty().test_tag("live-story-rtmp-toggle"),
                                            move || rtmp_stream.set(!rtmp_on),
                                        );
                                    },
                                );
                                PillButtonEnabled(
                                    if state.publishing {
                                        "Starting Live Story…"
                                    } else {
                                        "Start Live Story"
                                    }
                                    .to_owned(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    !state.publishing,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("live-story-start-btn"),
                                    move || {
                                        vm.get().on_start_live_story(StartLiveStoryRequest {
                                            caption: cap_now.clone(),
                                            audience: aud_now.clone(),
                                            messages_enabled: chat_on,
                                            rtmp_stream: rtmp_on,
                                            pinned: true,
                                            noforwards: false,
                                        });
                                    },
                                );
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        });
    });
}
