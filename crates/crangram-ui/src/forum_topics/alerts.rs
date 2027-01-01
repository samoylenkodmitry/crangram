//! Each topic inherits its sound and preview preference separately.
use crangram_client::{ChatId, NotifySound, TopicAction, TopicSound};
use cranpose::{
    prelude::{Column, ColumnSpec, Modifier, Text, composable},
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    list_actions::QuickMenu,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, GlassHairline, RadioRow},
};

#[composable]
pub(super) fn TopicAlertMenu(
    chat: ChatId,
    id: i32,
    title: String,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    dismiss: Callback,
) {
    let state = vm.get().topic_alerts().collectAsStateWithLifecycle().get();
    let current = state.topic_alerts.get(&(chat, id));
    let previews = current.and_then(|prefs| prefs.show_previews);
    let sound = current.and_then(|prefs| prefs.sound.clone());
    let tones: std::sync::Arc<[crangram_client::SavedRingtone]> = state.ringtones.into();
    let run = move |action| vm.get().on_topic_action(chat, id, action);
    QuickMenu(title, palette, dismiss.clone(), move || {
        let close = dismiss.clone();
        AlertGroup("Message previews", palette, move || {
            for (label, tag, choice) in [
                ("Use group previews", "topic-preview-group", None),
                ("Show message previews", "topic-preview-show", Some(true)),
                ("Hide message previews", "topic-preview-hide", Some(false)),
            ] {
                let done = close.clone();
                RadioRow(
                    label.into(),
                    tag.into(),
                    choice == previews,
                    palette,
                    move || {
                        run(TopicAction::Previews(choice));
                        done.call();
                    },
                );
            }
        });
        let tones = std::sync::Arc::clone(&tones);
        let selected = sound.clone();
        let close = dismiss.clone();
        AlertGroup("Notification sound", palette, move || {
            if let Some(current) = selected.as_ref()
                && match current {
                    NotifySound::Local { .. } => true,
                    NotifySound::Ringtone(tone) => !tones.iter().any(|item| item.id == *tone),
                    _ => false,
                }
            {
                // A local tone or an unavailable saved sound is still an override.
                Text(
                    format!("Current sound · {}", current.label()),
                    Modifier::empty()
                        .padding(10.0)
                        .test_tag("topic-sound-current"),
                    text_style(14.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }
            let presets = [
                (
                    "Use group sound".to_owned(),
                    "topic-sound-group".to_owned(),
                    TopicSound::Inherit,
                    None,
                ),
                (
                    "System sound".to_owned(),
                    "topic-sound-system".to_owned(),
                    TopicSound::System,
                    Some(NotifySound::Default),
                ),
                (
                    "Deliver silently".to_owned(),
                    "topic-sound-silent".to_owned(),
                    TopicSound::Silent,
                    Some(NotifySound::None),
                ),
            ];
            let saved = tones.iter().map(|tone| {
                (
                    tone.title.clone(),
                    format!("topic-sound-{}", tone.id),
                    TopicSound::Ringtone(tone.id),
                    Some(NotifySound::Ringtone(tone.id)),
                )
            });
            for (label, tag, choice, value) in presets.into_iter().chain(saved) {
                let done = close.clone();
                RadioRow(label, tag, selected == value, palette, move || {
                    run(TopicAction::Sound(choice));
                    done.call();
                });
            }
        });
    });
}

#[composable]
fn AlertGroup(heading: &'static str, palette: CrangramPalette, choices: impl Fn() + 'static) {
    GlassHairline(palette, 10.0, 10.0);
    Text(
        heading,
        Modifier::empty().heading().padding_symmetric(10.0, 6.0),
        text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
    );
    Column(
        Modifier::empty().fill_max_width().selectable_group(),
        ColumnSpec::new(),
        choices,
    );
}
