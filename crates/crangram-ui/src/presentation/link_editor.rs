//! Preview choices belong to one draft. An edit must leave the draft alone.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use coroflow::{MutableStateFlow, StateFlow};
use crangram_client::{
    ClientCommand, DraftPreviewPreference, LinkPreview, PreviewLayout, PreviewSize,
    client::DraftTarget,
};

use crate::data::TelegramRepository;

#[derive(Clone, PartialEq, Eq, Default)]
pub(crate) struct PreviewOptions {
    pub(crate) links: Vec<String>,
    pub(crate) choice: LinkPreview,
}

impl PreviewOptions {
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
    drafts: Option<TelegramRepository>,
}

impl LinkEditor {
    pub(crate) fn new(drafts: Option<TelegramRepository>) -> Self {
        Self {
            drafts,
            current: MutableStateFlow::new(PreviewOptions::default()),
            target: Cell::new(None),
            choices: RefCell::default(),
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
        self.current.set(PreviewOptions { links, choice });
    }

    pub(crate) fn choice(&self, target: ComposerTarget) -> LinkPreview {
        self.choices
            .borrow()
            .get(&target)
            .map_or(LinkPreview::Automatic, |entry| entry.choice.clone())
    }

    fn draft_repository(&self, target: ComposerTarget) -> Option<&TelegramRepository> {
        self.drafts
            .as_ref()
            .filter(|_| target.edit.is_none() && !target.draft.chat.is_secret())
    }

    pub(crate) fn cancel_edit(&self) {
        if let Some(target) = self.target.get().filter(|key| key.edit.is_some()) {
            self.clear(target);
        }
    }

    pub(crate) fn clear(&self, target: ComposerTarget) {
        self.choices.borrow_mut().remove(&target);
        if self.target.get() == Some(target) {
            self.current.set(PreviewOptions::default());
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
        self.current.set(PreviewOptions { links, choice });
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
