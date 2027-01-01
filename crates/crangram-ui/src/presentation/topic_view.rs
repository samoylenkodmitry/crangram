//! Which topics of a forum the list shows, and in what order.

use crangram_client::model::ForumTopicSummary;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum TopicFilter {
    #[default]
    All,
    Unread,
    Pinned,
}

impl TopicFilter {
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::Unread, Self::Pinned];

    fn takes(self, topic: &ForumTopicSummary) -> bool {
        match self {
            Self::All => true,
            Self::Unread => topic.unread_count > 0,
            Self::Pinned => topic.pinned,
        }
    }
}

/// Pinned topics stay on top in every order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TopicOrder {
    /// The order of the server.
    #[default]
    Newest,
    Unread,
    Name,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TopicView {
    pub(crate) filter: TopicFilter,
    pub(crate) order: TopicOrder,
}

impl TopicView {
    /// The places in `topics` of the topics to show, from top to bottom.
    pub(crate) fn shown(self, topics: &[ForumTopicSummary]) -> Vec<usize> {
        let mut shown: Vec<usize> = (0..topics.len())
            .filter(|at| self.filter.takes(&topics[*at]))
            .collect();
        match self.order {
            TopicOrder::Newest => {}
            TopicOrder::Unread => shown.sort_by_key(|at| {
                let topic = &topics[*at];
                (!topic.pinned, topic.unread_count == 0)
            }),
            TopicOrder::Name => shown.sort_by_cached_key(|at| {
                let topic = &topics[*at];
                (!topic.pinned, topic.title.to_lowercase())
            }),
        }
        shown
    }
}
