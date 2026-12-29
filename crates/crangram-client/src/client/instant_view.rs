//! Client state, bounded cache, and `messages.getWebPage` orchestration for Instant View (`B09`).

use std::collections::{HashMap, VecDeque};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::messages::GetWebPage, types},
};

use super::{PendingRpc, TelegramClient};
use crate::{
    DirtySlices, InstantViewNavEntry, InstantViewPage, InstantViewState,
    instant_view::{parse_instant_view_page, split_url_anchor},
};

const MAX_CACHED_PAGES: usize = 16;
const MAX_URL_ALIASES: usize = 64;
const MAX_HISTORY_ENTRIES: usize = 32;

#[derive(Default)]
pub(crate) struct InstantViewStore {
    pages_by_url: HashMap<String, InstantViewPage>,
    url_by_page_id: HashMap<i64, String>,
    url_aliases: HashMap<String, String>,
    alias_order: VecDeque<String>,
    order: VecDeque<String>,
    seq: u64,
    active_url: Option<String>,
    active_page: Option<InstantViewPage>,
    history: Vec<InstantViewNavEntry>,
    loading_url: Option<String>,
    requested_url: Option<String>,
    active_anchor: Option<String>,
    error: Option<String>,
}

impl InstantViewStore {
    pub(crate) fn insert(&mut self, page: InstantViewPage) {
        let key = normalize_url_key(&page.url);
        if key.is_empty() {
            return;
        }
        if let Some(existing) = self.pages_by_url.get(&key) {
            // Never overwrite a complete cached page with a partial preview for the same URL.
            if !existing.partial && page.partial {
                return;
            }
            // Drop any previous page_id mapping when the URL is replaced by a new webpage ID.
            if existing.page_id != 0
                && existing.page_id != page.page_id
                && self.url_by_page_id.get(&existing.page_id) == Some(&key)
            {
                self.url_by_page_id.remove(&existing.page_id);
            }
        }
        if !self.pages_by_url.contains_key(&key) {
            while self.order.len() >= MAX_CACHED_PAGES {
                if let Some(evicted) = self.order.pop_front()
                    && let Some(old_page) = self.pages_by_url.remove(&evicted)
                {
                    if self.url_by_page_id.get(&old_page.page_id) == Some(&evicted) {
                        self.url_by_page_id.remove(&old_page.page_id);
                    }
                    self.url_aliases.retain(|_, target| target != &evicted);
                    self.alias_order
                        .retain(|alias| self.url_aliases.contains_key(alias));
                }
            }
            self.order.push_back(key.clone());
        }
        if page.page_id != 0 {
            self.url_by_page_id.insert(page.page_id, key.clone());
        }
        if self.active_url.as_deref() == Some(key.as_str()) {
            let keep_existing = self
                .active_page
                .as_ref()
                .is_some_and(|cur| !cur.partial && page.partial);
            if !keep_existing {
                self.active_page = Some(page.clone());
            }
        }
        self.pages_by_url.insert(key, page);
    }

    fn insert_alias(&mut self, requested_key: String, canonical_key: String) {
        if requested_key.is_empty()
            || requested_key == canonical_key
            || !self.pages_by_url.contains_key(&canonical_key)
        {
            return;
        }
        if let Some(existing) = self.url_aliases.get_mut(&requested_key) {
            *existing = canonical_key;
            return;
        }
        while self.url_aliases.len() >= MAX_URL_ALIASES {
            let Some(evicted_alias) = self.alias_order.pop_front() else {
                self.url_aliases.clear();
                break;
            };
            self.url_aliases.remove(&evicted_alias);
        }
        self.alias_order.push_back(requested_key.clone());
        self.url_aliases.insert(requested_key, canonical_key);
    }

    fn lookup(&self, base_url: &str, page_id: Option<i64>) -> Option<&InstantViewPage> {
        let key = normalize_url_key(base_url);
        if !key.is_empty() {
            if let Some(page) = self.pages_by_url.get(&key) {
                return Some(page);
            }
            if let Some(canonical) = self.url_aliases.get(&key)
                && let Some(page) = self.pages_by_url.get(canonical)
            {
                return Some(page);
            }
        }
        let id = page_id.filter(|&id| id != 0)?;
        let url_key = self.url_by_page_id.get(&id)?;
        self.pages_by_url.get(url_key)
    }

