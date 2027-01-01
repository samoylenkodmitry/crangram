//! Whose profile it is: the photo in a big drop, the name and a line below it.

use std::sync::Arc;

use crangram_client::model::ChatInfoView;
use cranpose::{prelude::*, text::FontWeight};

use super::context::{ProfileContext, ProfilePart};
use crate::{
    bubble_avatar::BubbleAvatar,
    theme::text_style,
    widgets::{AvatarSpec, single_line_options},
};

const PHOTO: f32 = 154.0;

/// Shows who `info` is about. `subtitle` counts the people.
#[composable]
pub(super) fn ProfileIdentity(ctx: ProfileContext, info: Arc<ChatInfoView>, subtitle: String) {
    let palette = ctx.palette;
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new()
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally)
            .vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
        move || {
            let has_photo = info.avatar_bytes.as_ref().is_some_and(|b| !b.is_empty());
            let place = if has_photo {
                Modifier::empty()
                    .rounded_corners(PHOTO * 0.5)
                    .test_tag("info-avatar-btn")
                    .clickable(move |_: Point| ctx.open(ProfilePart::Photo))
            } else {
                Modifier::empty()
            };
            let owner = Arc::clone(&info);
            Box(place, BoxSpec::new(), move || {
                BubbleAvatar(
                    owner.title.clone(),
                    AvatarSpec {
                        color_index: owner.avatar_color,
                        size: PHOTO,
                        online: false,
                        is_secret: owner.chat.is_secret(),
                        ring_color: palette.sidebar_bg,
                        cache_key: Some(format!("info-avatar-{}", owner.chat.stable_key())),
                        image_bytes: owner.avatar_bytes.clone(),
                    },
                    palette,
                );
            });
            let name = if info.verified {
                format!("{} ✓", info.title)
            } else {
                info.title.clone()
            };
            Spacer(Modifier::empty().height(5.0));
            TextWithOptions(
                name,
                Modifier::empty().padding_symmetric(18.0, 0.0),
                text_style(33.0, FontWeight::BOLD, palette.text_primary),
                single_line_options(),
            );
            if !subtitle.is_empty() {
                TextWithOptions(
                    subtitle.clone(),
                    Modifier::empty().padding_symmetric(18.0, 0.0),
                    text_style(16.0, FontWeight::NORMAL, palette.text_secondary),
                    single_line_options(),
                );
            }
        },
    );
}
