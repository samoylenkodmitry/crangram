use crangram_tl::{TlSerialize, api::types};

use super::Reply;

pub(crate) fn media_effects() -> Reply {
    Reply::Result(
        types::messages::AvailableEffects {
            hash: 8,
            effects: [(31, "🎉", false), (46, "🔥", false), (77, "👏", true)]
                .map(|(id, emoji, premium_required)| types::AvailableEffect {
                    id,
                    emoticon: emoji.into(),
                    premium_required,
                    static_icon_id: None,
                    effect_sticker_id: id + 100,
                    effect_animation_id: None,
                })
                .into(),
            documents: vec![],
        }
        .to_bytes(),
    )
}
