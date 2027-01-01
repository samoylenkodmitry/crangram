//! What a profile says about its chat, in flat rows on the background.

use std::sync::Arc;

use crangram_client::{
    MemberSearchFilter,
    model::{ChatId, ChatInfoView, ClientCommand},
};
use cranpose::{clipboard_session::clipboard_write_text, prelude::*, text::FontWeight};
use cranpose_coroflow::StateFlowCollect;

use super::context::{ProfileContext, ProfilePart};
use crate::{
    icons::{IconKind, VectorIcon},
    line_icons::LineIcon,
    motion::rememberTouch,
    row_group::{ActionRow, GroupRow},
    theme::text_style,
    widgets::{GlassHairline, format_compact_u32, single_line_options},
};

// As far from the edge as the icon of a row.
const EDGE: f32 = 18.0;

/// Shows the text, the links and the rows of `info`.
#[composable]
pub(super) fn AboutChat(ctx: ProfileContext, info: Arc<ChatInfoView>) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new(),
        move || {
            if !info.bio.is_empty() {
                Words(ctx, "About", info.bio.clone());
            }
            let known = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
            if let Some(name) = known(&info.username) {
                CopyRow(ctx, format!("@{name}"));
            }
            if let Some(phone) = known(&info.phone) {
                CopyRow(ctx, phone);
            }
            if let Some(link) = known(&info.invite_link) {
                CopyRow(ctx, link);
            }
            People(ctx, Arc::clone(&info));
            Linked(ctx, Arc::clone(&info));
            if !matches!(ctx.chat, ChatId::User(_)) && !ctx.chat.is_secret() {
                GlassHairline(ctx.palette, EDGE, EDGE);
                let name = if ctx.is_channel {
                    "Manage channel"
                } else {
                    "Manage group"
                };
                ActionRow(
                    GroupRow::new(IconKind::Line(LineIcon::Sliders), name, "chat-info-manage"),
                    ctx.palette,
                    move || ctx.open(ProfilePart::Manage),
                );
            }
        },
    );
}

#[composable]
fn Words(ctx: ProfileContext, title: &'static str, words: String) {
    let palette = ctx.palette;
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(EDGE, 6.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                title,
                Modifier::empty(),
                text_style(17.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            Text(
                words.clone(),
                Modifier::empty(),
                text_style(16.0, FontWeight::NORMAL, palette.text_primary),
            );
        },
    );
}

// A name or a link that a tap copies.
#[composable]
fn CopyRow(ctx: ProfileContext, text: String) {
    let palette = ctx.palette;
    let touch = rememberTouch();
    let copied = text.clone();
    let light = touch.wash(
        Modifier::empty()
            .fill_max_width()
            .height(44.0)
            .padding_symmetric(6.0, 0.0),
        18.0,
        palette.text_primary.with_alpha(0.12),
    );
    Row(
        touch
            .clickable(light, move |_: Point| {
                clipboard_write_text(&copied);
            })
            .padding_symmetric(EDGE - 6.0, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(12.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                text.clone(),
                Modifier::empty().weight(1.0),
                text_style(16.0, FontWeight::MEDIUM, palette.accent_text),
                single_line_options(),
            );
            VectorIcon(IconKind::Copy, palette.text_primary, 20.0);
        },
    );
}

// The people of a group or a channel.
#[composable]
fn People(ctx: ProfileContext, info: Arc<ChatInfoView>) {
    if matches!(ctx.chat, ChatId::User(_)) || ctx.chat.is_secret() {
        return;
    }
    GlassHairline(ctx.palette, EDGE, EDGE);
    ActionRow(
        people_row(ctx, &info, "chat-info-members-manage"),
        ctx.palette,
        move || ctx.search_members(MemberSearchFilter::AllMembers),
    );
}

/// The row that lists the people of `info`.
pub(super) fn people_row(ctx: ProfileContext, info: &ChatInfoView, tag: &'static str) -> GroupRow {
    let name = if ctx.is_channel {
        "Subscribers"
    } else {
        "Members"
    };
    let row = GroupRow::new(IconKind::Line(LineIcon::People), name, tag);
    match info.member_count.filter(|count| *count > 0) {
        Some(count) => row.value(format_compact_u32(count.unsigned_abs())),
        None => row,
    }
}

// The chats that Telegram ties to this one.
#[composable]
fn Linked(ctx: ProfileContext, info: Arc<ChatInfoView>) {
    let palette = ctx.palette;
    if let Some(target) = info.linked_chat_id {
        let (icon, kind) = if info.is_channel {
            (LineIcon::TwoBubbles, "Linked discussion group")
        } else {
            (LineIcon::Megaphone, "Linked channel")
        };
        let row = GroupRow::new(IconKind::Line(icon), kind, "info-linked-chat");
        let row = match info.linked_chat_title.clone() {
            Some(title) => row.value(title),
            None => row,
        };
        GlassHairline(palette, EDGE, EDGE);
        ActionRow(row, palette, move || {
            ctx.send(ClientCommand::OpenChatInfo(target));
        });
    }
    let community = ctx
        .services
        .get()
        .telegram
        .community_discovery()
        .collectAsStateWithLifecycle()
        .get()
        .linked_community
        .clone()
        .filter(|link| link.for_chat == ctx.chat);
    if let Some(community) = community {
        let community_id = community.community_id;
        let title = community
            .title
            .unwrap_or_else(|| format!("Community #{community_id}"));
        GlassHairline(palette, EDGE, EDGE);
        ActionRow(
            GroupRow::new(
                IconKind::Line(LineIcon::Globe),
                "Linked community",
                "chat-info-linked-community",
            )
            .value(title),
            palette,
            move || ctx.send(ClientCommand::OpenCommunity { community_id }),
        );
    }
}
