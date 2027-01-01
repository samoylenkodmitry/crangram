//! Channel discussions and comment threads in linked supergroups.

use crangram_tl::api::{enums, types};

use crate::{
    ChatId, ChatMessage, SendDeliveryMode, SharedBytes, TextSpan,
    updates::{message_preview, peer_to_chat_id},
};

/// A post with comments enabled, including posts with no comments yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PostComments {
    /// The linked supergroup in which the comments live.
    pub group_id: i64,
    /// Number of comments reported by Telegram.
    pub count: u32,
}

impl PostComments {
    /// Distinguishes a comment section from an ordinary reply counter.
    pub fn from_replies(replies: &types::MessageReplies) -> Option<Self> {
        let group_id = replies.channel_id.filter(|id| *id > 0)?;
        replies.comments.then_some(Self {
            group_id,
            count: replies.replies.max(0) as u32,
        })
    }

    /// Returns the ID of the automatic forward in the expected group.
    /// Telegram puts the original forward last in the newest-first response.
    pub fn root_id(self, result: &types::messages::DiscussionMessage) -> Option<i32> {
        let enums::Message::Message(root) = result.messages.last()? else {
            return None;
        };
        (root.id > 0 && peer_to_chat_id(&root.peer_id) == ChatId::Channel(self.group_id))
            .then_some(root.id)
    }
}

/// A linked group, or one channel post whose comments are open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiscussionTarget {
    /// ID of the broadcast channel.
    pub channel_id: i64,
    /// Original channel post ID. An absent ID selects the whole group.
    pub post_id: Option<i32>,
}

/// Actions scoped to the currently open discussion.
#[derive(Clone, Debug)]
pub enum DiscussionAction {
    /// Resolve the group or the automatic forward and load recent messages.
    Open,
    /// Dismiss the discussion without leaving the channel.
    Close,
    /// Return to the original broadcast post instead of the group's forwarded copy.
    ShowOriginalPost,
    /// Search only the open post thread. An empty query dismisses its results.
    Search(crate::ChatQuery),
    /// Load older matches for the same query.
    MoreMatches(crate::ChatQuery),
    /// Open the surrounding comments for a current match.
    ShowMatch(i64),
    /// Open the page around a quoted message inside this discussion.
    ShowReply(i64),
    /// Fetch the page before the loaded messages.
    Older,
    /// Fetch the page after the loaded messages.
    Newer,
    /// Fetch the newest page, wherever the loaded messages end.
    Latest,
    /// Look for new messages or repeat the request that failed.
    Refresh,
    /// Post a plain text message to the group or a comment to the thread.
    Send(String),
    /// Post formatted text with optional reply target and delivery mode.
    SendRich {
        /// Plain text body (entities use UTF-8 byte offsets into this body).
        text: String,
        /// Formatting spans for `text`.
        entities: Vec<TextSpan>,
        /// Optional specific comment ID to reply to within the thread.
        reply_to_id: Option<i64>,
        /// Selected excerpt of the original message.
        quote: Option<crate::MessageQuote>,
        /// Link card selected by the author.
        preview: crate::LinkPreview,
        /// Normal, silent, or scheduled delivery mode.
        delivery_mode: SendDeliveryMode,
    },
    /// Open an album addressed to this discussion or post.
    OpenAlbum {
        /// Comment or excerpt selected in the discussion composer.
        reply: Option<crate::AttachmentReply>,
    },
    /// Upload and send a photo, video, audio, or document attachment into the thread.
    SendAttachment {
        /// Presentation and selected comment or quote.
        options: crate::AttachmentOptions,
        /// Original filename.
        file_name: String,
        /// MIME type of the file.
        mime_type: String,
        /// Raw payload bytes.
        bytes: Vec<u8>,
        /// Optional caption text.
        caption: String,
    },
    /// Send a circular video to the resolved discussion group or post thread.
    SendRoundVideo(Box<crate::RoundVideoUpload>),
    /// Finish active voice recording and upload it as a voice note into the thread.
    SendVoice {
        /// Optional specific comment ID to reply to within the thread.
        reply_to_id: Option<i64>,
    },
    /// Send a recorded comment with its selected excerpt and notification preference.
    SendVoiceWithOptions(crate::AttachmentOptions),
    /// Send an existing Telegram sticker or saved GIF document into the thread.
    SendExistingDocument {
        /// Telegram document ID.
        doc_id: i64,
        /// Document access hash.
        access_hash: i64,
        /// Document file reference bytes.
        file_reference: Vec<u8>,
        /// Optional specific comment ID to reply to within the thread.
        reply_to_id: Option<i64>,
    },
    /// Join the linked discussion group when `join_to_send` prevents commenting.
    JoinGroup,
}

/// The request in progress or a recoverable error in the discussion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscussionStatus {
    /// The discussion is ready for input.
    Ready,
    /// Resolving the linked group or loading messages.
    Loading,
    /// Waiting for acknowledgement of an outgoing message.
    Sending,
    /// The last request failed.
    Failed(String),
}

/// Whether this account may write into a discussion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Posting {
    /// Telegram has not answered yet.
    Unknown,
    /// Messages are welcome.
    Allowed,
    /// The group takes messages of its members only. This account may join it.
    AfterJoining,
    /// The discussion is read only.
    Closed,
}

/// The place of a page of messages in the discussion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageSpan {
    /// The newest messages.
    Latest,
    /// The messages right before this ID.
    Before(i32),
    /// The messages right after this ID.
    After(i32),
    /// A window containing a selected comment and its neighbors.
    Around(i32),
}

