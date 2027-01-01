//! Thread search uses the linked group's forwarded root. It never borrows the channel's search.
use std::sync::Arc;

use super::{
    super::{chat_tools, tracked_rpc},
    PendingRpc, TelegramClient,
};
use crate::{
    ChatQuery, DirtySlices, PageSpan,
    model::{InChatSearchState, SearchPhase},
};

pub(crate) enum Request {
    Matches,
    Context(i32),
}

pub(super) fn cancel(c: &mut TelegramClient) {
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::DiscussionSearch(_)));
}

pub(super) fn start(c: &mut TelegramClient, query: ChatQuery) {
    cancel(c);
    let Some(session) = c.discussion.as_mut() else {
        return;
    };
    let view = Arc::make_mut(&mut session.view);
    view.search_focus = None;
    view.search = (!query.is_empty() && view.root_id.is_some())
        .then(|| InChatSearchState::filtered(query, &view.messages, None));
    if view.search.is_some() {
        submit(c, Request::Matches);
    }
    c.mark_dirty_slices(DirtySlices::DISCUSSION);
}

pub(super) fn more(c: &mut TelegramClient, query: &ChatQuery) {
    if let Some(search) = c.discussion.as_ref().and_then(|s| s.view.search.as_ref())
        && &search.query == query
        && search.phase != SearchPhase::Loading
        && search.next_offset.is_some()
    {
        submit(c, Request::Matches);
    }
}

pub(super) fn open(c: &mut TelegramClient, id: i64) {
    let Some(session) = c.discussion.as_ref() else {
        return;
    };
    let Ok(message) = i32::try_from(id) else {
        return;
    };
    if message <= 0
        || !session
            .view
            .search
            .as_ref()
            .is_some_and(|s| s.hits.iter().any(|hit| hit.message_id == id))
    {
        return;
    }
    let loaded = session.view.messages.iter().any(|m| m.id == id);
    cancel(c);
    if loaded {
        focus(c, message);
    } else {
        submit(c, Request::Context(message));
    }
}

fn submit(c: &mut TelegramClient, request: Request) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    let Some(endpoint) = session.endpoint else {
        return;
    };
    let Some(root) = endpoint.root else { return };
    let Some(search) = Arc::make_mut(&mut session.view).search.as_mut() else {
        return;
    };
    search.phase = if !c.link.is_ready() {
        SearchPhase::Offline
    } else {
        let result = match request {
            Request::Matches => {
                if search.query.filters.sender.is_some() || !search.query.filters.dates.valid() {
                    search.phase = SearchPhase::Failed;
                    c.mark_dirty_slices(DirtySlices::DISCUSSION);
                    return;
                }
                let rpc = chat_tools::search_request(search, endpoint.peer(), None, Some(root));
                tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &rpc,
                    PendingRpc::DiscussionSearch(request),
                )
            }
            Request::Context(id) => {
                let Some(rpc) = endpoint.replies(PageSpan::Around(id)) else {
                    return;
                };
                tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &rpc,
                    PendingRpc::DiscussionSearch(request),
                )
            }
        };
        if result.is_ok() {
            SearchPhase::Loading
        } else {
            SearchPhase::Failed
        }
    };
    c.mark_dirty_slices(DirtySlices::DISCUSSION);
}

pub(in crate::client) fn fail(c: &mut TelegramClient, phase: SearchPhase) {
    if let Some(session) = &mut c.discussion
        && session
            .view
            .search
            .as_ref()
            .is_some_and(|s| s.phase == SearchPhase::Loading)
        && let Some(search) = Arc::make_mut(&mut session.view).search.as_mut()
    {
        search.phase = phase;
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

fn focus(c: &mut TelegramClient, id: i32) {
    if let Some(session) = &mut c.discussion {
        let view = Arc::make_mut(&mut session.view);
        view.search_focus = Some(i64::from(id));
        if let Some(search) = &mut view.search {
            search.phase = SearchPhase::Ready;
        }
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

pub(in crate::client) fn receive(c: &mut TelegramClient, request: Request, body: &[u8]) {
    let Some(session) = c.discussion.as_ref() else {
        return;
    };
    let Some(endpoint) = session.endpoint else {
        return;
    };
    match request {
        Request::Matches => {
            if let Some((hits, total)) =
                chat_tools::search_results(c, endpoint.group_chat(), body, |msg| {
                    endpoint.contains(msg)
                })
                && let Some(session) = &mut c.discussion
                && let Some(search) = Arc::make_mut(&mut session.view).search.as_mut()
            {
                search.apply_page(hits, total);
                // Preserve the server cursor when a stale page consists entirely of
                // removed hits. The next page can still contain visible comments.
                if !session.removed.is_empty() {
                    let before = search.hits.len();
                    Arc::make_mut(&mut search.hits)
                        .retain(|hit| !session.removed.contains(&hit.message_id));
                    let removed = before - search.hits.len();
                    search.total_count = search.total_count.saturating_sub(removed as u32);
                }
                c.mark_dirty_slices(DirtySlices::DISCUSSION);
            } else {
                fail(c, SearchPhase::Failed);
            }
        }
        Request::Context(id) => {
            let status = session.view.status.clone();
            if super::apply_page(c, body, PageSpan::Around(id)).is_some() {
                if let Some(session) = &mut c.discussion {
                    // A page requested from the previous window cannot extend this one.
                    if let Some(pending) = session.pending
                        && matches!(
                            c.pending_rpcs.get(&pending),
                            Some(PendingRpc::Discussion(super::Request::Page(_)))
                        )
                    {
                        c.pending_rpcs.remove(&pending);
                        session.pending = None;
                    } else {
                        Arc::make_mut(&mut session.view).status = status;
                    }
                }
                focus(c, id);
            } else {
                fail(c, SearchPhase::Failed);
            }
        }
    }
}
