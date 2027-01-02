//! The sheet with the rarer actions of a profile.

use std::sync::Arc;

use crangram_client::{
    BoostAction,
    model::{BlockAction, ChannelMembershipAction, ChatId, ChatInfoView, ClientCommand},
};
use crangram_voip::protocol::CallMedia;
use cranpose::{clipboard_session::clipboard_write_text, liquid::LiquidSheetState, prelude::*};
use cranpose_coroflow::StateFlowCollect;

use super::{
    actions::{ProfileFacts, call},
    context::{ProfileContext, ProfilePart},
};
use crate::{
    glass_sheet::MenuSheet,
    icons::IconKind,
    line_icons::LineIcon,
    row_group::{ActionRow, GroupRow, RowKind},
};

/// Shows what one may do with the chat of `info`, besides what its page offers.
#[composable]
pub(super) fn MoreSheet(ctx: ProfileContext, info: Arc<ChatInfoView>, facts: ProfileFacts) {
    MenuSheet(
        "info-more-sheet",
        ctx.palette,
        move || ctx.close_part(),
        move |sheet| {
            let rows = Rows { ctx, sheet };
            if let ChatId::User(user_id) = ctx.chat {
                PersonRows(rows.clone(), facts.clone(), user_id);
            } else {
                ChatRows(rows.clone());
            }
            CommonRows(rows, Arc::clone(&info));
        },
    );
}

// The rows of one sheet.
#[derive(Clone)]
struct Rows {
    ctx: ProfileContext,
    sheet: LiquidSheetState,
}

impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        self.ctx == other.ctx
    }
}

// A row that sends the sheet away and acts.
#[composable]
fn Act(rows: Rows, row: GroupRow, action: impl Fn(&ProfileContext) + 'static) {
    let Rows { ctx, sheet } = rows;
    ActionRow(row, ctx.palette, move || {
        sheet.hide();
        action(&ctx);
    });
}

#[composable]
fn Send(
    rows: Rows,
    icon: IconKind,
    name: &'static str,
    tag: &'static str,
    command: impl Fn() -> ClientCommand + 'static,
) {
    let row = GroupRow::new(icon, name, tag).kind(RowKind::Acts);
    Act(rows, row, move |ctx| ctx.send(command()));
}

// A row that puts `part` in the place of the sheet.
#[composable]
fn Open(ctx: ProfileContext, row: GroupRow, part: ProfilePart) {
    ActionRow(row, ctx.palette, move || ctx.open(part));
}

#[composable]
fn PersonRows(rows: Rows, facts: ProfileFacts, user_id: i64) {
    let video = call(&facts, user_id, CallMedia::Video);
    Act(
        rows.clone(),
        GroupRow::new(IconKind::Video, "Video call", "info-video-call-btn").kind(RowKind::Acts),
        move |ctx| ctx.leave_with(video.clone()),
    );
    if let Some(url) = facts.public_link.clone() {
        Act(
            rows.clone(),
            GroupRow::new(IconKind::Share, "Copy link", "info-copy-link").kind(RowKind::Acts),
            move |_| {
                clipboard_write_text(&url);
            },
        );
    }
    let name = if rows.ctx.has_details.get() {
        "Hide contact photo"
    } else {
        "Contact photo and protection"
    };
    Act(
        rows.clone(),
        GroupRow::new(IconKind::Line(LineIcon::Person), name, "info-details").kind(RowKind::Acts),
        |ctx| ctx.has_details.set(!ctx.has_details.get_non_reactive()),
    );
}