    pub(crate) fn snapshot(&self) -> InstantViewState {
        let page = self.active_page.clone().or_else(|| {
            self.active_url
                .as_deref()
                .and_then(|key| self.pages_by_url.get(key))
                .cloned()
        });
        InstantViewState {
            page,
            history: self.history.clone(),
            loading_url: self.loading_url.clone(),
            requested_url: self.requested_url.clone(),
            active_anchor: self.active_anchor.clone(),
            error: self.error.clone(),
        }
    }

    pub(crate) fn reset(&mut self) {
        self.seq = self.seq.wrapping_add(1);
        self.pages_by_url.clear();
        self.url_by_page_id.clear();
        self.url_aliases.clear();
        self.alias_order.clear();
        self.order.clear();
        self.active_url = None;
        self.active_page = None;
        self.history.clear();
        self.loading_url = None;
        self.requested_url = None;
        self.active_anchor = None;
        self.error = None;
    }

    fn push_current_to_history(&mut self) {
        let cur = self.active_page.as_ref().or_else(|| {
            self.active_url
                .as_deref()
                .and_then(|key| self.pages_by_url.get(key))
        });
        let Some(cur) = cur else {
            return;
        };
        let entry = InstantViewNavEntry {
            url: cur.url.clone(),
            page_id: (cur.page_id != 0).then_some(cur.page_id),
            title: cur.title.clone(),
            anchor: self.active_anchor.clone(),
        };
        if self.history.len() >= MAX_HISTORY_ENTRIES {
            self.history.remove(0);
        }
        self.history.push(entry);
    }
}

fn normalize_url_key(url: &str) -> String {
    let (base, _) = split_url_anchor(url.trim());
    base.trim().to_owned()
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.instant_view.loading_url.is_some() {
        c.instant_view.seq = c.instant_view.seq.wrapping_add(1);
        c.instant_view.loading_url = None;
        c.instant_view.error = Some(
            "Connection lost while loading Instant View. Open in your browser or retry.".into(),
        );
        c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
    }
}

pub(crate) fn cache_webpage(c: &mut TelegramClient, webpage: &types::WebPage) {
    if let Some(page) = parse_instant_view_page(webpage) {
        c.instant_view.insert(page);
    }
}

pub(crate) fn handle_open(
    c: &mut TelegramClient,
    raw_url: String,
    page_id: Option<i64>,
    explicit_anchor: Option<String>,
) {
    let trimmed = raw_url.trim();
    let (base_url, url_anchor) = split_url_anchor(trimmed);
    let target_anchor = explicit_anchor
        .and_then(|a| {
            let clean = a.trim();
            (!clean.is_empty()).then(|| clean.to_owned())
        })
        .or_else(|| url_anchor.map(str::to_owned));

    if base_url.is_empty() {
        if let Some(anchor) = target_anchor {
            handle_jump_anchor(c, anchor);
        }
        return;
    }

    let key = normalize_url_key(base_url);
    // Same-page anchor jump needs zero RPCs and does not push duplicate history.
    if c.instant_view.active_url.as_deref() == Some(key.as_str()) {
        c.instant_view.active_anchor = target_anchor;
        c.instant_view.error = None;
        c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
        return;
    }

    c.instant_view.push_current_to_history();
    open_target(c, key, page_id, target_anchor);
}

pub(crate) fn handle_retry(c: &mut TelegramClient, url: &str) {
    let reader = &mut c.instant_view;
    let current = reader
        .active_page
        .as_ref()
        .map(|page| page.url.as_str())
        .or(reader.requested_url.as_deref());
    if reader.error.is_none() || reader.loading_url.is_some() || current != Some(url) {
        return;
    }
    let target = normalize_url_key(url);
    if target.is_empty() {
        return;
    }
    // Keep any partial page and anchor on screen while Telegram renews the article.
    reader.seq = reader.seq.wrapping_add(1);
    reader.error = None;
    reader.loading_url = Some(target.clone());
    let seq = reader.seq;
    send_get_webpage(c, seq, target);
    c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
}

pub(crate) fn handle_back(c: &mut TelegramClient) {
    let Some(prev) = c.instant_view.history.pop() else {
        handle_close(c);
        return;
    };
    let key = normalize_url_key(&prev.url);
    if key.is_empty() {
        handle_close(c);
        return;
    }
    open_target(c, key, prev.page_id, prev.anchor);
}

