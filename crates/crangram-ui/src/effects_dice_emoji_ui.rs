// Liquid Glass interactive dice cards, message effect badges/bursts, animated reaction
// bursts, and unified Dice / Effects / Custom Emoji Packs picker sheet (`C08`).

use std::sync::Arc;

use crangram_client::{
    ChatId, CustomEmojiPackSummary, EffectPreview, EffectsDiceEmojiState,
    INTERACTIVE_DICE_EMOTICONS, MessageEffectItem, decode_dice_outcome,
};
use cranpose::{
    LottieAnimation, LottiePlaybackConfig, SemanticsWidgetRole,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, GridCells, HorizontalAlignment,
        LaunchedEffect, LazyItems, LazyListScope, LazyVerticalGrid, LazyVerticalGridSpec,
        LinearArrangement, Modifier, Point, RoundedCornerShape, Row, RowSpec, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, rememberLazyGridState,
        rememberLottieComposition, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{ChatViewModel, EffectPickerViewModel, EffectTarget},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, GlassHairline, PillButton, PillButtonEnabled, glass_modal_modifier,
        single_line_options,
    },
};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DiceBubbleData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) emoticon: String,
    pub(crate) value: i32,
    pub(crate) outgoing: bool,
}

#[composable]
pub(crate) fn DiceBubbleCard(
    data: DiceBubbleData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let outcome = decode_dice_outcome(&data.emoticon, data.value);
    let chat = data.chat;
    let message_id = data.message_id;
    let emoticon = outcome.emoticon.clone();
    let label = outcome.label.clone();
    let is_win = outcome.is_win;
    let slot_reels = outcome.slot_reels;
    let card_bg = if is_win {
        palette.accent_soft
    } else if data.outgoing {
        palette.bubble_out_reply_bg
    } else {
        palette.surface.with_alpha(0.55)
    };
    let border_color = if is_win {
        palette.accent.with_alpha(0.65)
    } else {
        palette.divider.with_alpha(0.45)
    };

    Column(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(14.0)
            .background(card_bg)
            .border(1.0, border_color, RoundedCornerShape::uniform(14.0))
            .padding_symmetric(12.0, 10.0)
            .test_tag(format!("dice-card-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let emoji_row = emoticon.clone();
            let label_row = label.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let emoji_col = emoji_row.clone();
                    let label_col = label_row.clone();
                    Box(
                        Modifier::empty()
                            .size_points(44.0, 44.0)
                            .rounded_corners(12.0)
                            .background(palette.surface_elevated),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            Text(
                                emoji_col.clone(),
                                Modifier::empty(),
                                text_style(24.0, FontWeight::BOLD, palette.text_primary),
                            );
                        },
                    );
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            TextWithOptions(
                                label_col.clone(),
                                Modifier::empty(),
                                text_style(
                                    14.5,
                                    FontWeight::BOLD,
                                    if is_win {
                                        palette.accent_text
                                    } else {
                                        palette.text_primary
                                    },
                                ),
                                single_line_options(),
                            );
                            if let Some(reels) = slot_reels {
                                Row(
                                    Modifier::empty().test_tag(format!("dice-slots-{message_id}")),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
                                    move || {
                                        for symbol in reels {
                                            Box(
                                                Modifier::empty()
                                                    .rounded_corners(6.0)
                                                    .background(palette.surface_elevated)
                                                    .padding_symmetric(6.0, 2.0),
                                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                                move || {
                                                    Text(
                                                        symbol,
                                                        Modifier::empty(),
                                                        text_style(
                                                            12.0,
                                                            FontWeight::BOLD,
                                                            palette.text_primary,
                                                        ),
                                                    );
                                                },
                                            );
                                        }
                                    },
                                );
                            }
                        },
                    );
                },
            );

            if !chat.is_secret() {
                let reroll_emoji = emoticon.clone();
                PillButton(
                    "Roll again".to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty().test_tag(format!("dice-reroll-{message_id}")),
                    move || {
                        vm.get().on_send_dice(chat, reroll_emoji.clone(), None);
                    },
                );
            }
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct MessageEffectBadgeData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) effect_id: i64,
    pub(crate) emoticon: String,
}

