//! Editable chat folder rules (`messages.updateDialogFilter` / `messages.updateDialogFiltersOrder`).

use crangram_tl::api::{enums, types};

use crate::{ChatId, updates::DialogFilterRule};

/// Maximum Telegram chat folder title length in Unicode scalar characters.
pub const MAX_FOLDER_TITLE_CHARS: usize = 12;

/// Requested account-wide visibility of chat folder tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderTagVisibility {
    /// Show enabled folder labels below chat previews.
    Show,
    /// Hide every label without clearing the saved colors.
    Hide,
}

/// Telegram's seven folder label colors and the per-folder visibility choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderTagColor {
    /// Omit this folder from dialog rows.
    Hidden,
    /// Red.
    Red,
    /// Orange.
    Orange,
    /// Violet.
    Violet,
    /// Green.
    Green,
    /// Cyan.
    Cyan,
    /// Blue.
    Blue,
    /// Pink.
    Pink,
}

impl FolderTagColor {
    /// All label choices in server order, including the option to hide the tag.
    pub const ALL: [Self; 8] = [
        Self::Hidden,
        Self::Red,
        Self::Orange,
        Self::Violet,
        Self::Green,
        Self::Cyan,
        Self::Blue,
        Self::Pink,
    ];

    /// Telegram uses the same accent colors as the fallback avatars.
    #[must_use]
    pub fn accent_index(self) -> Option<u8> {
        u8::try_from(self.wire()).ok()
    }

    pub(crate) fn wire(self) -> i32 {
        match self {
            Self::Hidden => -1,
            Self::Red => 0,
            Self::Orange => 1,
            Self::Violet => 2,
            Self::Green => 3,
            Self::Cyan => 4,
            Self::Blue => 5,
            Self::Pink => 6,
        }
    }
}

/// Presentation options supplied by Telegram for ordinary and shared folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderAppearance {
    /// Optional emoji shown before the name. It does not count toward the title limit.
    pub icon: Option<String>,
    pub(crate) tag_color: Option<i32>,
    pub(crate) pending_tag: Option<FolderTagColor>,
    pub(crate) title_noanimate: bool,
    pub(crate) title_entities: Vec<crate::model::TextSpan>,
    pub(crate) has_my_invites: bool,
}

impl FolderAppearance {
    /// Returns the chosen color or the known server value. Unknown values survive other edits.
    #[must_use]
    pub fn tag(&self) -> Option<FolderTagColor> {
        self.pending_tag.or_else(|| {
            FolderTagColor::ALL
                .into_iter()
                .find(|c| Some(c.wire()) == self.tag_color)
        })
    }

    /// Stages a label change for the next folder save.
    pub fn select_tag(&mut self, tag: FolderTagColor) {
        self.pending_tag = Some(tag);
    }
}

pub(crate) fn tab_title(title: &str, icon: Option<&str>) -> String {
    match icon.filter(|s| !s.is_empty()) {
        Some(glyph) => format!("{glyph} {title}"),
        None => title.to_owned(),
    }
}

/// Editable representation of a user-defined or shared Telegram chat folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderRule {
    /// Folder filter ID (`0` allocates a new unused ID in `2..=255` when creating).
    pub id: i32,
    /// Display title shown in the folder tab bar (1..=12 characters).
    pub title: String,
    /// The icon and the original title and tag settings.
    pub appearance: FolderAppearance,
    /// Whether this is a shared chatlist folder (`dialogFilterChatlist`).
    pub is_chatlist: bool,
    /// Include private chats with contacts.
    pub contacts: bool,
    /// Include private chats with non-contacts.
    pub non_contacts: bool,
    /// Include basic groups and supergroups.
    pub groups: bool,
    /// Include broadcast channels.
    pub broadcasts: bool,
    /// Include bot chats.
    pub bots: bool,
    /// Exclude muted chats.
    pub exclude_muted: bool,
    /// Exclude read chats (show only unread).
    pub exclude_read: bool,
    /// Exclude archived chats (`folder_id == 1`).
    pub exclude_archived: bool,
    /// Explicitly pinned cloud chats inside this folder.
    pub pinned_peers: Vec<ChatId>,
    /// Explicitly always-included cloud chats.
    pub include_peers: Vec<ChatId>,
    /// Explicitly never-included cloud chats.
    pub exclude_peers: Vec<ChatId>,
}

