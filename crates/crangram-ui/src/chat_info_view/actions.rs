//! The four actions that a profile offers first, side by side in one drop.

use crangram_client::model::{ChatId, ClientCommand};
use crangram_voip::protocol::CallMedia;
use cranpose::{clipboard_session::clipboard_write_text, prelude::*, text::FontWeight};

use super::context::{ProfileContext, ProfilePart};
use crate::{
    icons::{IconKind, VectorIcon},
    line_icons::LineIcon,
    motion::rememberTouch,
    presentation::AppEvent,
    theme::text_style,
    widgets::single_line_options,
};

const HEIGHT: f32 = 86.0;
const ICON: f32 = 27.0;
const ROOM: f32 = 8.0;

/// The facts that decide which actions a profile has.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ProfileFacts {
    pub(super) title: String,
    pub(super) access_hash: i64,
    pub(super) is_muted: bool,
    pub(super) public_link: Option<String>,
}

/// Shows the actions of the chat of `ctx`. The last one opens the sheet with the others.
#[composable]
pub(super) fn ProfileActions(ctx: ProfileContext, facts: ProfileFacts) {
    let palette = ctx.palette;
    Row(
        crate::glass::panel(
            Modifier::empty().fill_max_width(),
            HEIGHT * 0.5,
            palette.surface,
        )
        .height(HEIGHT)
        .padding_symmetric(ROOM, 0.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let chat = ctx.chat;
            if let ChatId::User(user_id) = chat {
                Action(
                    ctx,
                    IconKind::Line(LineIcon::Bubble),
                    "Message",
                    "info-message-btn",
                    move || {
                        ctx.leave_with(ClientCommand::OpenChat(Some(chat)));
                    },
                );
                let call = call(&facts, user_id, CallMedia::Audio);
                Action(
                    ctx,
                    IconKind::Phone,
                    "Call",
                    "info-voice-call-btn",
                    move || {
                        ctx.leave_with(call.clone());
                    },
                );
            }
            let is_muted = facts.is_muted;
            let (bell, name) = if is_muted {
                (LineIcon::Bell, "Unmute")
            } else {
                (LineIcon::BellOff, "Mute")
            };
            Action(ctx, IconKind::Line(bell), name, "info-mute", move || {
                ctx.send(ClientCommand::MuteDialog {
                    chat,
                    muted: !is_muted,
                });
            });
            Action(ctx, IconKind::Search, "Search", "info-search", move || {
                ctx.send(ClientCommand::CloseChatInfo);
                ctx.messages.get().send(AppEvent::SearchInChat(chat));
            });
            if let Some(url) = facts.public_link.clone()
                && !matches!(chat, ChatId::User(_))
            {
                Action(ctx, IconKind::Share, "Share", "info-copy-link", move || {
                    clipboard_write_text(&url);
                });
            }
            Action(
                ctx,
                IconKind::More,
                "More",
                "info-actions-more",
                move || {
                    ctx.open(ProfilePart::More);
                },
            );
        },
    );
}

/// The command that calls the person of `facts`.
pub(super) fn call(facts: &ProfileFacts, user_id: i64, media: CallMedia) -> ClientCommand {
    ClientCommand::StartCall {
        user_id,
        access_hash: facts.access_hash,
        peer_name: facts.title.clone(),
        media,
    }
}

#[composable]
fn Action(
    ctx: ProfileContext,
    icon: IconKind,
    name: &'static str,
    tag: &'static str,
    on_click: impl Fn() + 'static,
) {
    let palette = ctx.palette;
    let touch = rememberTouch();
    let light = touch.wash(
        Modifier::empty().weight(1.0).height(HEIGHT - 2.0 * ROOM),
        (HEIGHT - 2.0 * ROOM) * 0.5,
        palette.text_primary.with_alpha(0.12),
    );
    Column(
        touch
            .clickable(light, move |_: Point| on_click())
            .test_tag(tag)
            .merge_descendants()
            .semantics(|config| config.role = Some(SemanticsWidgetRole::Button)),
        ColumnSpec::new()
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally)
            .vertical_arrangement(LinearArrangement::SpacedByAligned {
                spacing: 4.0,
                bias: 0.0,
            }),
        move || {
            VectorIcon(icon, palette.text_primary, ICON);
            TextWithOptions(
                name,
                Modifier::empty(),
                text_style(14.5, FontWeight::MEDIUM, palette.text_primary),
                single_line_options(),
            );
        },
    );
}