#[composable]
pub(crate) fn MessageEffectBadge(
    data: MessageEffectBadgeData,
    meta: crate::message_content::VoiceMeta,
    wide: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let chat = data.chat;
    let message_id = data.message_id;
    let effect_id = data.effect_id;
    let description = format!(
        "Replay {} message effect at {}",
        data.emoticon, meta.time_label
    );
    let width = if wide {
        Modifier::empty().fill_max_width()
    } else {
        Modifier::empty()
    };
    Row(
        width,
        RowSpec::new().horizontal_arrangement(LinearArrangement::End),
        move || {
            let icon = data.emoticon.clone();
            let time = meta.clone();
            Row(
                Modifier::empty()
                    .test_tag(format!("msg-effect-{message_id}"))
                    .content_description(description.clone())
                    .clickable(move |_: Point| {
                        vm.get()
                            .on_replay_message_effect(chat, message_id, effect_id);
                    })
                    .padding_symmetric(4.0, 2.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        icon.clone(),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::NORMAL, palette.text_primary),
                    );
                    crate::message_content::MessageMetaRow(time.clone(), palette);
                },
            );
        },
    );
}

#[composable]
pub(crate) fn ReactionBurstBadge(message_id: i64, emoji: String, palette: CrangramPalette) {
    Box(
        Modifier::empty()
            .rounded_corners(10.0)
            .background(palette.accent)
            .padding_symmetric(8.0, 2.0)
            .test_tag(format!("reaction-burst-{message_id}")),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                format!("{emoji} ✨"),
                Modifier::empty(),
                text_style(11.5, FontWeight::BOLD, palette.text_on_accent),
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum C08Tab {
    Dice,
    Effects,
    EmojiPacks,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectPickerSource {
    Attachment,
    Send,
}

#[composable]
pub(crate) fn EffectsDiceEmojiSheet(
    chat: ChatId,
    source: EffectPickerSource,
    state: Arc<EffectsDiceEmojiState>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_close: Callback,
) {
    let picker = viewModel(EffectTarget::Text(chat), move |scope| {
        vm.get().effect_picker(scope, chat)
    });
    let active_tab = rememberMutableStateOf(move || match source {
        EffectPickerSource::Attachment => C08Tab::Dice,
        EffectPickerSource::Send => C08Tab::Effects,
    });
    let search_field = rememberMutableStateOf(|| TextFieldState::new(""));
    let tab = active_tab.get();
    let state_modal = Arc::clone(&state);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state_col = Arc::clone(&state_modal);
        let close_hdr = on_close.clone();
        let close_body = on_close.clone();
        Column(
            glass_modal_modifier(
                place.width_in(300.0, 480.0).test_tag("c08-picker-sheet"),
                22.0,
                palette,
            )
            .clickable(|_: Point| {})
            .padding(16.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                let close_btn = close_hdr.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            "Dice, Effects & Emoji Packs",
                            Modifier::empty().weight(1.0),
                            text_style(15.5, FontWeight::BOLD, palette.text_primary),
                        );
                        let close_click = close_btn.clone();
                        Box(
                            Modifier::empty().test_tag("c08-picker-close"),
                            BoxSpec::new(),
                            move || {
                                let c = close_click.clone();
                                VectorIconButton(
                                    IconKind::Close,
                                    IconButtonSpec::round(
                                        palette.surface_elevated,
                                        palette.text_primary,
                                        32.0,
                                    ),
                                    move || c.call(),
                                );
                            },
                        );
                    },
                );

                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        for (kind, label, tag) in [
                            (C08Tab::Dice, "Dice", "c08-tab-dice"),
                            (C08Tab::Effects, "Effects", "c08-tab-effects"),
                            (C08Tab::EmojiPacks, "Emoji Packs", "c08-tab-emoji-packs"),
                        ] {
                            let selected = tab == kind;
                            PillButton(
                                label.to_owned(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface_elevated
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty().test_tag(tag),
                                move || {
                                    active_tab.set(kind);
                                    if kind == C08Tab::Effects && matches!(chat, ChatId::User(_)) {
                                        vm.get().on_load_message_effects();
                                    } else if kind == C08Tab::EmojiPacks {
                                        vm.get().on_load_custom_emoji_packs();
                                    }
                                },
                            );
                        }
                    },
                );

                GlassHairline(palette, 0.0, 0.0);

                if let Some(err) = state_col.error.as_ref() {
                    Text(
                        err.clone(),
                        Modifier::empty().test_tag("c08-error-banner"),
                        text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                    );
                }

                match tab {
                    C08Tab::Dice => DicePickerTab(chat, palette, vm, close_body.clone()),
                    C08Tab::Effects => EffectsPickerTab(
                        chat,
                        Arc::clone(&state_col),
                        palette,
                        EffectSelection {
                            vm: picker,
                            selected: state_col.selected_effect_id,
                            dismiss: (source == EffectPickerSource::Send)
                                .then(|| close_body.clone()),
                        },
                    ),
                    C08Tab::EmojiPacks => {
                        EmojiPacksTab(Arc::clone(&state_col), search_field.get(), palette, vm);
                    }
                }
            },
        );
    });
}

