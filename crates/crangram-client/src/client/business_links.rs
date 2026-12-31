//! Account-owned business chat links. Never resolve a link to read its counter.
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{functions::account, types},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{
    AuthStage, BusinessLink, BusinessLinkStatus as Status, DirtySlices, TelegramDeepLink,
    parse_telegram_link,
};

pub(crate) enum Operation {
    List,
    Create,
    Edit(String),
    Delete(String),
}

fn publish(c: &mut TelegramClient, status: Status) {
    c.self_extended_profile.business_links.status = status;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn pending(c: &TelegramClient) -> bool {
    matches!(
        c.self_extended_profile.business_links.status,
        Status::Loading | Status::Creating | Status::Updating
    )
}

fn begin(c: &mut TelegramClient, request: &impl TlFunction, action: Operation) {
    if !matches!(c.auth_stage, AuthStage::Authorized) || pending(c) {
        return;
    }
    c.business_links_seq = c.business_links_seq.wrapping_add(1);
    let status = match action {
        Operation::List => Status::Loading,
        Operation::Create => Status::Creating,
        Operation::Delete(_) | Operation::Edit(_) => Status::Updating,
    };
    let reply = PendingRpc::BusinessLinks(c.business_links_seq, action);
    if tracked_rpc(&mut c.link, &mut c.pending_rpcs, request, reply).is_ok() {
        publish(c, status);
    } else {
        publish(c, Status::RefreshRequired);
    }
}

pub(super) fn load(c: &mut TelegramClient) {
    begin(c, &account::GetBusinessChatLinks, Operation::List);
}

pub(super) fn create(c: &mut TelegramClient, title: String, message: &str) {
    if c.self_extended_profile.business_links.status != Status::Ready {
        return;
    }
    let link = input(c, title, message);
    begin(
        c,
        &account::CreateBusinessChatLink { link },
        Operation::Create,
    );
}

fn input(c: &TelegramClient, title: String, message: &str) -> types::InputBusinessChatLink {
    let parsed = crate::parse_markdown(message);
    let entities =
        crate::rich_text::encode_entities_with_users(&parsed.text, &parsed.entities, |id| {
            c.input_user_for(id)
        });
    types::InputBusinessChatLink {
        message: parsed.text,
        entities: (!entities.is_empty()).then_some(entities),
        title: (!title.trim().is_empty()).then_some(title),
    }
}

pub(super) fn change(
    c: &mut TelegramClient,
    original: BusinessLink,
    change: crate::BusinessLinkChange,
) {
    let links = &c.self_extended_profile.business_links;
    if !matches!(links.status, Status::Ready | Status::Created)
        || !links.entries.contains(&original)
    {
        return;
    }
    let Some(TelegramDeepLink::BusinessChat { slug }) = parse_telegram_link(&original.url) else {
        return;
    };
    match change {
        crate::BusinessLinkChange::Delete => {
            begin(
                c,
                &account::DeleteBusinessChatLink { slug },
                Operation::Delete(original.url),
            );
        }
        crate::BusinessLinkChange::Edit { title, message } => {
            let link = input(c, title, &message);
            begin(
                c,
                &account::EditBusinessChatLink { slug, link },
                Operation::Edit(original.url),
            );
        }
    }
}

fn decode(row: types::BusinessChatLink) -> Option<BusinessLink> {
    if !matches!(
        parse_telegram_link(&row.link),
        Some(TelegramDeepLink::BusinessChat { .. })
    ) {
        return None;
    }
    Some(BusinessLink {
        url: row.link,
        title: row.title,
        message: crate::updates::draft_markup(&row.message, row.entities.as_deref()),
        views: u32::try_from(row.views).ok()?,
    })
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, action: Operation, body: &[u8]) {
    if seq != c.business_links_seq || !pending(c) {
        return;
    }
    let links = &mut c.self_extended_profile.business_links;
    let status = match action {
        Operation::List => {
            let Some(rows) = types::account::BusinessChatLinks::from_bytes(body)
                .ok()
                .and_then(|list| {
                    list.links
                        .into_iter()
                        .map(decode)
                        .collect::<Option<Vec<_>>>()
                })
            else {
                return publish(c, Status::RefreshRequired);
            };
            links.entries = rows.into();
            Status::Ready
        }
        Operation::Delete(url) => {
            if !matches!(bool::from_bytes(body), Ok(true)) {
                return publish(c, Status::RefreshRequired);
            }
            links.entries = links
                .entries
                .iter()
                .filter(|row| row.url != url)
                .cloned()
                .collect();
            Status::Ready
        }
        Operation::Create | Operation::Edit(_) => {
            let Some(updated) = types::BusinessChatLink::from_bytes(body)
                .ok()
                .and_then(decode)
            else {
                return publish(c, Status::RefreshRequired);
            };
            let next = if let Operation::Edit(url) = action {
                if url != updated.url {
                    return publish(c, Status::RefreshRequired);
                }
                Status::Ready
            } else {
                Status::Created
            };
            let mut rows = Vec::with_capacity(links.entries.len() + 1);
            rows.push(updated);
            for row in &*links.entries {
                if row.url != rows[0].url {
                    rows.push(row.clone());
                }
            }
            links.entries = rows.into();
            next
        }
    };
    publish(c, status);
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64, error: &str) {
    if c.business_links_seq != seq || !pending(c) {
        return;
    }
    let status = match error {
        "PREMIUM_ACCOUNT_REQUIRED" | "BUSINESS_ACCOUNT_REQUIRED" => Status::SubscriptionRequired,
        _ => Status::RefreshRequired,
    };
    publish(c, status);
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    if pending(c) {
        // A change may have succeeded. Only a fresh list can settle its result.
        publish(c, Status::RefreshRequired);
    }
}