#[composable]
fn ChatRows(rows: Rows) {
    let chat = rows.ctx.chat;
    let is_channel_like = matches!(chat, ChatId::Channel(_));
    if is_channel_like {
        Send(
            rows.clone(),
            IconKind::Line(LineIcon::PaperPlane),
            "Send direct message",
            "chat-info-direct-messages-btn",
            move || ClientCommand::OpenChannelDirectInbox { channel: chat },
        );
    }
    if matches!(chat, ChatId::Group(_) | ChatId::Channel(_)) {
        Send(
            rows.clone(),
            IconKind::Line(LineIcon::Waveform),
            "Start voice chat",
            "chat-info-group-call-btn",
            move || ClientCommand::OpenGroupCallSheet(chat),
        );
    }
    if is_channel_like {
        Send(
            rows.clone(),
            IconKind::Line(LineIcon::PlusCircle),
            "Add story",
            "chat-info-channel-story-btn",
            move || ClientCommand::OpenChannelStoryComposer { channel: chat },
        );
        Send(
            rows.clone(),
            IconKind::Line(LineIcon::TwoBubbles),
            "Similar channels",
            "chat-info-similar-btn",
            move || ClientCommand::OpenSimilarChannels {
                channel: Some(chat),
            },
        );
        Act(
            rows.clone(),
            GroupRow::new(IconKind::Flame, "Boost", "chat-info-boost").kind(RowKind::Acts),
            move |ctx| ctx.boosts.get().on_action(BoostAction::Open(chat)),
        );
    }
}

#[composable]
fn CommonRows(rows: Rows, info: Arc<ChatInfoView>) {
    let chat = rows.ctx.chat;
    if !chat.is_secret() {
        Act(
            rows.clone(),
            GroupRow::new(
                IconKind::Line(LineIcon::Bell),
                "Notifications",
                "info-notify-settings",
            )
            .kind(RowKind::Acts),
            move |ctx| ctx.notify.get().on_open_peer(chat),
        );
    }
    Open(
        rows.ctx,
        GroupRow::new(
            IconKind::Line(LineIcon::Palette),
            "Chat wallpaper",
            "info-chat-wallpaper-btn",
        )
        .kind(RowKind::Acts),
        ProfilePart::Wallpaper,
    );
    let history = &info.history_cleanup;
    if let Some(account) = rows
        .ctx
        .services
        .get()
        .telegram
        .accounts()
        .collectAsStateWithLifecycle()
        .get()
        .active_account
    {
        let review = crate::presentation::HistoryReview {
            account,
            chat,
            options: *history,
        };
        if history.can_set_auto_delete {
            Open(
                rows.ctx,
                GroupRow::new(IconKind::Clock, "Auto-delete", "info-auto-delete-btn")
                    .kind(RowKind::Acts)
                    .value(crangram_client::format_auto_delete_ttl(
                        history.auto_delete_ttl,
                    )),
                ProfilePart::AutoDelete(review),
            );
        }
        Open(
            rows.ctx,
            GroupRow::new(IconKind::Trash, "Clear history", "info-clear-btn")
                .kind(RowKind::Destroys),
            ProfilePart::Cleanup(review),
        );
    }
    let is_self = matches!(chat, ChatId::User(id) if rows.ctx.is_self(id));
    if !chat.is_secret() && !is_self {
        Act(
            rows.clone(),
            GroupRow::new(IconKind::Alert, "Report", "info-report-btn").kind(RowKind::Destroys),
            move |ctx| ctx.send(ClientCommand::StartPeerReport(chat)),
        );
    }
    if matches!(chat, ChatId::Channel(_)) {
        Membership(rows.clone(), info.is_member);
    }
    if matches!(chat, ChatId::User(_)) {
        let (name, action, kind) = if info.blocked {
            ("Unblock user", BlockAction::Unblock, RowKind::Acts)
        } else {
            ("Block user", BlockAction::Block, RowKind::Destroys)
        };
        Act(
            rows.clone(),
            GroupRow::new(IconKind::Shield, name, "info-block-btn").kind(kind),
            move |ctx| ctx.send(ClientCommand::UpdateUserBlock { chat, action }),
        );
    }
}

#[composable]
fn Membership(rows: Rows, is_member: bool) {
    let chat = rows.ctx.chat;
    let name = match (rows.ctx.is_channel, is_member) {
        (true, true) => "Leave channel",
        (true, false) => "Join channel",
        (false, true) => "Leave group",
        (false, false) => "Join group",
    };
    let (action, kind) = if is_member {
        (ChannelMembershipAction::Leave, RowKind::Destroys)
    } else {
        (ChannelMembershipAction::Join, RowKind::Acts)
    };
    Act(
        rows.clone(),
        GroupRow::new(IconKind::Line(LineIcon::Door), name, "info-membership-btn").kind(kind),
        move |ctx| ctx.send(ClientCommand::UpdateChannelMembership { chat, action }),
    );
}