pub(crate) fn handle_jump_anchor(c: &mut TelegramClient, anchor: String) {
    let clean = anchor.trim();
    c.instant_view.active_anchor = (!clean.is_empty()).then(|| clean.to_owned());
    c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
}

pub(crate) fn handle_close(c: &mut TelegramClient) {
    c.instant_view.seq = c.instant_view.seq.wrapping_add(1);
    c.instant_view.active_url = None;
    c.instant_view.active_page = None;
    c.instant_view.history.clear();
    c.instant_view.loading_url = None;
    c.instant_view.requested_url = None;
    c.instant_view.active_anchor = None;
    c.instant_view.error = None;
    c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
}

fn open_target(
    c: &mut TelegramClient,
    base_url: String,
    page_id: Option<i64>,
    target_anchor: Option<String>,
) {
    c.instant_view.seq = c.instant_view.seq.wrapping_add(1);
    let seq = c.instant_view.seq;
    c.instant_view.requested_url = Some(base_url.clone());
    c.instant_view.active_anchor = target_anchor;
    c.instant_view.error = None;

    if let Some(cached) = c.instant_view.lookup(&base_url, page_id).cloned() {
        let cached_key = normalize_url_key(&cached.url);
        let partial = cached.partial;
        let fetch_url = cached.url.clone();
        c.instant_view.active_url = Some(cached_key);
        c.instant_view.active_page = Some(cached);
        if !partial {
            c.instant_view.loading_url = None;
            c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
            return;
        }
        // Display partial cached preview right away while hydrating full page from Telegram.
        c.instant_view.loading_url = Some(fetch_url.clone());
        send_get_webpage(c, seq, fetch_url);
        c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
        return;
    }

    c.instant_view.active_url = None;
    c.instant_view.active_page = None;
    c.instant_view.loading_url = Some(base_url.clone());
    send_get_webpage(c, seq, base_url);
    c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
}

fn send_get_webpage(c: &mut TelegramClient, seq: u64, url: String) {
    if let Err(err) = super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &GetWebPage {
            url: url.clone(),
            hash: 0,
        },
        PendingRpc::GetWebPage {
            seq,
            requested_url: url,
        },
    ) {
        c.instant_view.loading_url = None;
        c.instant_view.error = Some(err);
    }
}

pub(crate) fn on_webpage_response(
    c: &mut TelegramClient,
    seq: u64,
    requested_url: &str,
    result: Result<&[u8], &crangram_mtproto::RpcErrorInfo>,
) {
    if c.instant_view.seq != seq {
        return;
    }
    c.instant_view.loading_url = None;
    let payload = match result {
        Ok(bytes) => bytes,
        Err(err) => {
            c.instant_view.error = Some(if err.flood_wait_secs().is_some() {
                crate::updates::format_rpc_error(err)
            } else {
                "Telegram could not load this article. Try again or open it in your browser.".into()
            });
            c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
            return;
        }
    };
    let Ok(resp) = types::messages::WebPage::from_bytes(payload) else {
        c.instant_view.error = Some("Unexpected Instant View reply from Telegram.".into());
        c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
        return;
    };
    match resp.webpage {
        enums::WebPage::WebPage(wp) => {
            let Some(page) = parse_instant_view_page(&wp) else {
                c.instant_view.error = Some(
                    "Instant View is not available for this page. Open it in your browser instead."
                        .into(),
                );
                c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
                return;
            };
            let canonical_key = normalize_url_key(&page.url);
            let requested_key = normalize_url_key(requested_url);
            c.instant_view.active_page = Some(page.clone());
            c.instant_view.insert(page);
            c.instant_view
                .insert_alias(requested_key, canonical_key.clone());
            c.instant_view.active_url = Some(canonical_key);
            c.instant_view.error = None;
        }
        enums::WebPage::NotModified(_) => {
            if c.instant_view.active_url.is_none() {
                c.instant_view.error = Some("Instant View page was not modified on server.".into());
            }
        }
        enums::WebPage::Empty(_) | enums::WebPage::Pending(_) => {
            c.instant_view.error = Some(
                "Instant View is not available for this page. Open it in your browser instead."
                    .into(),
            );
        }
    }
    c.mark_dirty_slices(DirtySlices::INSTANT_VIEW);
}
