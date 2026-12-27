//! Channel discussions and comment threads in linked supergroups.

use crangram_tl::api::{enums, types};

use crate::{ChatId, updates::peer_to_chat_id};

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
    /// Fetch the previous page.
    Older,
    /// Refresh the latest page or retry a failed lookup.
    Refresh,
    /// Post a text message to the group or a comment to the thread.
    Send(String),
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

/// A row in a channel discussion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussionMessage {
    /// Unique message ID in the discussion group.
    pub id: i32,
    /// Display name of the author.
    pub author: String,
    /// Text, caption or media description.
    pub text: String,
    /// Local display time.
    pub time: String,
    /// Whether the current user sent the message.
    pub outgoing: bool,
}

/// Visible discussion state, independent of the channel timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussion {
    /// Channel and optional post from which this discussion opened.
    pub target: DiscussionTarget,
    /// Linked group name.
    pub title: String,
    /// Preview of the post at the top of a comment thread.
    pub post: Option<String>,
    /// Loaded rows ordered by increasing message ID.
    pub messages: Vec<DiscussionMessage>,
    /// Whether another page of older messages may exist.
    pub has_more: bool,
    /// Whether this account may post plain text to the linked group.
    pub can_send: bool,
    /// Most recent request state.
    pub status: DiscussionStatus,
    /// Number of messages acknowledged during this visit.
    pub sent: u64,
}

impl Discussion {
    /// Replaces the requested range with the server page. A refresh starts at
    /// the newest message. An older page starts below its exclusive cursor.
    pub fn merge_page(
        &mut self,
        page: impl IntoIterator<Item = DiscussionMessage>,
        before: Option<i32>,
        total: usize,
    ) {
        let mut page: Vec<_> = page
            .into_iter()
            .filter(|row| before.is_none_or(|limit| row.id < limit))
            .collect();
        page.sort_unstable_by_key(|row| row.id);
        page.dedup_by_key(|row| row.id);
        let oldest = page.first().map(|row| row.id);
        self.messages.retain(|row| {
            before.is_some_and(|limit| row.id >= limit)
                || oldest.is_some_and(|start| row.id < start)
        });
        self.messages.extend(page);
        self.messages.sort_unstable_by_key(|row| row.id);
        if self.messages.len() > total {
            self.messages.drain(..self.messages.len() - total);
        }
        self.has_more = oldest.is_some() && self.messages.len() < total;
        self.status = DiscussionStatus::Ready;
    }
}
