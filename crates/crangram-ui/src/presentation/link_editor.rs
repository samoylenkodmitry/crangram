//! Preview choices belong to one draft. An edit must leave the draft alone.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use coroflow::{FlowExt, MainScope, MutableStateFlow, StateFlow};
use crangram_client::{
    CardContent, ClientCommand, ComposerCard, DiscussionTarget, DraftPreviewPreference,
    LinkPreview, PreviewLayout, PreviewSize, PreviewTarget, client::DraftTarget,
};

use crate::data::TelegramRepository;

#[derive(Clone, PartialEq, Eq, Default)]
pub(crate) struct PreviewOptions {
    source: Option<PreviewTarget>,
    pub(crate) links: Vec<String>,
    pub(crate) choice: LinkPreview,
}

impl PreviewOptions {
    fn visible_url(&self) -> Option<&str> {
        if self.choice == LinkPreview::Hidden {
            return None;
        }
        self.selected().map(|(link, _)| link)
    }

    pub(crate) fn content(&self, card: Option<ComposerCard>) -> Option<CardContent> {
        let url = self.visible_url()?;
        card.filter(|item| Some(item.target) == self.source && item.url == url)
            .map(|item| item.content)
    }

    pub(crate) fn selected(&self) -> Option<(&str, PreviewLayout)> {
        match &self.choice {
            LinkPreview::Selected { url, layout } => Some((url, *layout)),
            _ => self
                .links
                .first()
                .map(|link| (link.as_str(), PreviewLayout::default())),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ComposerTarget {
    pub(crate) draft: DraftTarget,
    pub(crate) edit: Option<i64>,
}

struct DraftChoice {
    observed: DraftPreviewPreference,
    choice: LinkPreview,
}

fn preference(choice: &LinkPreview) -> DraftPreviewPreference {
    match choice {
        LinkPreview::Hidden => DraftPreviewPreference::Disabled,
        LinkPreview::Selected { layout, .. } if layout.above => DraftPreviewPreference::MediaAbove,
        _ => DraftPreviewPreference::Automatic,
    }
}

fn restored(preview: DraftPreviewPreference, links: &[String]) -> LinkPreview {
    match (preview, links.first()) {
        (DraftPreviewPreference::Disabled, Some(_)) => LinkPreview::Hidden,
        (DraftPreviewPreference::MediaAbove, Some(url)) => LinkPreview::Selected {
            url: url.clone(),
            layout: PreviewLayout {
                above: true,
                ..PreviewLayout::default()
            },
        },
        _ => LinkPreview::Automatic,
    }
}

pub(crate) struct LinkEditor {
    current: MutableStateFlow<PreviewOptions>,
    target: Cell<Option<ComposerTarget>>,
    choices: RefCell<HashMap<ComposerTarget, DraftChoice>>,
    telegram: TelegramRepository,
    discussion: Option<DiscussionTarget>,
}

impl LinkEditor {
    pub(crate) fn new(
        scope: &MainScope,
        telegram: TelegramRepository,
        discussion: Option<DiscussionTarget>,
    ) -> Self {
        let current = MutableStateFlow::new(PreviewOptions::default());
        // Only a change to the selected URL or destination needs a server request.
        let queries = super::search_query::scoped_queries(current.as_state_flow().map(|state| {
            (
                state.visible_url().unwrap_or_default().to_owned(),
                state.source,
            )
        }));
        let repo = telegram.clone();
        scope.launch(async move {
            queries
                .collect(move |(url, source)| {
                    if let Some(target) = source {
                        repo.dispatch(ClientCommand::PreviewLink {
                            target,
                            url: (!url.is_empty()).then_some(url),
                        });
                    }
                })
                .await;
        });
        Self {
            telegram,
            discussion,
            current,
            target: Cell::new(None),
            choices: RefCell::default(),
        }
    }

    pub(crate) fn cards(&self) -> StateFlow<Option<ComposerCard>> {
        self.telegram.composer_card()
    }

    fn source(&self, target: ComposerTarget) -> PreviewTarget {
        self.discussion
            .map_or(PreviewTarget::Chat(target.draft), PreviewTarget::Discussion)
    }

    pub(crate) fn on_retry(&self) {
        let state = self.current.value();
        if let (Some(target), Some(url)) = (state.source, state.visible_url()) {
            self.telegram.dispatch(ClientCommand::PreviewLink {
                target,
                url: Some(url.to_owned()),
            });
        }
    }

    pub(crate) fn options(&self) -> StateFlow<PreviewOptions> {
        self.current.as_state_flow()
    }

    pub(crate) fn on_input(
        &self,
        target: ComposerTarget,
        links: Vec<String>,
        initial: LinkPreview,
        saved: DraftPreviewPreference,
    ) {
        self.target.set(Some(target));
        let observed = if self.draft_repository(target).is_some() {
            saved
        } else {
            DraftPreviewPreference::Automatic
        };
        let previous = self.choices.borrow_mut().remove(&target);
        let choice = match previous {
            // An acknowledgement must keep the local URL and size.
            Some(entry) if entry.observed == observed || preference(&entry.choice) == observed => {
                entry.choice
            }
            _ if target.edit.is_some() => initial,
            _ => restored(observed, &links),
        }
        .for_links(&links);
        if !links.is_empty() {
            self.choices.borrow_mut().insert(
                target,
                DraftChoice {
                    observed,
                    choice: choice.clone(),
                },
            );
        }
        self.current.set(PreviewOptions {
            links,
            choice,
            source: Some(self.source(target)),
        });
    }

    pub(crate) fn choice(&self, target: ComposerTarget) -> LinkPreview {
        let mut choice = self
            .choices
            .borrow()
            .get(&target)
            .map_or(LinkPreview::Automatic, |entry| entry.choice.clone());
        // The author may have chosen a size before Telegram resolved this page.
        if let LinkPreview::Selected { url, layout } = &mut choice
            && let Some(card) = self.cards().value()
            && card.target == self.source(target)
            && card.url == *url
            && let CardContent::Ready(page) = card.content
            && !page.large_media
        {
            layout.size = PreviewSize::Automatic;
        }
        choice
    }

    fn draft_repository(&self, target: ComposerTarget) -> Option<&TelegramRepository> {
        (self.discussion.is_none() && target.edit.is_none() && !target.draft.chat.is_secret())
            .then_some(&self.telegram)
    }

    pub(crate) fn cancel_edit(&self) {
        if let Some(target) = self.target.get().filter(|key| key.edit.is_some()) {
            self.clear(target);
        }
    }

    pub(crate) fn clear(&self, target: ComposerTarget) {
        self.choices.borrow_mut().remove(&target);
        if self.target.get() == Some(target) {
            self.current.set(PreviewOptions {
                source: Some(self.source(target)),
                ..PreviewOptions::default()
            });
        }
    }

    pub(crate) fn on_visible(&self, show: bool) {
        self.change(if show {
            LinkPreview::Automatic
        } else {
            LinkPreview::Hidden
        });
    }

    pub(crate) fn on_select(&self, url: String) {
        let state = self.current.value();
        if let Some((_, layout)) = state.selected() {
            self.change(LinkPreview::Selected { url, layout });
        }
    }

    pub(crate) fn on_size(&self, size: PreviewSize) {
        self.layout(|layout| layout.size = size);
    }

    pub(crate) fn on_position(&self, above: bool) {
        self.layout(|layout| layout.above = above);
    }

    fn layout(&self, change: impl FnOnce(&mut PreviewLayout)) {
        let state = self.current.value();
        if let Some((url, mut layout)) = state.selected() {
            change(&mut layout);
            self.change(LinkPreview::Selected {
                url: url.to_owned(),
                layout,
            });
        }
    }

    fn change(&self, choice: LinkPreview) {
        let Some(target) = self.target.get() else {
            return;
        };
        let PreviewOptions {
            links,
            choice: before,
            ..
        } = self.current.value();
        let choice = choice.for_links(&links);
        {
            let mut choices = self.choices.borrow_mut();
            let Some(entry) = choices.get_mut(&target) else {
                return;
            };
            entry.choice.clone_from(&choice);
        }
        let next = preference(&choice);
        self.current.set(PreviewOptions {
            links,
            choice,
            source: Some(self.source(target)),
        });
        if next != preference(&before)
            && let Some(telegram) = self.draft_repository(target)
        {
            telegram.dispatch(ClientCommand::SetDraftPreviewPreference {
                target: target.draft,
                preference: next,
            });
        }
    }
}
