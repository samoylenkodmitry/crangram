//! Conference reactions stay inside the current call. An encrypted message
//! must never cause a public document request for an unknown custom emoji.
use std::sync::Arc;

use crangram_client::{
    ConferenceChat, ConferenceMessage, EffectsDiceEmojiState, ReactionKind, model::SharedBytes,
};
use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    message_content::CustomEmojiIcon,
    motion::{Entrance, entering, rememberTouch},
    presentation::GroupCallViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButtonEnabled,
};

#[composable]
pub(super) fn Picker(
    chat: &ConferenceChat,
    art: Arc<EffectsDiceEmojiState>,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let data = vm.get().reactions().collectAsStateWithLifecycle().get();
    if chat.reactions.is_empty() {
        if !data.catalog.loading {
            PillButtonEnabled(
                "Load reactions".into(),
                palette.surface_elevated,
                palette.accent_text,
                !busy,
                Modifier::empty().test_tag("conference-reactions-reload"),
                move || vm.get().on_reload_reactions(),
            );
        }
        return;
    }
    let visit = chat.visit;
    let enabled = !busy && chat.emojis.is_some() && !chat.sending;
    let choices = Arc::clone(&chat.reactions);
    let premium = data.premium;
    let scroll = rememberLazyListState();
    LazyRow(
        Modifier::empty()
            .fill_max_width()
            .test_tag("conference-reactions"),
        scroll,
        LazyRowSpec::new(),
        move |scope| {
            let choices = Arc::clone(&choices);
            let art = Arc::clone(&art);
            scope.items(LazyItems::new(choices.len()), move |index| {
                let choice = &choices[index];
                let kind = choice.reaction.clone();
                let ready = enabled && (choice.available_free || premium);
                let title = if choice.available_free || premium {
                    format!("React with {}", choice.title)
                } else {
                    format!("{} requires Premium", choice.title)
                };
                let label = choice.label.clone();
                let bytes = asset(&kind, &art);
                key(kind.stable_key(), move || {
                    let touch = rememberTouch();
                    let place = Modifier::empty()
                        .size_points(48.0, 48.0)
                        .content_description(title.clone())
                        .test_tag(format!("conference-react-{}", kind.stable_key()));
                    let place = if ready {
                        let reaction = kind.clone();
                        touch.clickable(touch.lift(place, 0.14), move |_| {
                            vm.get().on_react(visit, reaction.clone());
                        })
                    } else {
                        place.graphics_layer(|| GraphicsLayer {
                            alpha: 0.45,
                            ..Default::default()
                        })
                    };
                    Glyph(place, kind.clone(), label.clone(), bytes.clone(), palette);
                });
            });
        },
    );
}

fn asset(kind: &ReactionKind, art: &EffectsDiceEmojiState) -> Option<SharedBytes> {
    art.inline_thumbnails.get(&kind.custom_emoji_id()?).cloned()
}

#[composable]
pub(super) fn Effect(
    message: &ConferenceMessage,
    kind: ReactionKind,
    art: Option<&EffectsDiceEmojiState>,
    palette: CrangramPalette,
) {
    key((message.sender, message.random_id), move || {
        let name = message.name.clone();
        let label = message.text.clone();
        let kind = kind.clone();
        let bytes = art.and_then(|assets| asset(&kind, assets));
        Row(
            entering(Modifier::empty(), Entrance::Pop).test_tag("conference-reaction-effect"),
            RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                Glyph(
                    Modifier::empty().size_points(48.0, 48.0),
                    kind.clone(),
                    label.clone(),
                    bytes.clone(),
                    palette,
                );
                Text(
                    name.clone(),
                    Modifier::empty().weight(1.0),
                    text_style(13.0, FontWeight::BOLD, palette.accent_text),
                );
            },
        );
    });
}

#[composable]
fn Glyph(
    place: Modifier,
    kind: ReactionKind,
    label: String,
    bytes: Option<SharedBytes>,
    palette: CrangramPalette,
) {
    Box(
        place,
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if let (Some(id), Some(raw)) = (kind.custom_emoji_id(), bytes.clone()) {
                CustomEmojiIcon(id, label.clone(), Some(raw), palette);
            } else {
                Text(
                    label.clone(),
                    Modifier::empty(),
                    text_style(26.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
        },
    );
}
