// The tabs of the topics of a forum, in a drop of glass.

use std::sync::Arc;

use crangram_client::{ChatId, ForumTopicSummary};
use cranpose::prelude::*;
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::CrangramPalette,
    underline_tabs::{UnderlineTab, UnderlineTabs, UnderlineTabsSpec},
};

const TABS: UnderlineTabsSpec = UnderlineTabsSpec {
    text: 17.0,
    height: 60.0,
    under: 7.0,
    inset: 14.0,
    gap: 10.0,
    start: 10.0,
};

/// What the tabs show as chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenTopic {
    /// The list of topics is open.
    None,
    /// The messages of all topics are open.
    All,
    Topic(i32),
}

impl OpenTopic {
    // The tab of every topic at once comes first.
    fn place(self, topics: &[ForumTopicSummary]) -> Option<usize> {
        match self {
            Self::None => None,
            Self::All => Some(0),
            Self::Topic(id) => topics
                .iter()
                .position(|topic| topic.id == id)
                .map(|at| at + 1),
        }
    }
}

#[composable]
pub(crate) fn TopicTabs(
    chat_id: ChatId,
    topics: Arc<[ForumTopicSummary]>,
    open: OpenTopic,
    tag: &'static str,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let selected = open.place(&topics);
    let tabs = std::iter::once(UnderlineTab {
        label: "All".to_owned(),
        count: None,
        tag: "forum-strip-all".to_owned(),
    })
    .chain(topics.iter().map(|topic| UnderlineTab {
        label: topic.title.clone(),
        count: None,
        tag: format!("forum-strip-topic-{}", topic.id),
    }))
    .collect();
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 2.0),
        BoxSpec::new(),
        move || {
            UnderlineTabs(
                Arc::clone(&tabs),
                selected,
                TABS,
                palette,
                crate::glass::field(Modifier::empty().fill_max_width(), palette.surface)
                    .test_tag(tag),
                {
                    let topics = Arc::clone(&topics);
                    move |at| {
                        let topic = at.checked_sub(1).map(|at| topics[at].id);
                        vm.get().on_select_forum_topic(chat_id, topic);
                    }
                },
            );
        },
    );
}
