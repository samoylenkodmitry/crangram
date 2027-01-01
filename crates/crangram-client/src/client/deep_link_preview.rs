//! Client orchestration for extended deep-link previews and private invite confirmation (`D09`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, random_i64, social, sync, tracked_rpc};
use crate::{
    BotStartScope, ChatId, DeepLinkPreview, DeepLinkPreviewState, DirtySlices, FolderInvitePeer,
    ProxyKind, StickerPackKind, TelegramDeepLink,
    deep_link_preview::InviteAccess,
    updates::{extract_chat_record, extract_user_record, inline_photo_preview, peer_to_chat_id},
};

pub(crate) enum DeepLinkResolveTarget {
    BotStart {
        username: String,
        param: Option<String>,
        scope: BotStartScope,
    },
    Story {
        username: String,
        story_id: i32,
    },
    Call {
        username: String,
        slug: Option<String>,
        video: bool,
    },
}

pub(crate) fn open_extended_link(
    c: &mut TelegramClient,
    raw: Option<String>,
    link: TelegramDeepLink,
) {
    clear_state(c);
    let seq = c.deep_link_seq;
    let safe_raw = match &link {
        TelegramDeepLink::Proxy { server, port, .. } => Some(format!("proxy://{server}:{port}")),
        TelegramDeepLink::GiftCode(_) | TelegramDeepLink::Settings(_) => None,
        _ => raw,
    };
    c.deep_link_preview.raw_link = safe_raw;

    match link {
        TelegramDeepLink::Settings(page) => {
            c.deep_link_preview.preview = Some(DeepLinkPreview::Settings(page));
        }
        TelegramDeepLink::Invite { hash } => {
            c.deep_link_preview.loading = true;
            let req = functions::messages::CheckChatInvite { hash: hash.clone() };
            if let Err(err) = tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &req,
                PendingRpc::CheckChatInvite { seq, hash },
            ) {
                fail_load(c, seq, err);
                return;
            }
        }
        TelegramDeepLink::BotStart {
            username,
            param,
            scope,
        } => {
            c.deep_link_preview.loading = true;
            resolve_username_for_preview(
                c,
                seq,
                username.clone(),
                DeepLinkResolveTarget::BotStart {
                    username,
                    param,
                    scope,
                },
            );
            return;
        }
        TelegramDeepLink::Share { url, text } => {
            let composed = match (text.as_deref(), url.as_deref()) {
                (Some(t), Some(u)) => format!("{t}\n{u}"),
                (Some(t), None) => t.to_owned(),
                (None, Some(u)) => u.to_owned(),
                (None, None) => String::new(),
            };
            c.deep_link_preview.preview = Some(DeepLinkPreview::ShareIntent {
                url,
                text,
                composed,
            });
        }
        TelegramDeepLink::Proxy { server, port, kind } => {
            let (protocol, has_credentials) = match &kind {
                ProxyKind::MtProto { secret } => ("MTProto".to_owned(), !secret.is_empty()),
                ProxyKind::Socks5 { username, password } => (
                    "SOCKS5".to_owned(),
                    username.is_some() || password.is_some(),
                ),
            };
            c.deep_link_preview.preview = Some(DeepLinkPreview::Proxy {
                server,
                port,
                protocol,
                has_credentials,
            });
        }
        TelegramDeepLink::StickerPack { short_name, kind } => {
            c.deep_link_preview.loading = true;
            let req = functions::messages::GetStickerSet {
                stickerset: enums::InputStickerSet::ShortName(types::InputStickerSetShortName {
                    short_name: short_name.clone(),
                }),
                hash: 0,
            };
            if let Err(err) = tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &req,
                PendingRpc::CheckStickerPack {
                    seq,
                    short_name,
                    kind,
                },
            ) {
                fail_load(c, seq, err);
                return;
            }
        }
        TelegramDeepLink::BusinessChat { slug } => {
            c.deep_link_preview.loading = true;
            let request = functions::account::ResolveBusinessChatLink { slug };
            if let Err(reason) = tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &request,
                PendingRpc::ResolveBusinessLink { seq },
            ) {
                fail_load(c, seq, reason);
                return;
            }
        }
        TelegramDeepLink::GiftAuction { slug } => {
            c.deep_link_preview.loading = true;
            let request = functions::payments::GetStarGiftAuctionState {
                auction: types::InputStarGiftAuctionSlug { slug: slug.clone() }.into(),
                version: 0,
            };
            if let Err(err) = tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &request,
                PendingRpc::AuctionLink { seq, slug },
            ) {
                fail_load(c, seq, err);
                return;
            }
        }
        TelegramDeepLink::GiftCode(code) => {
            c.deep_link_preview.loading = true;
            let request = functions::payments::CheckGiftCode { slug: code.0 };
            if tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &request,
                PendingRpc::CheckGiftCode { seq },
            )
            .is_err()
            {
                super::gift::unavailable(c, seq);
                return;
            }
            c.checked_gift = Some(crate::GiftCode(request.slug));
        }
        TelegramDeepLink::FolderInvite { slug } => {
            c.deep_link_preview.loading = true;
            let req = functions::chatlists::CheckChatlistInvite { slug: slug.clone() };
            if let Err(err) = tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &req,
                PendingRpc::DeepLinkCheckFolderInvite { seq, slug },
            ) {
                fail_load(c, seq, err);
                return;
            }
        }
        TelegramDeepLink::Story { username, story_id } => {
            c.deep_link_preview.loading = true;
            resolve_username_for_preview(
                c,
                seq,
                username.clone(),
                DeepLinkResolveTarget::Story { username, story_id },
            );
            return;
        }
        TelegramDeepLink::Call {
            username,
            slug,
            video,
        } => {
            if let Some(handle) = username {
                c.deep_link_preview.loading = true;
                resolve_username_for_preview(
                    c,
                    seq,
                    handle.clone(),
                    DeepLinkResolveTarget::Call {
                        username: handle,
                        slug,
                        video,
                    },
                );
                return;
            }
            c.deep_link_preview.preview = Some(DeepLinkPreview::Call {
                username: None,
                slug,
                video,
                resolved_chat: None,
            });
        }
        TelegramDeepLink::Username { .. }
        | TelegramDeepLink::Topic { .. }
        | TelegramDeepLink::ChannelPost { .. } => return,
    }
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

