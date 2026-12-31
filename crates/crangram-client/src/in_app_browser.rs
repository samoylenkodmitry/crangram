//! In-app browser tab state, per-link browser chooser prompt, tab history, downloads,
//! and Mini App link tracking (`L989`, `L990`).

use crate::model::ChatId;

const MAX_BROWSER_TABS: usize = 12;
const MAX_TAB_HISTORY: usize = 32;
const MAX_TAB_DOWNLOADS: usize = 24;

/// Origin that opened a web link or in-app browser tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BrowserTabSource {
    /// Opened from a message or profile link inside a chat.
    #[default]
    ChatLink,
    /// Opened from a specific conversation so "Return to Chat" restores context.
    Chat {
        /// Originating conversation ID.
        chat: ChatId,
        /// Human-readable chat label.
        chat_title: String,
    },
    /// Opened from inside a Telegram Mini App (`web_app_open_link`).
    MiniApp {
        /// Originating Mini App bot ID.
        bot_id: i64,
        /// Human-readable Mini App or bot title.
        bot_name: String,
    },
    /// Handed off from Telegram Instant View reader mode.
    InstantView,
}

impl BrowserTabSource {
    /// Returns a concise user-facing badge label for this tab origin.
    #[must_use]
    pub fn badge_label(&self) -> String {
        match self {
            Self::ChatLink => "Chat Link".to_owned(),
            Self::Chat { chat_title, .. } => {
                if chat_title.trim().is_empty() {
                    "Chat Link".to_owned()
                } else {
                    format!("Chat · {chat_title}")
                }
            }
            Self::MiniApp { bot_name, .. } => format!("Mini App · {bot_name}"),
            Self::InstantView => "Instant View".to_owned(),
        }
    }
}

/// Download status for a file initiated from an in-app browser tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowserDownloadStatus {
    /// Download is currently in progress.
    InProgress,
    /// Download finished and is saved.
    #[default]
    Completed,
    /// Download failed or was cancelled.
    Failed,
}

/// Recorded file download associated with an in-app browser tab (`L990`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserDownloadEntry {
    /// Stable per-session download identifier.
    pub id: u64,
    /// Suggested or saved file name.
    pub file_name: String,
    /// Source HTTP(S) URL.
    pub url: String,
    /// Byte size when known (`0` if unknown).
    pub size_bytes: u64,
    /// Current download status.
    pub status: BrowserDownloadStatus,
}

/// Pending per-link browser selection prompt (`L989`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserLinkPrompt {
    /// Validated `http://` or `https://` URL to open.
    pub url: String,
    /// Display title shown in the chooser header.
    pub title: String,
    /// Origin that triggered the link open.
    pub source: BrowserTabSource,
}

/// Single in-app browser tab with isolated history stack and download log (`L990`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InAppBrowserTab {
    /// Stable per-session tab identifier.
    pub id: u64,
    /// Current page title or host label.
    pub title: String,
    /// Current active URL (matches `history[history_index]`).
    pub url: String,
    /// Where the tab originated (Chat, Mini App, or Instant View).
    pub source: BrowserTabSource,
    /// Ordered navigation history stack for this tab.
    pub history: Vec<String>,
    /// Cursor index into `history`.
    pub history_index: usize,
    /// Downloads recorded within this tab.
    pub downloads: Vec<BrowserDownloadEntry>,
}

impl InAppBrowserTab {
    /// Returns whether this tab can navigate backward in its history stack.
    #[must_use]
    pub const fn can_go_back(&self) -> bool {
        self.history_index > 0
    }

    /// Returns whether this tab can navigate forward in its history stack.
    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.history_index + 1 < self.history.len()
    }

    /// Navigates this tab to `next_url`, truncating forward history if needed.
    pub fn navigate(&mut self, next_url: String, next_title: Option<String>) {
        let Some(clean) = validate_browser_url(&next_url) else {
            return;
        };
        if self.url == clean {
            if let Some(t) = next_title.filter(|s| !s.trim().is_empty()) {
                self.title = t;
            }
            return;
        }
        if self.history_index + 1 < self.history.len() {
            self.history.truncate(self.history_index + 1);
        }
        self.history.push(clean.clone());
        if self.history.len() > MAX_TAB_HISTORY {
            let excess = self.history.len() - MAX_TAB_HISTORY;
            self.history.drain(0..excess);
        }
        self.history_index = self.history.len().saturating_sub(1);
        self.url = clean;
        self.title = next_title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| browser_display_host(&self.url));
    }

    /// Steps one entry backward in tab history and returns the new URL if changed.
    pub fn go_back(&mut self) -> Option<&str> {
        if !self.can_go_back() {
            return None;
        }
        self.history_index -= 1;
        self.url = self.history[self.history_index].clone();
        self.title = browser_display_host(&self.url);
        Some(self.url.as_str())
    }

    /// Steps one entry forward in tab history and returns the new URL if changed.
    pub fn go_forward(&mut self) -> Option<&str> {
        if !self.can_go_forward() {
            return None;
        }
        self.history_index += 1;
        self.url = self.history[self.history_index].clone();
        self.title = browser_display_host(&self.url);
        Some(self.url.as_str())
    }
}

/// Complete state of the per-link browser chooser and reopenable in-app browser tabs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InAppBrowserState {
    /// Active per-link browser chooser prompt, if shown.
    pub chooser: Option<BrowserLinkPrompt>,
    /// Open and minimized in-app browser tabs preserved across chat switches.
    pub tabs: Vec<InAppBrowserTab>,
    /// Currently visible tab ID (`None` when minimized to the reopen dock).
    pub active_tab_id: Option<u64>,
    /// Next monotonically increasing tab or download ID.
    pub next_id: u64,
    /// Last transient status message (e.g. browser handoff or download saved).
    pub status_message: Option<String>,
    /// Last validation or external-browser error.
    pub error: Option<String>,
}

