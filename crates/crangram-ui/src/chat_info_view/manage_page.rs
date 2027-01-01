//! The page for those who run a group or a channel.

use std::sync::Arc;

use crangram_client::{
    AdminLogFilter, MemberSearchFilter,
    model::{ChatInfoView, ClientCommand},
};
use cranpose::{prelude::*, text::FontWeight, widgets::DialogSpec};

use super::{about::people_row, context::ProfileContext};
use crate::{
    bubble_avatar::BubbleAvatar,
    header_blur::{HeaderVeil, HeaderWords},
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    line_icons::LineIcon,
    row_group::{ActionRow, GroupRow, RowGroup},
    theme::text_style,
    widgets::{AvatarSpec, single_line_options},
};

const EDGE: f32 = 12.0;
const BUTTON: f32 = 42.0;
const PHOTO: f32 = 78.0;
const WIDEST: f32 = 600.0;

/// Shows the people, the records and the settings of the chat of `info`.
#[composable]
pub(super) fn ManagePage(ctx: ProfileContext, info: Arc<ChatInfoView>, subtitle: String) {
    crate::glass::GlassDialog(
        DialogSpec::default().with_window_insets(false),
        move |_| ctx.close_part(),
        move || {
            let (info, subtitle) = (Arc::clone(&info), subtitle.clone());
            crate::app::AppPage(ctx.palette, move || {
                Page(ctx, Arc::clone(&info), subtitle.clone());
            });
        },
    );
}

#[composable]
fn Page(ctx: ProfileContext, info: Arc<ChatInfoView>, subtitle: String) {
    let insets = window_insets().safe_area;
    let scroll = remember(|| ScrollState::new(0.0)).with(|scroll| *scroll);
    let is_covered = derivedStateOf(move || scroll.value() > 4.0);
    Column(
        Modifier::empty()
            .width_in(0.0, WIDEST)
            .fill_max_width()
            .fill_max_height()
            .align(Alignment::TOP_CENTER)
            .test_tag("manage-chat")
            .vertical_scroll(scroll, false)
            .padding_each(
                insets.left + EDGE,
                insets.top + BUTTON + 14.0,
                insets.right + EDGE,
                insets.bottom + 24.0,
            ),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Heading(ctx, Arc::clone(&info), subtitle.clone());
            let of = Arc::clone(&info);
            RowGroup("Community", ctx.palette, move || {
                CommunityRows(ctx, Arc::clone(&of));
            });
            RowGroup("Activity", ctx.palette, move || ActivityRows(ctx));
            let title = if ctx.is_channel {
                "Channel settings"
            } else {
                "Group settings"
            };
            RowGroup(title, ctx.palette, move || SettingsRows(ctx));
        },
    );
    HeaderVeil(is_covered.get(), HeaderWords::title(insets.top));
    TitleBar(ctx, insets);
}

#[composable]
fn TitleBar(ctx: ProfileContext, insets: EdgeInsets) {
    let palette = ctx.palette;
    Box(
        Modifier::empty()
            .width_in(0.0, WIDEST)
            .fill_max_width()
            .align(Alignment::TOP_CENTER)
            .padding_each(insets.left + EDGE, insets.top, insets.right + EDGE, 0.0)
            .height(BUTTON + 4.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let title = if ctx.is_channel {
                "Manage channel"
            } else {
                "Manage group"
            };
            Text(
                title,
                Modifier::empty(),
                text_style(21.0, FontWeight::BOLD, palette.text_primary),
            );
            VectorIconButtonWithModifier(
                IconKind::Back,
                IconButtonSpec::round(palette.surface, palette.text_primary, BUTTON),
                Modifier::empty()
                    .align(Alignment::CENTER_START)
                    .test_tag("manage-chat-close"),
                move || ctx.close_part(),
            );
        },
    );
}

#[composable]
fn Heading(ctx: ProfileContext, info: Arc<ChatInfoView>, subtitle: String) {
    let palette = ctx.palette;
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(0.0, 4.0, 6.0, 4.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(16.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            BubbleAvatar(
                info.title.clone(),
                AvatarSpec {
                    color_index: info.avatar_color,
                    size: PHOTO,
                    online: false,
                    is_secret: false,
                    ring_color: palette.surface,
                    cache_key: Some(format!("info-avatar-{}", info.chat.stable_key())),
                    image_bytes: info.avatar_bytes.clone(),
                },
                palette,
            );
            let (title, subtitle) = (info.title.clone(), subtitle.clone());
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        title.clone(),
                        Modifier::empty(),
                        text_style(22.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        subtitle.clone(),
                        Modifier::empty(),
                        text_style(15.5, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            Box(
                Modifier::empty()
                    .test_tag("chat-info-edit-settings")
                    .clickable_with_indication(
                        crate::glass::soft_indication(palette),
                        move |_: Point| ctx.settings.get().on_open(ctx.chat),
                    )
                    .minimum_interactive_component_size()
                    .padding_symmetric(8.0, 6.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        "Edit",
                        Modifier::empty(),
                        text_style(18.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
        },
    );
}

#[composable]
fn CommunityRows(ctx: ProfileContext, info: Arc<ChatInfoView>) {
    let palette = ctx.palette;
    ActionRow(
        people_row(ctx, &info, "manage-members"),
        palette,
        move || {
            ctx.search_members(MemberSearchFilter::AllMembers);
        },
    );
    ActionRow(
        GroupRow::new(IconKind::Shield, "Administrators", "manage-administrators"),
        palette,
        move || ctx.search_members(MemberSearchFilter::Administrators),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Link),
            "Invite links",
            "chat-info-invites",
        ),
        palette,
        move || ctx.invites.get().on_open(ctx.chat),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::BubbleDots),
            "Welcome message",
            "chat-info-welcome-ephemeral-btn",
        ),
        palette,
        move || ctx.send(ClientCommand::OpenGroupEphemeralPanel { chat: ctx.chat }),
    );
}

#[composable]
fn ActivityRows(ctx: ProfileContext) {
    let palette = ctx.palette;
    ActionRow(
        GroupRow::new(IconKind::Stats, "Statistics", "chat-info-stats-btn"),
        palette,
        move || ctx.send(ClientCommand::OpenChatStats { chat: ctx.chat }),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Clipboard),
            "Admin log",
            "chat-info-admin-log",
        ),
        palette,
        move || {
            ctx.admin_log.get().on_open_or_filter(
                ctx.chat,
                String::new(),
                AdminLogFilter::all(),
                Vec::new(),
            );
        },
    );
}

#[composable]
fn SettingsRows(ctx: ProfileContext) {
    let palette = ctx.palette;
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Key),
            "Permissions",
            "chat-info-moderation",
        ),
        palette,
        move || ctx.moderation.get().on_open(ctx.chat),
    );
    ActionRow(
        GroupRow::new(
            IconKind::Line(LineIcon::Sliders),
            "Name, link and protection",
            "manage-settings",
        ),
        palette,
        move || ctx.settings.get().on_open(ctx.chat),
    );
}