impl FolderRule {
    /// Display the icon and title without including the icon in the editable name.
    #[must_use]
    pub fn tab_title(&self) -> String {
        tab_title(&self.title, self.appearance.icon.as_deref())
    }

    /// Converts a parsed client [`DialogFilterRule`] into an editable [`FolderRule`].
    #[must_use]
    pub fn from_dialog_filter_rule(rule: &DialogFilterRule) -> Self {
        match rule {
            DialogFilterRule::Filter {
                id,
                title,
                appearance,
                contacts,
                non_contacts,
                groups,
                broadcasts,
                bots,
                exclude_muted,
                exclude_read,
                exclude_archived,
                pinned_peers,
                include_peers,
                exclude_peers,
            } => Self {
                id: *id,
                title: title.clone(),
                appearance: appearance.clone(),
                is_chatlist: false,
                contacts: *contacts,
                non_contacts: *non_contacts,
                groups: *groups,
                broadcasts: *broadcasts,
                bots: *bots,
                exclude_muted: *exclude_muted,
                exclude_read: *exclude_read,
                exclude_archived: *exclude_archived,
                pinned_peers: pinned_peers.clone(),
                include_peers: include_peers.clone(),
                exclude_peers: exclude_peers.clone(),
            },
            DialogFilterRule::Chatlist {
                id,
                title,
                appearance,
                pinned_peers,
                include_peers,
            } => Self {
                id: *id,
                title: title.clone(),
                appearance: appearance.clone(),
                is_chatlist: true,
                pinned_peers: pinned_peers.clone(),
                include_peers: include_peers.clone(),
                ..Self::default()
            },
        }
    }

    /// Converts this editable rule into a client [`DialogFilterRule`].
    #[must_use]
    pub fn into_dialog_filter_rule(self) -> DialogFilterRule {
        if self.is_chatlist {
            DialogFilterRule::Chatlist {
                id: self.id,
                title: self.title,
                appearance: self.appearance,
                pinned_peers: self.pinned_peers,
                include_peers: self.include_peers,
            }
        } else {
            DialogFilterRule::Filter {
                id: self.id,
                title: self.title,
                appearance: self.appearance,
                contacts: self.contacts,
                non_contacts: self.non_contacts,
                groups: self.groups,
                broadcasts: self.broadcasts,
                bots: self.bots,
                exclude_muted: self.exclude_muted,
                exclude_read: self.exclude_read,
                exclude_archived: self.exclude_archived,
                pinned_peers: self.pinned_peers,
                include_peers: self.include_peers,
                exclude_peers: self.exclude_peers,
            }
        }
    }

    /// Keep server-owned settings through edits. An edited name may move or remove
    /// custom emoji, so its offsets must be recalculated against the original name.
    pub(crate) fn preserve_appearance(&mut self, previous: &DialogFilterRule) {
        let original = previous.appearance();
        let icon = self.appearance.icon.take();
        self.appearance.clone_from(original);
        self.appearance.icon = icon;
        if self.title != previous.title() && !original.title_entities.is_empty() {
            let mut edited = crate::RichText {
                text: std::mem::take(&mut self.title),
                entities: Vec::new(),
            };
            edited.preserve_custom_emoji(previous.title(), &original.title_entities);
            self.title = edited.text;
            self.appearance.title_entities = edited.entities;
        }
    }

    /// Copies a regular filter into a new draft without carrying server-owned metadata.
    pub fn make_copy(&mut self) {
        if self.is_chatlist {
            return;
        }
        self.id = 0;
        let icon = self.appearance.icon.take();
        self.appearance = FolderAppearance {
            icon,
            ..FolderAppearance::default()
        };
    }

