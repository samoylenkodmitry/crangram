//! Each topic can inherit, silence or replace the group's sound independently of previews.
use crangram_client::{ChatId, NotifySound, TopicAction, TopicSound};
use cranpose::prelude::composable;
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::IconKind,
    list_actions::{QuickMenu, QuickMenuItem},
    presentation::ChatViewModel,
    theme::CrangramPalette,
    widgets::Callback,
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
    QuickMenu(title, palette, dismiss.clone(), move || {
        for (label, choice) in [
            ("Use group previews", None),
            ("Show message previews", Some(true)),
            ("Hide message previews", Some(false)),
        ] {
            let done = dismiss.clone();
            let icon = if choice == previews {
                IconKind::Check
            } else if choice == Some(false) {
                IconKind::EyeOff
            } else {
                IconKind::Eye
            };
            QuickMenuItem(icon, label, palette, move || {
                vm.get()
                    .on_topic_action(chat, id, TopicAction::Previews(choice));
                done.call();
            });
        }
        let presets = [
            ("Use group sound".to_owned(), TopicSound::Inherit, None),
            (
                "System sound".to_owned(),
                TopicSound::System,
                Some(NotifySound::Default),
            ),
            (
                "Deliver silently".to_owned(),
                TopicSound::Silent,
                Some(NotifySound::None),
            ),
        ];
        let tones = state.ringtones.iter().map(|tone| {
            (
                tone.title.clone(),
                TopicSound::Ringtone(tone.id),
                Some(NotifySound::Ringtone(tone.id)),
            )
        });
        for (label, choice, value) in presets.into_iter().chain(tones) {
            let done = dismiss.clone();
            let icon = if sound == value {
                IconKind::Check
            } else if choice == TopicSound::Silent {
                IconKind::Muted
            } else {
                IconKind::Speaker
            };
            QuickMenuItem(icon, label, palette, move || {
                vm.get()
                    .on_topic_action(chat, id, TopicAction::Sound(choice));
                done.call();
            });
        }
    });
}