fn resolve_username_for_preview(
    c: &mut TelegramClient,
    seq: u64,
    username: String,
    target: DeepLinkResolveTarget,
) {
    let req = functions::contacts::ResolveUsername {
        username,
        referer: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ResolveDeepLink {
            seq,
            target: Box::new(target),
        },
    ) {
        fail_load(c, seq, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn on_check_chat_invite_result(
    c: &mut TelegramClient,
    seq: u64,
    hash: String,
    body: &[u8],
) {
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.loading = false;
    let Ok(invite) = enums::ChatInvite::from_bytes(body) else {
        c.deep_link_preview.error =
            Some("Unexpected invitation preview reply from Telegram.".into());
        c.mark_dirty_slices(DirtySlices::DEEP_LINK);
        return;
    };
    let preview = match invite {
        enums::ChatInvite::Already(already) => {
            sync::ingest_users_chats(c, &[], std::slice::from_ref(&already.chat));
            let rec = extract_chat_record(&already.chat);
            let chat_id = rec.as_ref().map(|r| {
                if r.is_channel {
                    ChatId::Channel(r.id)
                } else {
                    ChatId::Group(r.id)
                }
            });
            DeepLinkPreview::PrivateInvite {
                hash,
                title: rec
                    .as_ref()
                    .map_or_else(|| "Telegram Chat".to_owned(), |r| r.title.clone()),
                about: None,
                participants_count: rec.as_ref().and_then(|r| r.participants_count).unwrap_or(0),
                sample_participants: Vec::new(),
                is_channel: rec.as_ref().is_some_and(|r| r.is_channel),
                is_broadcast: rec.as_ref().is_some_and(|r| r.is_broadcast),
                verified: rec.as_ref().is_some_and(|r| r.verified),
                scam_or_fake: false,
                request_needed: false,
                already_joined_chat: chat_id,
                access: InviteAccess::Free,
                photo_bytes: None,
            }
        }
        enums::ChatInvite::Peek(peek) => {
            sync::ingest_users_chats(c, &[], std::slice::from_ref(&peek.chat));
            let rec = extract_chat_record(&peek.chat);
            let chat_id = rec.as_ref().map(|r| {
                if r.is_channel {
                    ChatId::Channel(r.id)
                } else {
                    ChatId::Group(r.id)
                }
            });
            DeepLinkPreview::PrivateInvite {
                hash,
                title: rec
                    .as_ref()
                    .map_or_else(|| "Telegram Chat".to_owned(), |r| r.title.clone()),
                about: None,
                participants_count: rec.as_ref().and_then(|r| r.participants_count).unwrap_or(0),
                sample_participants: Vec::new(),
                is_channel: rec.as_ref().is_some_and(|r| r.is_channel),
                is_broadcast: rec.as_ref().is_some_and(|r| r.is_broadcast),
                verified: rec.as_ref().is_some_and(|r| r.verified),
                scam_or_fake: false,
                request_needed: false,
                already_joined_chat: chat_id,
                access: InviteAccess::Free,
                photo_bytes: None,
            }
        }
        enums::ChatInvite::ChatInvite(inv) => {
            let access = super::invite_payment::check(c, &inv);
            let sample_participants = inv
                .participants
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter_map(|u| extract_user_record(u, 0).map(|r| r.display_name()))
                .take(5)
                .collect();
            let photo_bytes = match &inv.photo {
                enums::Photo::Photo(p) => inline_photo_preview(&p.sizes),
                enums::Photo::Empty(_) => None,
            };
            DeepLinkPreview::PrivateInvite {
                hash,
                title: inv.title,
                about: inv.about.filter(|s| !s.trim().is_empty()),
                participants_count: inv.participants_count,
                sample_participants,
                is_channel: inv.channel,
                is_broadcast: inv.broadcast,
                verified: inv.verified,
                scam_or_fake: inv.scam || inv.fake,
                request_needed: inv.request_needed,
                already_joined_chat: None,
                access,
                photo_bytes,
            }
        }
    };
    c.deep_link_preview.preview = Some(preview);
    c.deep_link_preview.error = None;
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn on_resolved_deep_link(
    c: &mut TelegramClient,
    seq: u64,
    target: DeepLinkResolveTarget,
    body: &[u8],
) {
    if seq != c.deep_link_seq {
        return;
    }
    let Ok(resolved) = types::contacts::ResolvedPeer::from_bytes(body) else {
        fail_load(c, seq, "Could not resolve Telegram username.".into());
        return;
    };
    sync::ingest_users_chats(c, &resolved.users, &resolved.chats);
    let chat_id = peer_to_chat_id(&resolved.peer);

    match target {
        DeepLinkResolveTarget::BotStart {
            username,
            param,
            scope,
        } => {
            c.deep_link_preview.loading = false;
            let ChatId::User(bot_id) = chat_id else {
                fail_load(c, seq, format!("@{username} is not a bot account."));
                return;
            };
            let display_name = c.users.get(&bot_id).map_or_else(
                || format!("@{username}"),
                crate::updates::UserRecord::display_name,
            );
            c.deep_link_preview.preview = Some(DeepLinkPreview::BotStart {
                username,
                bot_id,
                display_name,
                param,
                scope,
            });
            c.mark_dirty_slices(DirtySlices::DEEP_LINK);
        }
        DeepLinkResolveTarget::Story { username, story_id } => {
            request_story(c, chat_id, story_id, username);
        }
        DeepLinkResolveTarget::Call {
            username,
            slug,
            video,
        } => {
            c.deep_link_preview.loading = false;
            c.deep_link_preview.preview = Some(DeepLinkPreview::Call {
                username: Some(username),
                slug,
                video,
                resolved_chat: Some(chat_id),
            });
            c.mark_dirty_slices(DirtySlices::DEEP_LINK);
        }
    }
}

pub(crate) fn on_check_sticker_pack_result(
    c: &mut TelegramClient,
    seq: u64,
    short_name: String,
    kind: StickerPackKind,
    body: &[u8],
) {
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.loading = false;
    let Ok(resp) = enums::messages::StickerSet::from_bytes(body) else {
        fail_load(
            c,
            seq,
            "Unexpected sticker pack reply from Telegram.".into(),
        );
        return;
    };
    match resp {
        enums::messages::StickerSet::StickerSet(ss) => {
            let animated = ss.documents.iter().any(|d| {
                matches!(
                    d,
                    enums::Document::Document(doc)
                        if doc.mime_type == "application/x-tgsticker"
                            || doc.mime_type == "video/webm"
                )
            });
            c.deep_link_preview.preview = Some(DeepLinkPreview::StickerPack {
                short_name,
                kind,
                title: ss.set.title,
                count: ss.set.count,
                installed: ss.set.installed_date.is_some(),
                animated,
            });
        }
        enums::messages::StickerSet::NotModified(_) => {
            fail_load(c, seq, "Sticker pack metadata was not modified.".into());
            return;
        }
    }
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn on_check_folder_invite_result(
    c: &mut TelegramClient,
    seq: u64,
    slug: String,
    body: &[u8],
) {
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.loading = false;
    let Ok(resp) = enums::chatlists::ChatlistInvite::from_bytes(body) else {
        fail_load(
            c,
            seq,
            "Unexpected shared folder reply from Telegram.".into(),
        );
        return;
    };
    match resp {
        enums::chatlists::ChatlistInvite::Already(already) => {
            sync::ingest_users_chats(c, &already.users, &already.chats);
            let mut peers = Vec::new();
            for p in &already.already_peers {
                peers.push(folder_peer_summary(c, p, true));
            }
            for p in &already.missing_peers {
                peers.push(folder_peer_summary(c, p, false));
            }
            c.deep_link_preview.preview = Some(DeepLinkPreview::FolderInvite {
                slug,
                title: format!("Folder #{}", already.filter_id),
                peers,
                already_added: already.missing_peers.is_empty(),
            });
        }
        enums::chatlists::ChatlistInvite::ChatlistInvite(inv) => {
            sync::ingest_users_chats(c, &inv.users, &inv.chats);
            let peers = inv
                .peers
                .iter()
                .map(|p| folder_peer_summary(c, p, false))
                .collect();
            c.deep_link_preview.preview = Some(DeepLinkPreview::FolderInvite {
                slug,
                title: inv.title.text,
                peers,
                already_added: false,
            });
        }
    }
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(super) fn story_alert(c: &mut TelegramClient, peer: ChatId, id: i32) {
    clear_state(c);
    c.deep_link_preview.loading = true;
    let username = super::stories::resolve_peer_username(c, peer).unwrap_or_default();
    request_story(c, peer, id, username);
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

fn request_story(c: &mut TelegramClient, chat_id: ChatId, story_id: i32, username: String) {
    let seq = c.deep_link_seq;
    let Some(peer) = c.input_peer_for(chat_id) else {
        return fail_load(c, seq, "Could not load this story.".into());
    };
    let request = functions::stories::GetStoriesById {
        peer,
        id: vec![story_id],
    };
    let pending = PendingRpc::CheckStoryLink {
        seq,
        username,
        peer_chat: chat_id,
        story_id,
    };
    if let Err(err) = tracked_rpc(&mut c.link, &mut c.pending_rpcs, &request, pending) {
        fail_load(c, seq, err);
    }
}

pub(crate) fn on_check_story_result(
    c: &mut TelegramClient,
    seq: u64,
    username: String,
    peer_chat: ChatId,
    story_id: i32,
    body: &[u8],
) {
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.loading = false;
    let Ok(resp) = types::stories::Stories::from_bytes(body) else {
        fail_load(c, seq, "Unexpected story reply from Telegram.".into());
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    if c.restricted_peers.contains_key(&peer_chat) || !c.app_lock.admits_content() {
        return fail_load(c, seq, "Story unavailable.".into());
    }
    let item = resp.stories.iter().find(|s| {
        matches!(s, enums::StoryItem::StoryItem(st) if st.id == story_id &&
            (st.pinned || i64::from(st.expire_date) > cranpose_services::unix_time_secs() as i64))
    });
    c.stories.preview = item
        .and_then(|story| super::stories::decode_story_item(peer_chat, story, c.session.user_id));
    let item = item.and_then(|s| match s {
        enums::StoryItem::StoryItem(st) => Some(st),
        _ => None,
    });
    c.deep_link_preview.preview = Some(match item {
        Some(st) => DeepLinkPreview::Story {
            username,
            peer_chat,
            story_id,
            caption: st.caption.clone().filter(|s| !s.trim().is_empty()),
            views: st.views.as_ref().map(|v| v.views_count),
            expired_or_missing: false,
        },
        None => DeepLinkPreview::Story {
            username,
            peer_chat,
            story_id,
            caption: None,
            views: None,
            expired_or_missing: true,
        },
    });
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn handle_confirm_private_invite(c: &mut TelegramClient, hash: String) {
    if c.deep_link_preview.busy {
        return;
    }
    let Some(DeepLinkPreview::PrivateInvite {
        hash: current,
        access,
        already_joined_chat: None,
        ..
    }) = c.deep_link_preview.preview.as_ref()
    else {
        return;
    };
    if hash != *current || hash.is_empty() {
        return;
    }
    if !matches!(access, InviteAccess::Free | InviteAccess::Rejoin) {
        c.deep_link_preview.error =
            Some("Paid invites need a separate subscription review.".into());
        c.mark_dirty_slices(DirtySlices::DEEP_LINK);
        return;
    }
    let seq = c.deep_link_seq;
    c.deep_link_preview.busy = true;
    c.deep_link_preview.error = None;
    let req = functions::messages::ImportChatInvite { hash };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ImportChatInvite { seq },
    ) {
        c.deep_link_preview.busy = false;
        c.deep_link_preview.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn handle_confirm_bot_start(c: &mut TelegramClient, target_chat: Option<ChatId>) {
    if c.deep_link_preview.busy {
        return;
    }
    let Some(DeepLinkPreview::BotStart {
        bot_id,
        param,
        scope,
        ..
    }) = c.deep_link_preview.preview.clone()
    else {
        return;
    };
    let Some(bot_rec) = c.users.get(&bot_id) else {
        c.deep_link_preview.error = Some("Bot details are not loaded.".into());
        c.mark_dirty_slices(DirtySlices::DEEP_LINK);
        return;
    };
    let peer_chat = match scope {
        BotStartScope::Direct => ChatId::User(bot_id),
        BotStartScope::Group | BotStartScope::Channel => match target_chat {
            Some(ch) => ch,
            None => {
                c.deep_link_preview.error = Some("Choose a destination group or channel.".into());
                c.mark_dirty_slices(DirtySlices::DEEP_LINK);
                return;
            }
        },
    };
    let Some(peer) = c.input_peer_for(peer_chat) else {
        c.deep_link_preview.error = Some("Selected chat is unavailable.".into());
        c.mark_dirty_slices(DirtySlices::DEEP_LINK);
        return;
    };
    let bot = enums::InputUser::InputUser(types::InputUser {
        user_id: bot_id,
        access_hash: bot_rec.access_hash,
    });
    let seq = c.deep_link_seq;
    c.deep_link_preview.busy = true;
    c.deep_link_preview.error = None;
    let req = functions::messages::StartBot {
        bot,
        peer,
        random_id: random_i64(),
        start_param: param.unwrap_or_default(),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DeepLinkStartBot { seq, peer_chat },
    ) {
        c.deep_link_preview.busy = false;
        c.deep_link_preview.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn on_bot_started(
    c: &mut TelegramClient,
    seq: u64,
    peer_chat: ChatId,
    body: &[u8],
    now_ms: u64,
) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
    }
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.busy = false;
    handle_close(c);
    social::open_destination(c, peer_chat, social::Destination::Chat);
}

pub(crate) fn handle_confirm_install_sticker_pack(c: &mut TelegramClient, short_name: String) {
    if c.deep_link_preview.busy {
        return;
    }
    let seq = c.deep_link_seq;
    c.deep_link_preview.busy = true;
    c.deep_link_preview.error = None;
    let req = functions::messages::InstallStickerSet {
        stickerset: enums::InputStickerSet::ShortName(types::InputStickerSetShortName {
            short_name: short_name.clone(),
        }),
        archived: false,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::InstallStickerPack { seq, short_name },
    ) {
        c.deep_link_preview.busy = false;
        c.deep_link_preview.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn on_sticker_pack_installed(
    c: &mut TelegramClient,
    seq: u64,
    short_name: &str,
    body: &[u8],
) {
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.busy = false;
    if enums::messages::StickerSetInstallResult::from_bytes(body).is_err() {
        c.deep_link_preview.error = Some("Unexpected sticker install reply from Telegram.".into());
        c.mark_dirty_slices(DirtySlices::DEEP_LINK);
        return;
    }
    if let Some(DeepLinkPreview::StickerPack {
        short_name: cur,
        installed,
        ..
    }) = c.deep_link_preview.preview.as_mut()
        && cur == short_name
    {
        *installed = true;
    }
    c.deep_link_preview.status_message = Some("Sticker pack added to your account.".into());
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn handle_confirm_join_folder_invite(c: &mut TelegramClient, slug: String) {
    if c.deep_link_preview.busy {
        return;
    }
    let peers: Vec<enums::InputPeer> = match c.deep_link_preview.preview.as_ref() {
        Some(DeepLinkPreview::FolderInvite { peers, .. }) => peers
            .iter()
            .filter_map(|p| c.input_peer_for(p.chat))
            .collect(),
        _ => Vec::new(),
    };
    let seq = c.deep_link_seq;
    c.deep_link_preview.busy = true;
    c.deep_link_preview.error = None;
    let req = functions::chatlists::JoinChatlistInvite {
        slug: slug.clone(),
        peers,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DeepLinkJoinFolderInvite { seq, slug },
    ) {
        c.deep_link_preview.busy = false;
        c.deep_link_preview.error = Some(err);
    }
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn on_folder_invite_joined(
    c: &mut TelegramClient,
    seq: u64,
    slug: &str,
    body: &[u8],
    now_ms: u64,
) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
    }
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.busy = false;
    if let Some(DeepLinkPreview::FolderInvite {
        slug: cur,
        already_added,
        ..
    }) = c.deep_link_preview.preview.as_mut()
        && cur == slug
    {
        *already_added = true;
    }
    c.deep_link_preview.status_message = Some("Shared folder added to your chat list.".into());
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(super) fn auction_link(c: &mut TelegramClient, seq: u64, slug: String, body: &[u8]) {
    if seq != c.deep_link_seq || !c.deep_link_preview.loading {
        return;
    }
    let Some(preview) = super::gift_shop::auction::linked(slug, body) else {
        return fail_load(c, seq, "This gift auction is unavailable.".into());
    };
    c.deep_link_preview.loading = false;
    c.deep_link_preview.preview = Some(preview);
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(super) fn business_link(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.deep_link_seq {
        return;
    }
    let unavailable = "This business chat link is unavailable.";
    let Ok(data) = types::account::ResolvedBusinessChatLinks::from_bytes(body) else {
        return fail_load(c, seq, unavailable.into());
    };
    let enums::Peer::User(peer) = data.peer else {
        return fail_load(c, seq, unavailable.into());
    };
    let chat = ChatId::User(peer.user_id);
    sync::ingest_users_chats(c, &data.users, &data.chats);
    let Some(user) = c
        .users
        .get(&peer.user_id)
        .filter(|_| c.input_peer_for(chat).is_some())
    else {
        return fail_load(c, seq, unavailable.into());
    };
    let message = crate::updates::draft_markup(&data.message, data.entities.as_deref());
    c.deep_link_preview.loading = false;
    c.deep_link_preview.preview = Some(DeepLinkPreview::BusinessChat {
        preview_id: seq,
        chat,
        name: user.display_name(),
        message,
    });
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(super) fn open_business_draft(c: &mut TelegramClient, id: u64) {
    let Some(DeepLinkPreview::BusinessChat {
        preview_id,
        chat,
        message,
        ..
    }) = c.deep_link_preview.preview.as_ref()
    else {
        return;
    };
    // A resolved preview can still open a local draft after disconnection.
    // Closing or replacing the preview removes its identity.
    if id != *preview_id {
        return;
    }
    let chat = *chat;
    let target = super::DraftTarget::active(c, chat);
    let existing = target.text(c).unwrap_or_default();
    // A repeated tap on the same link should not duplicate a prefill.
    if !message.is_empty()
        && existing != message
        && !existing
            .strip_suffix(message.as_str())
            .is_some_and(|prefix| prefix.ends_with('\n'))
    {
        let next = if existing.is_empty() {
            message.clone()
        } else {
            format!("{existing}\n{message}")
        };
        target.save(c, next);
    }
    handle_close(c);
    social::open_destination(c, chat, social::Destination::Chat);
}

pub(crate) fn handle_apply_share_intent(c: &mut TelegramClient, chat: ChatId) {
    let Some(DeepLinkPreview::ShareIntent { composed, .. }) = c.deep_link_preview.preview.clone()
    else {
        return;
    };
    let shared = composed.trim();
    if !shared.is_empty() {
        let target = super::DraftTarget::active(c, chat);
        let existing = target.text(c).unwrap_or_default().trim();
        let next = if existing.is_empty() {
            shared.to_owned()
        } else if existing.contains(shared) {
            existing.to_owned()
        } else {
            format!("{existing}\n{shared}")
        };
        target.save(c, next);
    }
    handle_close(c);
    social::open_destination(c, chat, social::Destination::Chat);
}

pub(crate) fn handle_close(c: &mut TelegramClient) {
    clear_state(c);
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn on_load_error(c: &mut TelegramClient, seq: u64, err: &RpcErrorInfo) {
    fail_load(c, seq, format_rpc_error(err));
}

pub(crate) fn on_action_error(c: &mut TelegramClient, seq: u64, err: &RpcErrorInfo) {
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.busy = false;
    c.deep_link_preview.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    super::invite_payment::disconnect(c);
    if c.checked_gift.is_some()
        || matches!(
            c.deep_link_preview.preview,
            Some(DeepLinkPreview::GiftCode {
                stage: crate::deep_link_preview::GiftStage::Redeeming,
                ..
            })
        )
    {
        super::gift::uncertain(c, c.deep_link_seq);
    }
    c.deep_link_seq = c.deep_link_seq.wrapping_add(1);
    if c.deep_link_preview.loading || c.deep_link_preview.busy {
        c.deep_link_preview.loading = false;
        c.deep_link_preview.busy = false;
        c.deep_link_preview.error = Some("Disconnected from Telegram.".into());
        c.mark_dirty_slices(DirtySlices::DEEP_LINK);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.stories.preview = None;
    c.checked_invite_form = None;
    c.checked_gift = None;
    c.deep_link_seq = c.deep_link_seq.wrapping_add(1);
    c.deep_link_preview = DeepLinkPreviewState::default();
}

fn fail_load(c: &mut TelegramClient, seq: u64, message: String) {
    if seq != c.deep_link_seq {
        return;
    }
    c.deep_link_preview.loading = false;
    c.deep_link_preview.error = Some(message);
    c.mark_dirty_slices(DirtySlices::DEEP_LINK);
}

fn folder_peer_summary(
    c: &TelegramClient,
    peer: &enums::Peer,
    already_member: bool,
) -> FolderInvitePeer {
    let chat = peer_to_chat_id(peer);
    let (title, username) = match chat {
        ChatId::User(uid) => c.users.get(&uid).map_or_else(
            || (format!("User {uid}"), None),
            |u| (u.display_name(), u.username.clone()),
        ),
        ChatId::Group(cid) | ChatId::Channel(cid) => c.chats.get(&cid).map_or_else(
            || (format!("Chat {cid}"), None),
            |ch| (ch.title.clone(), ch.username.clone()),
        ),
        ChatId::Secret(sid) => (format!("Secret #{sid}"), None),
    };
    FolderInvitePeer {
        chat,
        title,
        username,
        already_member,
    }
}
