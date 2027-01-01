//! Liquid Glass preview & confirmation modal for private invitations and extended Telegram links (`D09`).

use crangram_client::{
    BotStartScope, ChatId, DeepLinkPreview, DeepLinkPreviewState, FolderInvitePeer,
    StickerPackKind,
    deep_link_preview::{
        GiftDecision, GiftStage, InviteAccess, SubscriptionDecision, SubscriptionOffer,
    },
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextOptions, TextOverflow, TextWithOptions, VerticalAlignment,
        composable, remember,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::{AppMessages, DeepLinkViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{CrangramVerticalScrollbar, PillButton, PillButtonEnabled, glass_modal_modifier},
};

#[composable]
pub(crate) fn DeepLinkSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let state = services
        .get()
        .telegram
        .deep_link_preview()
        .collectAsStateWithLifecycle()
        .get();
    if !state.is_open() {
        return;
    }
    ViewModelStoreOwner(move || {
        DeepLinkDialog(services, messages, palette);
    });
}

#[composable]
fn DeepLinkDialog(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let vm = viewModel((), move |scope| {
        DeepLinkViewModel::new(scope, services.get().as_ref())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let dialogs = vm.get().dialogs().collectAsStateWithLifecycle().get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close(),
        move || {
            let st = state.clone();
            let dlgs = dialogs.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("deep-link-dialog")
                        .width_in(300.0, 460.0)
                        .height_in(180.0, 620.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st_col = st.clone();
                    let dlgs_col = dlgs.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            HeaderRow(header_title(&st_col), palette, vm);

                            if let Some(err) = st_col.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("deep-link-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = st_col.status_message.clone() {
                                Text(
                                    msg,
                                    Modifier::empty().test_tag("deep-link-status"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            if st_col.loading {
                                Row(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(12.0)
                                        .padding(12.0)
                                        .test_tag("deep-link-loading"),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(18.0, 18.0),
                                            palette.accent,
                                            2.0,
                                        );
                                        Text(
                                            "Checking Telegram link…",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                                return;
                            }

                            if let Some(preview) = st_col.preview.clone() {
                                PreviewContent(
                                    preview,
                                    st_col.busy,
                                    dlgs_col.clone(),
                                    palette,
                                    vm,
                                    messages,
                                );
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

fn header_title(state: &DeepLinkPreviewState) -> &'static str {
    match state.preview.as_ref() {
        Some(DeepLinkPreview::Settings(_)) => "Open settings",
        Some(DeepLinkPreview::PrivateInvite { .. }) => "Invitation Preview",
        Some(DeepLinkPreview::BotStart { .. }) => "Start Bot",
        Some(DeepLinkPreview::BusinessChat { .. }) => "Business chat",
        Some(DeepLinkPreview::ShareIntent { .. }) => "Share to Chat",
        Some(DeepLinkPreview::Proxy { .. }) => "Proxy Link",
        Some(DeepLinkPreview::StickerPack {
            kind: StickerPackKind::CustomEmoji,
            ..
        }) => "Custom Emoji Pack",
        Some(DeepLinkPreview::StickerPack { .. }) => "Sticker Pack",
        Some(DeepLinkPreview::Auction { .. }) => "Gift auction",
        Some(DeepLinkPreview::GiftCode { .. }) => "Telegram Premium gift",
        Some(DeepLinkPreview::FolderInvite { .. }) => "Shared Chat Folder",
        Some(DeepLinkPreview::Story { .. }) => "Telegram Story",
        Some(DeepLinkPreview::Call { .. }) => "Voice & Video Call",
        None => "Telegram Link",
    }
}

#[composable]
fn HeaderRow(title: &'static str, palette: CrangramPalette, vm: Handle<DeepLinkViewModel>) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                title,
                Modifier::empty().test_tag("deep-link-header"),
                text_style(16.5, FontWeight::BOLD, palette.text_primary),
            );
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 34.0),
                move || vm.get().on_close(),
            );
        },
    );
}

#[composable]
fn GiftActions(
    stage: GiftStage,
    passed_on: bool,
    palette: CrangramPalette,
    vm: Handle<DeepLinkViewModel>,
) {
    let status = match stage {
        GiftStage::Used => "Already redeemed",
        GiftStage::Redeemed => "Premium activated on this account",
        GiftStage::Redeeming => "Redeeming gift…",
        GiftStage::Ready(offer) => {
            PillButton(
                "Review gift".to_owned(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("deep-link-review-gift"),
                move || vm.get().on_gift_decision(offer, GiftDecision::Review),
            );
            return;
        }
        GiftStage::Confirm(offer) => {
            let prompt = if passed_on {
                "The original recipient can no longer use this gift if you redeem it. Apply Premium to your signed-in account?"
            } else {
                "Apply Premium to your signed-in account? You can only use this gift once."
            };
            Text(
                prompt,
                Modifier::empty(),
                text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
            );
            PillButton(
                "Cancel".to_owned(),
                palette.surface_elevated,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("deep-link-cancel-gift"),
                move || vm.get().on_gift_decision(offer, GiftDecision::Cancel),
            );
            PillButton(
                "Redeem".to_owned(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("deep-link-redeem-gift"),
                move || vm.get().on_gift_decision(offer, GiftDecision::Redeem),
            );
            return;
        }
    };
    Text(
        status,
        Modifier::empty(),
        text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
    );
}

#[composable]
fn PreviewContent(
    preview: DeepLinkPreview,
    busy: bool,
    dialogs: crate::data::DialogsSlice,
    palette: CrangramPalette,
    vm: Handle<DeepLinkViewModel>,
    messages: Handle<AppMessages>,
) {
    match preview {
        DeepLinkPreview::Settings(page) => {
            PillButton(
                page.title().to_owned(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("link-open-settings"),
                move || vm.get().on_open_settings(page, &messages.get()),
            );
        }
        DeepLinkPreview::PrivateInvite {
            hash,
            title,
            about,
            participants_count,
            sample_participants,
            is_channel,
            is_broadcast,
            verified,
            scam_or_fake,
            request_needed,
            already_joined_chat,
            access,
            ..
        } => {
            PrivateInviteBody(
                PrivateInviteProps {
                    hash,
                    title,
                    about,
                    participants_count,
                    sample_participants,
                    is_channel,
                    is_broadcast,
                    verified,
                    scam_or_fake,
                    request_needed,
                    already_joined_chat,
                    access,
                    busy,
                },
                palette,
                vm,
            );
        }
        DeepLinkPreview::BotStart {
            username,
            display_name,
            param,
            scope,
            ..
        } => {
            BotStartBody(
                BotStartProps {
                    username,
                    display_name,
                    param,
                    scope,
                    busy,
                },
                dialogs,
                palette,
                vm,
            );
        }
        DeepLinkPreview::BusinessChat {
            preview_id,
            name,
            message,
            ..
        } => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(14.0)
                    .padding(12.0)
                    .test_tag("deep-link-business"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    Text(
                        name.clone(),
                        Modifier::empty(),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                    );
                    if !message.is_empty() {
                        Text(
                            message.clone(),
                            Modifier::empty().test_tag("business-prefill"),
                            text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                        );
                        Text(
                            "This text will follow any existing draft. You can edit it before sending.",
                            Modifier::empty(),
                            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }
                    PillButtonEnabled(
                        if message.is_empty() {
                            "Open chat"
                        } else {
                            "Add to draft"
                        }
                        .to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty().test_tag("business-open-draft"),
                        move || vm.get().on_open_business_draft(preview_id),
                    );
                },
            );
        }
        DeepLinkPreview::ShareIntent { composed, .. } => {
            ShareIntentBody(composed, dialogs, palette, vm);
        }
        DeepLinkPreview::Proxy {
            server,
            port,
            protocol,
            has_credentials,
        } => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(14.0)
                    .padding(12.0)
                    .test_tag("deep-link-proxy"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    Text(
                        format!("{protocol} Proxy"),
                        Modifier::empty(),
                        text_style(14.0, FontWeight::BOLD, palette.text_primary),
                    );
                    Text(
                        format!("Server: {server}:{port}"),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    Text(
                        if has_credentials {
                            "Credentials provided in link (redacted for safety)."
                        } else {
                            "No credentials specified."
                        },
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    Text(
                        "CranGram will never redirect traffic without explicit proxy configuration.",
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                    );
                },
            );
        }
        DeepLinkPreview::StickerPack {
            short_name,
            title,
            count,
            installed,
            animated,
            ..
        } => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(14.0)
                    .padding(12.0)
                    .test_tag("deep-link-sticker-pack"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    Text(
                        title.clone(),
                        Modifier::empty(),
                        text_style(15.0, FontWeight::BOLD, palette.text_primary),
                    );
                    let meta = if animated {
                        format!("{count} items · Animated · @{short_name}")
                    } else {
                        format!("{count} items · @{short_name}")
                    };
                    Text(
                        meta,
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    let slug = short_name.clone();
                    PillButtonEnabled(
                        if installed {
                            "Already Installed"
                        } else if busy {
                            "Installing…"
                        } else {
                            "Add Pack"
                        }
                        .to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy && !installed,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("deep-link-install-pack"),
                        move || vm.get().on_install_sticker_pack(slug.clone()),
                    );
                },
            );
        }
        DeepLinkPreview::Auction {
            slug,
            title,
            auction,
        } => {
            crate::gift_shop::auction::Linked(&auction, title.as_deref().unwrap_or(&slug), palette);
            if !matches!(auction.round, crangram_client::AuctionRound::Finished(_)) {
                PillButton(
                    "Refresh auction".into(),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("deep-link-auction-refresh"),
                    move || vm.get().on_refresh_auction(&slug),
                );
            }
        }
        DeepLinkPreview::GiftCode {
            days,
            sender,
            recipient,
            account_name,
            stage,
            giveaway,
        } => {
            use crangram_client::deep_link_preview::GiftRecipient;
            let passed_on = matches!(&recipient, GiftRecipient::Other(_));
            let recipient = match recipient {
                GiftRecipient::CurrentAccount => "For your account".to_owned(),
                GiftRecipient::Unspecified => "No recipient specified".to_owned(),
                GiftRecipient::Other(Some(name)) => format!("Originally for {name}"),
                GiftRecipient::Other(None) => "Originally for another account".to_owned(),
            };
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("deep-link-gift-code"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let duration = if days == 1 {
                        "1 day of Premium".to_owned()
                    } else {
                        format!("{days} days of Premium")
                    };
                    Text(
                        duration,
                        Modifier::empty(),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                    );
                    if let Some(from) = sender.as_deref() {
                        Text(
                            format!("From {from}"),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                        );
                    }
                    Text(
                        recipient.clone(),
                        Modifier::empty(),
                        text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                    );
                    if giveaway {
                        Text(
                            "Giveaway prize",
                            Modifier::empty(),
                            text_style(14.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }
                    if matches!(stage, GiftStage::Confirm(_))
                        && let Some(name) = account_name.as_deref()
                    {
                        Text(
                            format!("Signed in as {name}"),
                            Modifier::empty().test_tag("deep-link-gift-account"),
                            text_style(14.0, FontWeight::BOLD, palette.text_primary),
                        );
                    }
                    GiftActions(stage, passed_on, palette, vm);
                },
            );
        }
        DeepLinkPreview::FolderInvite {
            slug,
            title,
            peers,
            already_added,
        } => {
            FolderInviteBody(slug, title, peers, already_added, busy, palette, vm);
        }
        DeepLinkPreview::Story {
            username,
            peer_chat,
            story_id,
            caption,
            views,
            expired_or_missing,
        } => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(14.0)
                    .padding(12.0)
                    .test_tag("deep-link-story"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    Text(
                        if username.is_empty() {
                            "Story".to_owned()
                        } else {
                            format!("@{username} · Story")
                        },
                        Modifier::empty(),
                        text_style(14.5, FontWeight::BOLD, palette.text_primary),
                    );
                    if expired_or_missing {
                        Text(
                            "This story has expired or is no longer available.",
                            Modifier::empty(),
                            text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                        );
                    } else {
                        if let Some(cap) = &caption {
                            Text(
                                cap.clone(),
                                Modifier::empty(),
                                text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                            );
                        }
                        if let Some(v) = views {
                            Text(
                                format!("{v} views"),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                            );
                        }
                    }
                    if !expired_or_missing {
                        PillButton(
                            "View Story".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("deep-link-story-open"),
                            move || vm.get().on_open_story(peer_chat, story_id),
                        );
                    }
                    PillButton(
                        "Open Chat".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("deep-link-story-open-chat"),
                        move || vm.get().on_open_chat(peer_chat),
                    );
                },
            );
        }
        DeepLinkPreview::Call {
            username,
            slug,
            video,
            resolved_chat,
        } => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(14.0)
                    .padding(12.0)
                    .test_tag("deep-link-call"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let heading = if video {
                        "Video Chat / Livestream"
                    } else {
                        "Voice Chat / Group Call"
                    };
                    Text(
                        heading,
                        Modifier::empty(),
                        text_style(14.5, FontWeight::BOLD, palette.text_primary),
                    );
                    if let Some(user) = &username {
                        Text(
                            format!("Host: @{user}"),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    }
                    if let Some(s) = &slug {
                        Text(
                            format!("Room link: {s}"),
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }
                    if let Some(chat) = resolved_chat {
                        PillButton(
                            "Open Host Chat".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("deep-link-call-open-chat"),
                            move || vm.get().on_open_chat(chat),
                        );
                    } else if let Some(room_slug) = slug.clone() {
                        PillButton(
                            "Open Conference".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("deep-link-call-open-conference"),
                            move || vm.get().on_open_conference_link(room_slug.clone()),
                        );
                    }
                },
            );
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct PrivateInviteProps {
    hash: String,
    title: String,
    about: Option<String>,
    participants_count: i32,
    sample_participants: Vec<String>,
    is_channel: bool,
    is_broadcast: bool,
    verified: bool,
    scam_or_fake: bool,
    request_needed: bool,
    already_joined_chat: Option<ChatId>,
    access: InviteAccess,
    busy: bool,
}

#[composable]
fn PrivateInviteBody(
    props: PrivateInviteProps,
    palette: CrangramPalette,
    vm: Handle<DeepLinkViewModel>,
) {
    let kind_label = if props.is_broadcast {
        "Channel"
    } else if props.is_channel {
        "Supergroup"
    } else {
        "Group"
    };
    let headline = if props.verified {
        format!("{} ✓", props.title)
    } else {
        props.title.clone()
    };
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("deep-link-invite"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                headline.clone(),
                Modifier::empty(),
                text_style(15.5, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                format!("{kind_label} · {} members", props.participants_count),
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
            );
            if props.scam_or_fake {
                Text(
                    "Warning: Telegram flagged this chat as scam or fake.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::BOLD, palette.danger_red),
                );
            }
            if let Some(bio) = &props.about {
                Text(
                    bio.clone(),
                    Modifier::empty(),
                    text_style(12.5, FontWeight::NORMAL, palette.text_primary),
                );
            }
            if !props.sample_participants.is_empty() {
                Text(
                    format!("Participants: {}", props.sample_participants.join(", ")),
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            match props.access {
                InviteAccess::Unavailable => {
                    Text(
                        "This invite has no valid subscription offer.",
                        Modifier::empty().test_tag("deep-link-invite-paid-blocked"),
                        text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                    );
                    return;
                }
                InviteAccess::Submitting => {
                    Text(
                        "Confirming subscription…",
                        Modifier::empty().test_tag("subscription-pending"),
                        text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    return;
                }
                InviteAccess::Subscription(offer) => {
                    SubscriptionBody(offer, palette, vm);
                    return;
                }
                InviteAccess::Rejoin => {
                    Text(
                        "Your subscription is active. You can rejoin at no extra cost.",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                    );
                }
                InviteAccess::Free => {}
            }
            if let Some(chat) = props.already_joined_chat {
                PillButton(
                    "Open Chat".to_owned(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("deep-link-invite-open-existing"),
                    move || vm.get().on_open_chat(chat),
                );
            } else {
                let hash = props.hash.clone();
                let label = if props.busy {
                    "Joining…"
                } else if props.access == InviteAccess::Rejoin {
                    "Rejoin channel"
                } else if props.request_needed {
                    "Request to Join"
                } else {
                    "Join Chat"
                };
                PillButtonEnabled(
                    label.to_owned(),
                    palette.accent,
                    palette.text_on_accent,
                    !props.busy,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("deep-link-invite-join"),
                    move || vm.get().on_confirm_invite(hash.clone()),
                );
            }
        },
    );
}

#[composable]
fn SubscriptionBody(
    offer: SubscriptionOffer,
    palette: CrangramPalette,
    vm: Handle<DeepLinkViewModel>,
) {
    let period = crate::presentation::billing_interval(offer.period);
    Text(
        format!("{} {period}", offer.price()),
        Modifier::empty().test_tag("subscription-price"),
        text_style(15.0, FontWeight::BOLD, palette.text_primary),
    );
    if !offer.reviewing {
        PillButton(
            "Review subscription".into(),
            palette.accent,
            palette.text_on_accent,
            Modifier::empty()
                .fill_max_width()
                .test_tag("subscription-review"),
            move || {
                vm.get()
                    .on_subscription(offer, SubscriptionDecision::Review);
            },
        );
        return;
    }
    Text(
        format!(
            "Telegram charges {} now and renews {period} until you cancel. Leaving the channel does not cancel renewal.",
            offer.price()
        ),
        Modifier::empty().test_tag("subscription-terms"),
        text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
    );
    PillButton(
        format!("Subscribe for {}", offer.price()),
        palette.accent,
        palette.text_on_accent,
        Modifier::empty()
            .fill_max_width()
            .test_tag("subscription-confirm"),
        move || {
            vm.get()
                .on_subscription(offer, SubscriptionDecision::Subscribe);
        },
    );
    PillButton(
        "Cancel".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty()
            .fill_max_width()
            .test_tag("subscription-cancel"),
        move || {
            vm.get()
                .on_subscription(offer, SubscriptionDecision::Cancel);
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
struct BotStartProps {
    username: String,
    display_name: String,
    param: Option<String>,
    scope: BotStartScope,
    busy: bool,
}

#[composable]
fn BotStartBody(
    props: BotStartProps,
    dialogs: crate::data::DialogsSlice,
    palette: CrangramPalette,
    vm: Handle<DeepLinkViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("deep-link-bot-start"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                format!("{} (@{})", props.display_name, props.username),
                Modifier::empty(),
                text_style(14.5, FontWeight::BOLD, palette.text_primary),
            );
            if let Some(p) = &props.param {
                Text(
                    format!("Start payload: {p}"),
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
            match props.scope {
                BotStartScope::Direct => {
                    PillButtonEnabled(
                        if props.busy {
                            "Starting…"
                        } else {
                            "Start Bot"
                        }
                        .to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !props.busy,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("deep-link-bot-confirm"),
                        move || vm.get().on_confirm_bot_start(None),
                    );
                }
                BotStartScope::Group | BotStartScope::Channel => {
                    Text(
                        "Choose a destination group or channel:",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                    let targets: Vec<(ChatId, String)> = dialogs
                        .dialogs
                        .iter()
                        .filter(|d| matches!(d.id, ChatId::Group(_) | ChatId::Channel(_)))
                        .take(8)
                        .map(|d| (d.id, d.title.clone()))
                        .collect();
                    for (cid, title) in targets {
                        PillButtonEnabled(
                            title,
                            palette.surface_elevated,
                            palette.accent_text,
                            !props.busy,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag(format!("deep-link-bot-target-{}", cid.stable_key())),
                            move || vm.get().on_confirm_bot_start(Some(cid)),
                        );
                    }
                }
            }
        },
    );
}

#[composable]
fn ShareIntentBody(
    composed: String,
    dialogs: crate::data::DialogsSlice,
    palette: CrangramPalette,
    vm: Handle<DeepLinkViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("deep-link-share"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                composed.clone(),
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.code_bg)
                    .rounded_corners(8.0)
                    .padding(8.0),
                text_style(12.5, FontWeight::NORMAL, palette.text_primary),
            );
            Text(
                "Pick a chat to draft this message:",
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
            );
            let targets: Vec<(ChatId, String)> = dialogs
                .dialogs
                .iter()
                .filter(|d| d.can_post)
                .take(8)
                .map(|d| (d.id, d.title.clone()))
                .collect();
            for (cid, title) in targets {
                PillButton(
                    title,
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("deep-link-share-target-{}", cid.stable_key())),
                    move || vm.get().on_apply_share(cid),
                );
            }
        },
    );
}

#[composable]
fn FolderInviteBody(
    slug: String,
    title: String,
    peers: Vec<FolderInvitePeer>,
    already_added: bool,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<DeepLinkViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("deep-link-folder"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                title.clone(),
                Modifier::empty(),
                text_style(15.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                format!("{} included chats", peers.len()),
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
            );
            for peer in peers.iter().take(8) {
                let label = if peer.already_member {
                    format!("✓ {}", peer.title)
                } else {
                    peer.title.clone()
                };
                TextWithOptions(
                    label,
                    Modifier::empty(),
                    text_style(12.5, FontWeight::NORMAL, palette.text_primary),
                    TextOptions {
                        overflow: TextOverflow::Ellipsis,
                        soft_wrap: false,
                        max_lines: Some(1),
                        min_lines: 1,
                    },
                );
            }
            let s = slug.clone();
            PillButtonEnabled(
                if already_added {
                    "Folder Already Added"
                } else if busy {
                    "Adding…"
                } else {
                    "Add Folder"
                }
                .to_owned(),
                palette.accent,
                palette.text_on_accent,
                !busy && !already_added,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("deep-link-folder-join"),
                move || vm.get().on_join_folder(s.clone()),
            );
        },
    );
}