impl InAppBrowserState {
    /// Returns the currently visible active tab, if any.
    #[must_use]
    pub fn active_tab(&self) -> Option<&InAppBrowserTab> {
        let id = self.active_tab_id?;
        self.tabs.iter().find(|t| t.id == id)
    }

    /// Opens the per-link browser chooser prompt for `url`.
    pub fn open_chooser(&mut self, url: &str, title: Option<String>, source: BrowserTabSource) {
        self.error = None;
        self.status_message = None;
        let Some(clean) = validate_browser_url(url) else {
            self.error = Some("Only http:// and https:// links can be opened in a browser.".into());
            return;
        };
        let label = title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| browser_display_host(&clean));
        self.chooser = Some(BrowserLinkPrompt {
            url: clean,
            title: label,
            source,
        });
    }

    /// Dismisses the browser chooser without navigating so the user returns to chat.
    pub fn dismiss_chooser(&mut self) {
        self.chooser = None;
        self.error = None;
    }

    /// Opens (or focuses an existing) in-app browser tab for `url` and returns its tab ID.
    pub fn open_tab(
        &mut self,
        url: &str,
        title: Option<String>,
        source: BrowserTabSource,
    ) -> Option<u64> {
        self.error = None;
        self.chooser = None;
        let Some(clean) = validate_browser_url(url) else {
            self.error = Some("Only http:// and https:// links can be opened in-app.".into());
            return None;
        };
        if let Some(existing) = self
            .tabs
            .iter()
            .find(|t| t.url == clean && t.source == source)
        {
            let id = existing.id;
            self.active_tab_id = Some(id);
            self.status_message = Some("Reopened existing in-app browser tab".into());
            return Some(id);
        }
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        let label = title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| browser_display_host(&clean));
        let tab = InAppBrowserTab {
            id,
            title: label,
            url: clean.clone(),
            source,
            history: vec![clean],
            history_index: 0,
            downloads: Vec::new(),
        };
        if self.tabs.len() >= MAX_BROWSER_TABS {
            self.tabs.remove(0);
        }
        self.tabs.push(tab);
        self.active_tab_id = Some(id);
        self.status_message = Some("Opened in-app browser tab".into());
        Some(id)
    }

    /// Minimizes the currently active tab to the dock without losing history or downloads.
    pub fn minimize_active(&mut self) {
        if self.active_tab_id.take().is_some() {
            self.status_message = Some("Browser tab minimized — tap dock to reopen".into());
        }
    }

    /// Reopens a minimized or background tab by `tab_id`.
    pub fn reopen_tab(&mut self, tab_id: u64) {
        if self.tabs.iter().any(|t| t.id == tab_id) {
            self.active_tab_id = Some(tab_id);
            self.chooser = None;
            self.error = None;
            self.status_message = Some("Reopened in-app browser tab".into());
        }
    }

    /// Navigates the active tab to `next_url`, appending to its history stack.
    pub fn navigate_active(&mut self, next_url: String, next_title: Option<String>) {
        let Some(id) = self.active_tab_id else {
            return;
        };
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.navigate(next_url, next_title);
        }
    }

    /// Navigates backward in the active tab's history stack.
    pub fn go_back_active(&mut self) -> Option<String> {
        let id = self.active_tab_id?;
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        tab.go_back().map(str::to_owned)
    }

    /// Navigates forward in the active tab's history stack.
    pub fn go_forward_active(&mut self) -> Option<String> {
        let id = self.active_tab_id?;
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        tab.go_forward().map(str::to_owned)
    }

    /// Records a file download inside the specified tab (or active tab).
    pub fn record_download(
        &mut self,
        tab_id: u64,
        file_name: String,
        url: String,
        size_bytes: u64,
        status: BrowserDownloadStatus,
    ) {
        self.next_id = self.next_id.saturating_add(1);
        let dl_id = self.next_id;
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        let clean_name = if file_name.trim().is_empty() {
            suggested_download_name(&url)
        } else {
            file_name.trim().to_owned()
        };
        tab.downloads.push(BrowserDownloadEntry {
            id: dl_id,
            file_name: clean_name.clone(),
            url,
            size_bytes,
            status,
        });
        if tab.downloads.len() > MAX_TAB_DOWNLOADS {
            tab.downloads.remove(0);
        }
        self.status_message = Some(format!("Saved download: {clean_name}"));
    }

    /// Closes a tab by `tab_id` and minimizes or activates no tab.
    pub fn close_tab(&mut self, tab_id: u64) {
        self.tabs.retain(|t| t.id != tab_id);
        if self.active_tab_id == Some(tab_id) {
            self.active_tab_id = None;
        }
    }
}

/// Validates and trims an external HTTP(S) URL for browser navigation.
#[must_use]
pub fn validate_browser_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return None;
    }
    let rest = trimmed.split_once("://").map_or_default(|(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Extracts a concise display hostname from an HTTP(S) URL.
#[must_use]
pub fn browser_display_host(url: &str) -> String {
    url.split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .filter(|h| !h.is_empty())
        .unwrap_or("Web Page")
        .to_owned()
}

/// Derives a safe fallback filename from a download URL.
#[must_use]
pub fn suggested_download_name(url: &str) -> String {
    let path_part = url.split(['?', '#']).next().unwrap_or(url);
    let segment = path_part
        .rsplit('/')
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains(':'));
    match segment {
        Some(name) if name.contains('.') => name.to_owned(),
        Some(name) => format!("{name}.html"),
        None => format!("{}.html", browser_display_host(url)),
    }
}