    /// Returns `true` when at least one chat category or explicit peer is included.
    #[must_use]
    pub fn has_inclusion(&self) -> bool {
        self.contacts
            || self.non_contacts
            || self.groups
            || self.broadcasts
            || self.bots
            || !self.pinned_peers.is_empty()
            || !self.include_peers.is_empty()
    }

    /// Trims title, removes secret chats, deduplicates peer lists, and keeps exclusions disjoint
    /// from pinned/included peers.
    pub fn normalize(&mut self) {
        self.title = self.title.trim().to_owned();
        dedup_cloud_peers(&mut self.pinned_peers);
        dedup_cloud_peers(&mut self.include_peers);
        dedup_cloud_peers(&mut self.exclude_peers);
        // Pinned chats are implicitly included; keep include/exclude sets cleanly disjoint.
        self.include_peers
            .retain(|p| !self.pinned_peers.contains(p));
        self.exclude_peers
            .retain(|p| !self.pinned_peers.contains(p) && !self.include_peers.contains(p));
        if self.is_chatlist {
            self.contacts = false;
            self.non_contacts = false;
            self.groups = false;
            self.broadcasts = false;
            self.bots = false;
            self.exclude_muted = false;
            self.exclude_read = false;
            self.exclude_archived = false;
            self.exclude_peers.clear();
        }
    }

    pub(crate) fn to_tl(
        &self,
        resolve_peer: impl Fn(ChatId) -> Option<enums::InputPeer>,
    ) -> Result<enums::DialogFilter, ChatId> {
        let pinned_peers = resolve_peer_list(&self.pinned_peers, &resolve_peer)?;
        let include_peers = resolve_peer_list(&self.include_peers, &resolve_peer)?;
        let title = types::TextWithEntities {
            text: self.title.clone(),
            entities: crate::encode_entities(&self.title, &self.appearance.title_entities),
        };
        if self.is_chatlist {
            Ok(enums::DialogFilter::Chatlist(Box::new(
                types::DialogFilterChatlist {
                    has_my_invites: self.appearance.has_my_invites,
                    title_noanimate: self.appearance.title_noanimate,
                    id: self.id,
                    title,
                    emoticon: self.appearance.icon.clone(),
                    color: self.appearance.tag_color,
                    pinned_peers,
                    include_peers,
                },
            )))
        } else {
            let exclude_peers = resolve_peer_list(&self.exclude_peers, &resolve_peer)?;
            Ok(enums::DialogFilter::DialogFilter(Box::new(
                types::DialogFilter {
                    contacts: self.contacts,
                    non_contacts: self.non_contacts,
                    groups: self.groups,
                    broadcasts: self.broadcasts,
                    bots: self.bots,
                    exclude_muted: self.exclude_muted,
                    exclude_read: self.exclude_read,
                    exclude_archived: self.exclude_archived,
                    title_noanimate: self.appearance.title_noanimate,
                    id: self.id,
                    title,
                    emoticon: self.appearance.icon.clone(),
                    color: self.appearance.tag_color,
                    pinned_peers,
                    include_peers,
                    exclude_peers,
                },
            )))
        }
    }
}

/// Telegram's folder quotas for a single plan. Unknown quotas leave the decision to Telegram.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FolderLimits {
    /// Number of server filters, excluding All Chats and Archive.
    pub folders: Option<usize>,
    /// Number of explicitly included chats or excluded chats per list.
    pub chats: Option<usize>,
    /// Number of pinned peers inside one filter.
    pub pins: Option<usize>,
}

#[derive(Default)]
pub(crate) struct FolderUsage {
    pins: usize,
    included: usize,
    excluded: usize,
}

impl From<&FolderRule> for FolderUsage {
    fn from(rule: &FolderRule) -> Self {
        Self {
            pins: rule.pinned_peers.len(),
            included: rule.pinned_peers.len() + rule.include_peers.len(),
            excluded: rule.exclude_peers.len(),
        }
    }
}