#[composable]
fn DicePickerTab(
    chat: ChatId,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_close: Callback,
) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            for (idx, &(emoticon, title)) in INTERACTIVE_DICE_EMOTICONS.iter().enumerate() {
                let close = on_close.clone();
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .rounded_corners(12.0)
                        .background(palette.surface)
                        .padding_symmetric(12.0, 8.0)
                        .test_tag(format!("c08-dice-{idx}"))
                        .clickable(move |_: Point| {
                            vm.get().on_send_dice(chat, emoticon.to_owned(), None);
                            close.call();
                        }),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            emoticon,
                            Modifier::empty(),
                            text_style(20.0, FontWeight::BOLD, palette.text_primary),
                        );
                        Text(
                            title,
                            Modifier::empty().weight(1.0),
                            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                        );
                        Text(
                            "Send",
                            Modifier::empty(),
                            text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                    },
                );
            }
        },
    );
}

#[derive(Clone, PartialEq)]
struct EffectSelection {
    vm: Handle<EffectPickerViewModel>,
    selected: Option<i64>,
    dismiss: Option<Callback>,
}

impl EffectSelection {
    fn choose(&self, id: Option<i64>) {
        self.vm.get().on_select_message_effect(id);
        if let Some(close) = &self.dismiss {
            close.call();
        }
    }
}

#[composable]
pub(crate) fn MediaEffectPicker(
    chat: ChatId,
    selected: Option<i64>,
    palette: CrangramPalette,
    vm: Handle<EffectPickerViewModel>,
    on_close: Callback,
) {
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    LaunchedEffect(chat, async move |_| vm.get().on_open());
    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let close = on_close.clone();
        Column(
            glass_modal_modifier(
                place.width_in(0.0, 480.0).test_tag("media-effect-picker"),
                22.0,
                palette,
            )
            .clickable(|_: Point| {})
            .padding(16.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                let dismiss = close.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            "Message effect",
                            Modifier::empty().weight(1.0),
                            text_style(16.0, FontWeight::BOLD, palette.text_primary),
                        );
                        let back = dismiss.clone();
                        PillButton(
                            "Back".into(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty().test_tag("media-effect-back"),
                            move || back.call(),
                        );
                    },
                );
                if let Some(error) = state.error.as_ref() {
                    Text(
                        error.clone(),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                    );
                }
                EffectsPickerTab(
                    chat,
                    Arc::clone(&state),
                    palette,
                    EffectSelection {
                        vm,
                        selected,
                        dismiss: Some(close.clone()),
                    },
                );
            },
        );
    });
}

