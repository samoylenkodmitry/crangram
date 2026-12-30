//! The discussion link and the timestamp share a line when both fit.
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, LinearArrangement, Modifier, Row, RowSpec, Text,
        VerticalAlignment, composable,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    glass,
    icons::{IconKind, VectorIcon},
    message_content::{MessageMetaRow, VoiceMeta},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::GlassHairline,
};

#[composable]
pub(crate) fn CommentFooter(
    channel_id: i64,
    post_id: i32,
    count: u32,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    metadata: Option<VoiceMeta>,
    meta_modifier: Modifier,
) {
    let label = match count {
        0 => "Leave a comment".to_owned(),
        1 => "1 comment".to_owned(),
        n => format!("{n} comments"),
    };
    GlassHairline(palette, 0.0, 0.0);
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new().main_axis_spacing(8.0),
        move || {
            let text = label.clone();
            Box(
                Modifier::empty()
                    .height_in(44.0, f32::INFINITY)
                    .test_tag(format!("post-comments-{post_id}"))
                    .content_description(label.clone())
                    .clickable(move |_| vm.get().on_open_discussion(channel_id, Some(post_id))),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    let title = text.clone();
                    Row(
                        glass::pill(Modifier::empty(), palette.sidebar_bg)
                            .padding_symmetric(10.0, 5.0),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Text(
                                title.clone(),
                                Modifier::empty(),
                                text_style(13.0, FontWeight::SEMI_BOLD, palette.accent_text),
                            );
                            VectorIcon(IconKind::ChevronRight, palette.accent_text, 13.0);
                        },
                    );
                },
            );
            if let Some(meta) = metadata.clone() {
                Box(
                    meta_modifier.clone().height_in(44.0, f32::INFINITY),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || MessageMetaRow(meta.clone(), palette),
                );
            }
        },
    );
}