impl PageSpan {
    fn holds(self, id: i64) -> bool {
        match self {
            Self::Latest | Self::Around(_) => true,
            Self::Before(end) => id < i64::from(end),
            Self::After(start) => id > i64::from(start),
        }
    }
}

/// Visible discussion state, independent of the channel timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Discussion {
    /// Channel and optional post from which this discussion opened.
    pub target: DiscussionTarget,
    /// Linked supergroup. A post with comments names it before the first answer.
    pub group_chat: Option<ChatId>,
    /// Chat that owns `root_messages` (the source channel or the linked group fallback).
    pub root_chat: Option<ChatId>,
    /// Forwarded root message ID inside the linked group when viewing a post thread.
    pub root_id: Option<i32>,
    /// Linked group name.
    pub title: String,
    /// Cached avatar image bytes for the linked discussion group.
    pub avatar_bytes: Option<SharedBytes>,
    /// Short preview of the post at the top of a comment thread.
    pub post: Option<String>,
    /// Full channel post message(s) (multiple entries when the post is a media album).
    pub root_messages: Vec<ChatMessage>,
    /// Loaded messages without a gap, ordered by increasing message ID.
    pub messages: Vec<ChatMessage>,
    /// Number of messages in the discussion, reported by Telegram.
    pub total: usize,
    /// Whether messages before the loaded ones may exist.
    pub has_older: bool,
    /// Whether messages after the loaded ones may exist.
    pub has_newer: bool,
    /// Whether this account may write here.
    pub posting: Posting,
    /// Most recent request state.
    pub status: DiscussionStatus,
    /// Results scoped to the forwarded post in the linked group.
    pub search: Option<crate::model::InChatSearchState>,
    /// Selected search result or notification once the surrounding page is available.
    pub search_focus: Option<i64>,
    /// Number of messages acknowledged during this visit.
    pub sent: u64,
}

impl Discussion {
    /// Finds a comment or root in the correct peer's message number space.
    #[must_use]
    pub fn message(&self, chat: ChatId, message_id: i64) -> Option<&ChatMessage> {
        if self.group_chat == Some(chat)
            && let Some(row) = self.messages.iter().find(|row| row.id == message_id)
        {
            return Some(row);
        }
        let root = self
            .root_chat
            .unwrap_or(ChatId::Channel(self.target.channel_id));
        if root == chat {
            return self.root_messages.iter().find(|row| row.id == message_id);
        }
        None
    }

    /// Checks whether the selected text remains available for a reply in another chat.
    #[must_use]
    pub fn contains_quote(&self, selection: &crate::SelectedQuote) -> bool {
        self.message(selection.source, i64::from(selection.message_id))
            .is_some_and(|row| {
                row.external_quote_id(selection.source) == Some(selection.message_id)
                    && selection.excerpt.matches(row)
            })
    }

    /// Adds the server page of `span`. The loaded messages stay without a gap: the newest page
    /// replaces them when it does not reach them.
    pub fn merge_page(
        &mut self,
        page: impl IntoIterator<Item = ChatMessage>,
        span: PageSpan,
        total: usize,
    ) {
        let mut page: Vec<_> = page.into_iter().filter(|row| span.holds(row.id)).collect();
        page.sort_unstable_by_key(|row| row.id);
        page.dedup_by_key(|row| row.id);
        let bounds = page.first().zip(page.last()).map(|(a, b)| (a.id, b.id));
        let reached = |start: i64| self.messages.last().is_some_and(|row| row.id >= start);
        let joins = match span {
            PageSpan::Around(_) => false,
            PageSpan::Latest => bounds.is_some_and(|(start, _)| reached(start)),
            PageSpan::Before(_) | PageSpan::After(_) => true,
        };
        if !joins {
            self.messages.clear();
        }
        if let Some((start, end)) = bounds {
            let newest = span == PageSpan::Latest;
            self.messages
                .retain(|row| row.id < start || (!newest && row.id > end));
        }
        self.messages.extend(page);
        self.messages.sort_unstable_by_key(|row| row.id);
        if self.messages.len() > total && !matches!(span, PageSpan::After(_)) {
            self.messages.drain(..self.messages.len() - total);
        }
        self.resolve_reply_previews();
        self.total = total.max(self.messages.len());
        let more = bounds.is_some() && self.messages.len() < total;
        match span {
            PageSpan::Around(_) => (self.has_older, self.has_newer) = (more, more),
            PageSpan::Latest => (self.has_older, self.has_newer) = (more, false),
            PageSpan::Before(_) => self.has_older = more,
            PageSpan::After(_) => self.has_newer = more,
        }
        self.status = DiscussionStatus::Ready;
    }

    /// Resolves `reply_preview` for comments that reply to other comments in this thread,
    /// and hides redundant reply headers pointing directly at the thread's root post.
    pub fn resolve_reply_previews(&mut self) {
        let root_i64 = self.root_id.map(i64::from);
        let previews: Vec<(i64, String)> = self
            .messages
            .iter()
            .filter_map(|m| {
                let preview = message_preview(m);
                (!preview.is_empty()).then_some((m.id, preview))
            })
            .collect();
        for msg in &mut self.messages {
            if msg.reply_preview.is_none()
                && root_i64.is_some_and(|root| msg.reply_to_id == Some(root))
            {
                msg.reply_to_id = None;
                msg.reply_preview = None;
                continue;
            }
            if msg.reply_preview.is_none()
                && let Some(parent_id) = msg.reply_to_id
                && let Ok(pos) = previews.binary_search_by_key(&parent_id, |(id, _)| *id)
            {
                msg.reply_preview = Some(previews[pos].1.as_str().into());
            }
        }
    }
}