impl From<&DialogFilterRule> for FolderUsage {
    fn from(rule: &DialogFilterRule) -> Self {
        let (pins, included, excluded) = match rule {
            DialogFilterRule::Filter {
                pinned_peers,
                include_peers,
                exclude_peers,
                ..
            } => (pinned_peers, include_peers, exclude_peers.len()),
            DialogFilterRule::Chatlist {
                pinned_peers,
                include_peers,
                ..
            } => (pinned_peers, include_peers, 0),
        };
        Self {
            pins: pins.len(),
            included: pins.len() + included.len(),
            excluded,
        }
    }
}

impl FolderLimits {
    pub(crate) fn parse(fields: &[types::JsonObjectValue], plan: &str) -> Self {
        let read = |prefix: &str| {
            crate::account_limits::quota(fields, &format!("{prefix}_{plan}"))
                .and_then(|n| usize::try_from(n).ok())
        };
        Self {
            folders: read("dialog_filters_limit"),
            chats: read("dialog_filters_chats_limit"),
            pins: read("dialogs_folder_pinned_limit"),
        }
    }

    /// Whether another folder may be created without exceeding a known limit.
    #[must_use]
    pub fn can_create(self, count: usize) -> bool {
        self.folders.is_none_or(|max| count < max)
    }

    /// Explains a limit exceeded by a normalized change. A downgrade must still
    /// allow renaming folders and removing peers from an over-limit list.
    #[must_use]
    pub fn violation(self, rule: &FolderRule, previous: Option<&FolderRule>) -> Option<String> {
        self.check_usage(rule, previous.map(FolderUsage::from).unwrap_or_default())
    }

    pub(crate) fn check_usage(self, rule: &FolderRule, old: FolderUsage) -> Option<String> {
        let current = FolderUsage::from(rule);
        for (name, max, count, prior) in [
            ("pins", self.pins, current.pins, old.pins),
            ("included chats", self.chats, current.included, old.included),
            ("excluded chats", self.chats, current.excluded, old.excluded),
        ] {
            if let Some(max) = max
                && count > max
                && count > prior
            {
                return Some(format!(
                    "This folder has {count} {name}. Your account allows {max}."
                ));
            }
        }
        None
    }
}

/// A successful folder write. Repeated writes of the same folder have distinct receipts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FolderReceipt {
    /// Folder ID allocated or updated by Telegram.
    pub id: i32,
    sequence: u64,
}

/// Async status of folder create/edit/delete/reorder requests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderEditorState {
    /// Last confirmed save in this account. Errors and unrelated refreshes never advance it.
    pub saved: Option<FolderReceipt>,
    /// Quotas for the signed-in user. Unknown values defer to Telegram.
    pub limits: FolderLimits,
    /// Number of custom filters before Telegram's All Chats tab. Archive is local.
    pub all_chats_position: usize,
    /// Confirmed account setting from Telegram. A pending toggle leaves it unchanged.
    pub tags_enabled: bool,
    /// Whether a folder mutation or reorder RPC is currently in flight.
    pub busy: bool,
    /// Latest validation or Telegram RPC error message.
    pub error: Option<String>,
}

impl FolderEditorState {
    pub(crate) fn confirm(&mut self, id: i32) {
        let sequence = self.saved.map_or(1, |r| r.sequence.wrapping_add(1));
        self.saved = Some(FolderReceipt { id, sequence });
        self.error = None;
    }
}

fn resolve_peer_list(
    ids: &[ChatId],
    resolve_peer: &impl Fn(ChatId) -> Option<enums::InputPeer>,
) -> Result<Vec<enums::InputPeer>, ChatId> {
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        let Some(peer) = resolve_peer(id) else {
            return Err(id);
        };
        out.push(peer);
    }
    Ok(out)
}

fn dedup_cloud_peers(peers: &mut Vec<ChatId>) {
    let mut out = Vec::with_capacity(peers.len());
    for &peer in peers.iter() {
        if !peer.is_secret() && !out.contains(&peer) {
            out.push(peer);
        }
    }
    *peers = out;
}