#[composable]
fn EffectsPickerTab(
    chat: ChatId,
    state: Arc<EffectsDiceEmojiState>,
    palette: CrangramPalette,
    selection: EffectSelection,
) {
    let is_private = matches!(chat, ChatId::User(_));
    let selected = selection.selected;
    let loading = state.effects_loading;

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            if !is_private {
                Text(
                    "Message effects are available in private 1-to-1 chats",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                );
                return;
            }
            if selected.is_some() {
                let clear = selection.clone();
                PillButton(
                    "Remove effect".to_owned(),
                    palette.surface_elevated,
                    palette.text_primary,
                    Modifier::empty().test_tag("c08-effect-clear"),
                    move || clear.choose(None),
                );
            }
            if loading && state.available_effects.is_empty() {
                Row(
                    Modifier::empty().fill_max_width().padding_vertical(12.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(18.0, 18.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            "Loading message effects…",
                            Modifier::empty(),
                            text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    },
                );
                return;
            }
            if state.available_effects.is_empty() {
                Text(
                    "No message effects loaded yet",
                    Modifier::empty(),
                    text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                );
                return;
            }
            let items = Arc::clone(&state);
            let grid_selection = selection.clone();
            LazyVerticalGrid(
                Modifier::empty()
                    .fill_max_width()
                    .height_in(0.0, 360.0)
                    .test_tag("message-effect-grid"),
                rememberLazyGridState(),
                LazyVerticalGridSpec::new(GridCells::Adaptive(84.0)).spacing(8.0),
                move |scope| {
                    let keys = Arc::clone(&items);
                    let entries = Arc::clone(&items);
                    let choose = grid_selection.clone();
                    scope.items(
                        LazyItems::new(items.available_effects.len())
                            .key(move |index| keys.available_effects[index].id.cast_unsigned()),
                        move |index| {
                            let item = &entries.available_effects[index];
                            EffectTile(
                                item.clone(),
                                entries.previews.get(&item.effect_sticker_id).cloned(),
                                selected == Some(item.id),
                                entries.premium_effects_available,
                                palette,
                                choose.clone(),
                            );
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn EffectTile(
    item: MessageEffectItem,
    preview: Option<EffectPreview>,
    selected: bool,
    premium_available: bool,
    palette: CrangramPalette,
    selection: EffectSelection,
) {
    let vm = selection.vm;
    let MessageEffectItem {
        id,
        emoticon: emoji,
        premium_required: premium,
        effect_sticker_id: sticker,
        ..
    } = item;
    let label = if selected {
        "Selected"
    } else if premium {
        "Premium"
    } else {
        "Free"
    };
    let enabled = !premium || premium_available;
    let background = if selected {
        palette.accent_soft
    } else {
        palette.surface
    };
    let tile = crate::glass::panel(
        Modifier::empty()
            .fill_max_width()
            .test_tag(format!("c08-effect-{id}")),
        16.0,
        background,
    );
    let description = format!("{emoji} · {label}");
    let action = if enabled {
        tile.toggleable(
            selected,
            Some(description),
            Some(SemanticsWidgetRole::Checkbox),
            move |checked| selection.choose(checked.then_some(id)),
        )
    } else {
        tile.content_description(description).semantics(|config| {
            config.role = Some(SemanticsWidgetRole::Button);
            config.enabled = false;
        })
    };
    Column(
        action.padding_symmetric(4.0, 8.0),
        ColumnSpec::new()
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally)
            .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            EffectSticker(sticker, emoji.clone(), preview.clone(), palette, vm);
            Text(
                label,
                Modifier::empty(),
                text_style(
                    12.0,
                    FontWeight::SEMI_BOLD,
                    if enabled {
                        palette.accent_text
                    } else {
                        palette.text_secondary
                    },
                ),
            );
        },
    );
}

#[composable]
fn EffectSticker(
    id: i64,
    emoji: String,
    preview: Option<EffectPreview>,
    palette: CrangramPalette,
    vm: Handle<EffectPickerViewModel>,
) {
    let animation = if crate::motion::is_motion_reduced() {
        None
    } else {
        match preview {
            Some(EffectPreview::Available) => {
                LaunchedEffect(id, async move |_| vm.get().on_effect_visible(id));
                None
            }
            Some(EffectPreview::Ready(bytes)) => rememberLottieComposition(bytes.as_slice()).ok(),
            None => None,
        }
    };
    Box(
        Modifier::empty().size_points(42.0, 42.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let mut icon = Modifier::empty();
            let mut size = 30.0;
            if let Some(composition) = &animation {
                LottieAnimation(
                    composition.clone(),
                    Modifier::empty()
                        .fill_max_size()
                        .test_tag(format!("effect-animation-{id}")),
                    LottiePlaybackConfig::once(),
                );
                icon = icon.align(Alignment::BOTTOM_END);
                size = 14.0;
            }
            Text(
                emoji.clone(),
                icon,
                text_style(size, FontWeight::NORMAL, palette.text_primary),
            );
        },
    );
}

#[composable]
fn EmojiPacksTab(
    state: Arc<EffectsDiceEmojiState>,
    search_state: TextFieldState,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let packs: Vec<CustomEmojiPackSummary> = if !state.emoji_pack_search_query.is_empty() {
        state.searched_emoji_packs.clone()
    } else if !state.featured_emoji_packs.is_empty() {
        state.featured_emoji_packs.clone()
    } else {
        state.installed_emoji_packs.clone()
    };
    let matches = state.matched_custom_emojis.clone();
    let loading = state.emoji_packs_loading;

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    cranpose::prelude::BasicTextField(
                        search_state,
                        Modifier::empty()
                            .weight(1.0)
                            .rounded_corners(10.0)
                            .background(palette.surface)
                            .padding_symmetric(10.0, 8.0)
                            .test_tag("c08-emoji-pack-search"),
                        text_style(13.5, FontWeight::NORMAL, palette.text_primary),
                    );
                    PillButtonEnabled(
                        "Search".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        true,
                        Modifier::empty().test_tag("c08-emoji-pack-search-btn"),
                        move || {
                            vm.get().on_search_custom_emoji_packs(search_state.text());
                        },
                    );
                },
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for (idx, emoticon) in ["🔥", "❤️", "✨"].iter().enumerate() {
                        let e = (*emoticon).to_owned();
                        PillButton(
                            format!("Match {emoticon}"),
                            palette.surface_elevated,
                            palette.text_primary,
                            Modifier::empty().test_tag(format!("c08-emoticon-search-{idx}")),
                            move || vm.get().on_search_custom_emoji_by_emoticon(e.clone()),
                        );
                    }
                },
            );

            if !matches.is_empty() {
                let preview: String = matches
                    .iter()
                    .take(8)
                    .map(|m| m.alt.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                Text(
                    format!("Custom emojis: {preview}"),
                    Modifier::empty().test_tag("c08-custom-emoji-matches"),
                    text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }

            if loading && packs.is_empty() {
                Text(
                    "Searching custom emoji packs…",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                );
                return;
            }

            if packs.is_empty() {
                Text(
                    "No custom emoji packs found",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                );
                return;
            }

            for pack in packs.iter().take(6) {
                let id = pack.id;
                let access_hash = pack.access_hash;
                let short_name = pack.short_name.clone();
                let title = pack.title.clone();
                let count = pack.count;
                let installed = pack.installed;
                let samples = pack.sample_emojis.join(" ");
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .rounded_corners(12.0)
                        .background(palette.surface)
                        .padding_symmetric(12.0, 8.0)
                        .test_tag(format!("c08-emoji-pack-{id}")),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        let title_col = title.clone();
                        let samples_col = samples.clone();
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                            move || {
                                TextWithOptions(
                                    title_col.clone(),
                                    Modifier::empty(),
                                    text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                                    single_line_options(),
                                );
                                TextWithOptions(
                                    if samples_col.is_empty() {
                                        format!("{count} custom emojis")
                                    } else {
                                        format!("{samples_col} · {count} emojis")
                                    },
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                    single_line_options(),
                                );
                            },
                        );
                        if installed {
                            PillButton(
                                "Remove".to_owned(),
                                palette.surface_elevated,
                                palette.danger_red,
                                Modifier::empty().test_tag(format!("c08-emoji-pack-remove-{id}")),
                                move || {
                                    vm.get().on_uninstall_custom_emoji_pack(id, access_hash);
                                },
                            );
                        } else {
                            let sn = short_name.clone();
                            PillButton(
                                "Install".to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                Modifier::empty().test_tag(format!("c08-emoji-pack-install-{id}")),
                                move || {
                                    vm.get().on_install_custom_emoji_pack(
                                        id,
                                        access_hash,
                                        sn.clone(),
                                    );
                                },
                            );
                        }
                    },
                );
            }
        },
    );
}
