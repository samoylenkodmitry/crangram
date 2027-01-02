//! Account-scoped destinations for local notifications.

use std::fmt;

use crangram_mtproto::Environment;
use crangram_voip::protocol::CallId;

use crate::{AccountProfile, ChatId, deep_link::positive};

const PREFIX: &str = "crangram://notification/";

/// Topic settings apply only to forums. A linked group can contain both
/// ordinary replies and comments. The client checks the root on a tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MessageScope {
    Chat,
    Topic(i32),
    Reply(i32),
}

impl From<Option<i32>> for MessageScope {
    fn from(topic: Option<i32>) -> Self {
        topic.map_or(Self::Chat, Self::Topic)
    }
}

impl MessageScope {
    pub(crate) fn thread_id(self) -> Option<i32> {
        match self {
            Self::Topic(id) | Self::Reply(id) => Some(id),
            Self::Chat => None,
        }
    }

    pub(crate) fn topic(self) -> Option<i32> {
        match self {
            Self::Topic(id) => Some(id),
            Self::Chat | Self::Reply(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Message {
        chat: ChatId,
        id: i32,
        scope: MessageScope,
    },
    Story {
        peer: ChatId,
        id: i32,
    },
    Secret(i32),
    Call(CallId),
}

impl Target {
    pub(crate) fn deleted(
        self,
        date: i32,
        removed: impl Fn(ChatId, i64, Option<i32>) -> bool,
    ) -> bool {
        let Self::Message { id, .. } = self else {
            return false;
        };
        // The stored date belongs to the notification's message, never to its root.
        self.references_message(|peer, message| {
            removed(peer, i64::from(message), (message == id).then_some(date))
        })
    }

    pub(crate) fn references_message(self, matches: impl Fn(ChatId, i32) -> bool) -> bool {
        let Self::Message { chat, id, scope } = self else {
            return false;
        };
        // A forum's topic ID selects a discussion, even for General. Only a
        // linked reply explicitly depends on a second message in this chat.
        matches(chat, id) || matches!(scope, MessageScope::Reply(root) if matches(chat, root))
    }
}

/// The destination of a local alert. The link contains no message text or access hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationLink {
    pub(crate) owner: i64,
    pub(crate) environment: Environment,
    pub(crate) target: Target,
}

impl NotificationLink {
    /// Parses a CranGram notification URI without matching against any account.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let mut path = input.strip_prefix(PREFIX)?.split('/');
        let environment = match path.next()? {
            "test" => Environment::Test,
            "production" => Environment::Production,
            _ => return None,
        };
        let owner = positive(path.next()?)?;
        let kind = path.next()?;
        let peer = path.next()?;
        let target = match kind {
            "call" => Target::Call(CallId(peer.parse().ok()?)),
            "secret" => Target::Secret(peer.parse().ok()?),
            "story-user" | "story-channel" => {
                let owner: i64 = positive(peer)?;
                let peer = if kind == "story-user" {
                    ChatId::User(owner)
                } else {
                    owner.checked_add(ChatId::CHANNEL_OFFSET)?;
                    ChatId::Channel(owner)
                };
                Target::Story {
                    peer,
                    id: positive(path.next()?)?,
                }
            }
            _ => {
                let peer: i64 = positive(peer)?;
                let chat = match kind {
                    "user" => ChatId::User(peer),
                    "group" => ChatId::Group(peer),
                    "channel" if peer.checked_add(ChatId::CHANNEL_OFFSET).is_some() => {
                        ChatId::Channel(peer)
                    }
                    _ => return None,
                };
                let id = positive(path.next()?)?;
                let scope = match (chat, path.next()) {
                    (_, None) => MessageScope::Chat,
                    (ChatId::Channel(_), Some("reply")) => {
                        let root: i32 = positive(path.next()?)?;
                        if root >= id {
                            return None;
                        }
                        MessageScope::Reply(root)
                    }
                    (ChatId::Channel(_), Some(topic)) => MessageScope::Topic(positive(topic)?),
                    _ => return None,
                };
                Target::Message { chat, id, scope }
            }
        };
        if path.next().is_some() {
            return None;
        }
        Some(Self {
            owner,
            environment,
            target,
        })
    }

    /// Resolves a tap for this signed-in account. A link cannot issue a Telegram action.
    #[must_use]
    pub fn for_profile(input: &str, profile: &AccountProfile) -> Option<Self> {
        let link = Self::parse(input)?;
        if link.owner != profile.user_id
            || environment_name(link.environment) != profile.environment
        {
            return None;
        }
        Some(link)
    }

    /// Resolves a tap against any signed-in account in the local multi-account registry (`A05`).
    #[must_use]
    pub fn for_accounts(input: &str, accounts: &[crate::AccountSummary]) -> Option<Self> {
        let link = Self::parse(input)?;
        let key = link.account_key();
        accounts
            .iter()
            .any(|entry| entry.key == key)
            .then_some(link)
    }

    /// Returns the account identity that owns this notification destination.
    #[must_use]
    pub const fn account_key(self) -> crate::AccountKey {
        crate::AccountKey::new(self.environment, self.owner)
    }

    /// The incoming call to expand, if this notification is for a call.
    #[must_use]
    pub fn call_id(self) -> Option<CallId> {
        if let Target::Call(id) = self.target {
            Some(id)
        } else {
            None
        }
    }
}

pub(crate) const fn environment_name(env: Environment) -> &'static str {
    match env {
        Environment::Production => "Production",
        Environment::Test => "Test",
    }
}

impl fmt::Display for NotificationLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env = match self.environment {
            Environment::Production => "production",
            Environment::Test => "test",
        };
        write!(f, "{PREFIX}{env}/{}/", self.owner)?;
        match self.target {
            Target::Call(CallId(id)) => write!(f, "call/{id}"),
            Target::Secret(id) => write!(f, "secret/{id}"),
            Target::Story { peer, id } => match peer {
                ChatId::User(user) => write!(f, "story-user/{user}/{id}"),
                ChatId::Channel(channel) => write!(f, "story-channel/{channel}/{id}"),
                _ => Err(fmt::Error),
            },
            Target::Message { chat, id, scope } => {
                match chat {
                    ChatId::User(user) => write!(f, "user/{user}/{id}")?,
                    ChatId::Group(group) => write!(f, "group/{group}/{id}")?,
                    ChatId::Channel(channel) => write!(f, "channel/{channel}/{id}")?,
                    ChatId::Secret(secret) => return write!(f, "secret/{secret}"),
                }
                match scope {
                    MessageScope::Chat => Ok(()),
                    MessageScope::Topic(topic) => write!(f, "/{topic}"),
                    MessageScope::Reply(root) => write!(f, "/reply/{root}"),
                }
            }
        }
    }
}
